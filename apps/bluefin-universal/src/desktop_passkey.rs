//! Native credential providers. The distribution identity is fixed at packaging.
use crate::protocol::Result;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroize;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

/// A window identity captured on the UI thread; never an invitation field.
#[derive(Clone, Default)]
pub(crate) struct Parent {
    #[cfg(target_os = "windows")]
    pub windows: isize,
    #[cfg(target_os = "linux")]
    pub portal: String,
}

/// One attempt's cancellation belongs to that attempt, including a late OS reply.
#[derive(Default)]
pub(crate) struct Cancellation {
    canceled: AtomicBool,
    pub wake: tokio::sync::Notify,
    hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}
impl Cancellation {
    pub fn cancel(&self) {
        self.canceled.store(true, Ordering::Release);
        self.wake.notify_waiters();
        if let Ok(hook) = self.hook.lock() {
            if let Some(hook) = hook.as_ref() {
                hook();
            }
        }
    }
    pub fn canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire)
    }
    #[cfg(target_os = "windows")]
    fn hook(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut saved) = self.hook.lock() {
            *saved = Some(hook.clone());
        }
        if self.canceled() {
            hook();
        }
    }
    #[cfg(target_os = "linux")]
    async fn notified(&self) {
        loop {
            let notification = self.wake.notified();
            if self.canceled() {
                return;
            }
            notification.await;
        }
    }
}

/// Origin and RP are application identity, never the NAS network address.
#[derive(Clone)]
pub(crate) struct Profile {
    pub rp: String,
    pub origin: String,
}
impl Profile {
    pub fn bundled() -> Result<Self> {
        Self::new(option_env!("BLUEFIN_PASSKEY_RP_ID").unwrap_or(""))
    }
    fn new(rp: &str) -> Result<Self> {
        let labels: Vec<_> = rp.split('.').collect();
        if !(3..=253).contains(&rp.len())
            || labels.len() < 2
            || labels.iter().any(|part| {
                part.is_empty()
                    || part.len() > 63
                    || part.starts_with('-')
                    || part.ends_with('-')
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
            || !labels
                .last()
                .is_some_and(|part| part.bytes().any(|b| b.is_ascii_lowercase()))
            || rp.parse::<std::net::IpAddr>().is_ok()
        {
            return Err("This Bluefin build has no valid passkey distribution identity. Install a configured Bluefin build.".into());
        }
        Ok(Self {
            rp: rp.into(),
            origin: format!("https://{rp}"),
        })
    }
    pub fn validate(&self, options: &Value) -> Result<()> {
        if options["rpId"].as_str() != Some(self.rp.as_str())
            || options["origin"].as_str() != Some(self.origin.as_str())
        {
            return Err("This NAS and Bluefin app use different passkey distributions. Update their configuration.".into());
        }
        let public = &options["publicKey"];
        if options["kind"] == "account_verification" {
            return if public.is_null() {
                Ok(())
            } else {
                Err("Invalid account verification request.".into())
            };
        }
        let handle = decode(options["expectedUserHandle"].as_str().unwrap_or(""), 16)?;
        if handle.len() != 16 || options.to_string().len() > 48 * 1024 {
            return Err("Invalid native passkey account binding.".into());
        }
        decode(public["challenge"].as_str().unwrap_or(""), 256)?;
        match options["kind"].as_str() {
            Some("registration")
                if public["rp"]["id"].as_str() == Some(self.rp.as_str())
                    && public["user"]["id"] == options["expectedUserHandle"]
                    && public["authenticatorSelection"]["residentKey"] == "required"
                    && public["authenticatorSelection"]["requireResidentKey"] == true
                    && public["authenticatorSelection"]["userVerification"] == "required" => {}
            Some("assertion")
                if public["rpId"].as_str() == Some(self.rp.as_str())
                    && public["userVerification"] == "required" => {}
            _ => return Err("The NAS returned unsupported passkey requirements.".into()),
        }
        Ok(())
    }
    #[cfg(any(target_os = "windows", target_os = "linux", test))]
    pub fn validate_response(&self, options: &Value, credential: Value) -> Result<Value> {
        self.validate(options)?;
        if credential.to_string().len() > 48 * 1024 || credential["type"] != "public-key" {
            return Err("The credential provider returned an invalid response.".into());
        }
        let id = credential["id"]
            .as_str()
            .ok_or("Missing credential identity.")?;
        let raw = credential["rawId"]
            .as_str()
            .ok_or("Missing credential bytes.")?;
        if decode(id, 2048)? != decode(raw, 2048)? {
            return Err("Credential identity mismatch.".into());
        }
        let bytes = decode(
            credential["response"]["clientDataJSON"]
                .as_str()
                .unwrap_or(""),
            16 * 1024,
        )?;
        let client: Value =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid credential client data.")?;
        let kind = if options["kind"] == "registration" {
            "webauthn.create"
        } else {
            "webauthn.get"
        };
        if client["type"] != kind
            || client["origin"] != self.origin
            || client["challenge"] != options["publicKey"]["challenge"]
            || client.get("crossOrigin").is_some_and(|v| v != false)
        {
            return Err("The credential response belongs to another passkey request.".into());
        }
        if kind == "webauthn.get" {
            if credential["response"]["userHandle"] != options["expectedUserHandle"] {
                return Err("This passkey belongs to a different NAS or account.".into());
            }
            decode(
                credential["response"]["authenticatorData"]
                    .as_str()
                    .unwrap_or(""),
                8192,
            )?;
            decode(
                credential["response"]["signature"].as_str().unwrap_or(""),
                8192,
            )?;
        } else {
            decode(
                credential["response"]["attestationObject"]
                    .as_str()
                    .unwrap_or(""),
                32 * 1024,
            )?;
        }
        Ok(credential)
    }
}
pub(crate) fn decode(encoded: &str, max: usize) -> Result<Vec<u8>> {
    if encoded.is_empty() || encoded.len() > max.saturating_mul(4).div_ceil(3) + 4 {
        return Err("Invalid passkey bytes.".into());
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| "Invalid passkey encoding.")?;
    if bytes.is_empty() || bytes.len() > max || URL_SAFE_NO_PAD.encode(&bytes) != encoded {
        return Err("Invalid passkey bytes.".into());
    }
    Ok(bytes)
}

pub(crate) trait Provider {
    fn validate(&self, options: &Value) -> Result<()>;
    fn preflight(&self) -> Result<()>;
    fn credential(&self, options: &Value, cancel: &Arc<Cancellation>) -> Result<Option<Value>>;
}
pub(crate) struct Platform {
    profile: Result<Profile>,
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    parent: Parent,
}
impl Platform {
    pub fn bundled(parent: Parent) -> Self {
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        let _ = parent;
        Self {
            profile: Profile::bundled(),
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            parent,
        }
    }
    fn profile(&self) -> Result<&Profile> {
        self.profile.as_ref().map_err(Clone::clone)
    }
}
impl Provider for Platform {
    fn validate(&self, options: &Value) -> Result<()> {
        self.profile()?.validate(options)
    }
    fn preflight(&self) -> Result<()> {
        self.profile()?;
        #[cfg(target_os = "windows")]
        {
            windows::preflight(&self.parent)
        }
        #[cfg(target_os = "linux")]
        {
            linux::preflight()
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            Err("Use the native Bluefin app for this operating system.".into())
        }
    }
    fn credential(&self, options: &Value, cancel: &Arc<Cancellation>) -> Result<Option<Value>> {
        let profile = self.profile()?;
        profile.validate(options)?;
        if cancel.canceled() {
            return Ok(None);
        }
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        {
            #[cfg(target_os = "windows")]
            let response = windows::credential(profile, &self.parent, options, cancel)?;
            #[cfg(target_os = "linux")]
            let response = linux::credential(profile, &self.parent, options, cancel)?;
            if cancel.canceled() {
                return Ok(None);
            }
            response
                .map(|value| profile.validate_response(options, value))
                .transpose()
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            Err("Use the native Bluefin app for this operating system.".into())
        }
    }
}

/// Passwords are consumed by one Options request and never serialized to custody.
pub(crate) struct Password(pub String);
impl Drop for Password {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn options() -> Value {
        json!({"kind":"assertion","rpId":"accounts.example","origin":"https://accounts.example",
            "expectedUserHandle":URL_SAFE_NO_PAD.encode([1;16]),
            "publicKey":{"challenge":"AQID","rpId":"accounts.example","userVerification":"required"}})
    }
    fn credential(options: &Value) -> Value {
        let client = json!({"type":"webauthn.get","origin":options["origin"],"challenge":options["publicKey"]["challenge"],"crossOrigin":false});
        json!({"id":"BAUG","rawId":"BAUG","type":"public-key","response":{
            "clientDataJSON":URL_SAFE_NO_PAD.encode(client.to_string()),
            "authenticatorData":"AQID","signature":"AQID","userHandle":options["expectedUserHandle"]}})
    }
    #[test]
    fn provider_rejects_other_distribution_before_platform_prompt() {
        let profile = Profile::new("accounts.example").unwrap();
        let mut value = options();
        profile.validate(&value).unwrap();
        value["origin"] = json!("https://other.example");
        assert!(profile.validate(&value).is_err());
        for rp in [
            "",
            "localhost",
            "192.168.1.1",
            "EXAMPLE.com",
            "a.example/",
            "-bad.example",
        ] {
            assert!(Profile::new(rp).is_err());
        }
    }
    #[test]
    fn response_is_bound_to_nas_user_handle_challenge_and_origin() {
        let profile = Profile::new("accounts.example").unwrap();
        let value = options();
        let good = credential(&value);
        profile.validate_response(&value, good.clone()).unwrap();
        let mut other = good.clone();
        other["response"]["userHandle"] = json!(URL_SAFE_NO_PAD.encode([2; 16]));
        assert!(profile.validate_response(&value, other).is_err());
        for (field, replacement) in [
            ("origin", "https://other.example"),
            ("challenge", "BAUG"),
            ("type", "webauthn.create"),
        ] {
            let mut other = good.clone();
            let mut client: Value = serde_json::from_slice(
                &decode(other["response"]["clientDataJSON"].as_str().unwrap(), 16384).unwrap(),
            )
            .unwrap();
            client[field] = json!(replacement);
            other["response"]["clientDataJSON"] = json!(URL_SAFE_NO_PAD.encode(client.to_string()));
            assert!(profile.validate_response(&value, other).is_err());
        }
    }
    #[test]
    fn cancellation_before_provider_is_sticky() {
        let cancel = Cancellation::default();
        cancel.cancel();
        cancel.cancel();
        assert!(cancel.canceled());
    }
}
