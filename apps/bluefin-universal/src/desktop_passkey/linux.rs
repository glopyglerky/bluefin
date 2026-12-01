//! Capability-gated XDG Credential portal, over the local session bus.
use super::{Cancellation, Parent, Profile};
use crate::protocol::Result;
use futures_util::StreamExt;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc, time::Duration};
use zbus::{
    Connection, Proxy,
    wire::{OwnedObjectPath, OwnedVariant, Variant},
};

const BUS: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.experimental.Credential";
const UNAVAILABLE: &str = "This Linux desktop does not provide a user-verifying Credential portal. Install a desktop credential backend that supports org.freedesktop.portal.experimental.Credential, then resume in Bluefin.";

fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "The local credential service could not start.".into())
}
async fn capability(connection: &Connection) -> Result<Proxy<'_>> {
    let proxy = Proxy::new(connection, BUS, PATH, INTERFACE)
        .await
        .map_err(|_| UNAVAILABLE)?;
    let version: u32 = proxy
        .get_property("version")
        .await
        .map_err(|_| UNAVAILABLE)?;
    let passkeys: bool = proxy
        .get_property("PasskeyPlatformAuthenticator")
        .await
        .map_err(|_| UNAVAILABLE)?;
    let verification: bool = proxy
        .get_property("UserVerifyingPlatformAuthenticator")
        .await
        .map_err(|_| UNAVAILABLE)?;
    if version < 1 || !passkeys || !verification {
        return Err(UNAVAILABLE.into());
    }
    Ok(proxy)
}
pub(super) fn preflight() -> Result<()> {
    runtime()?.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), async {
            let connection = Connection::session().await.map_err(|_| UNAVAILABLE)?;
            capability(&connection).await?;
            Ok(())
        })
        .await
        .map_err(|_| "The Linux credential service did not answer.")?
    })
}
async fn close(request: &Proxy<'_>) {
    let _ = tokio::time::timeout(
        Duration::from_secs(3),
        request.call::<_, _, ()>("Close", &()),
    )
    .await;
}
fn response(
    value: (u32, HashMap<String, OwnedVariant>),
    registration: bool,
) -> Result<Option<Value>> {
    let (status, mut values) = value;
    if status == 1 {
        return Ok(None);
    }
    if status != 0 {
        return Err("The Linux credential provider could not complete this request. Your connection is saved.".into());
    }
    let kind = values.remove("type").and_then(|v| String::try_from(v).ok());
    if kind.as_deref() != Some("publicKey") {
        return Err("The Linux credential provider returned another credential type.".into());
    }
    let key = if registration {
        "registration_response_json"
    } else {
        "authentication_response_json"
    };
    let encoded = values
        .remove(key)
        .and_then(|v| String::try_from(v).ok())
        .ok_or("The Linux credential provider returned no credential.")?;
    if encoded.len() > 48 * 1024 {
        return Err("The Linux credential response exceeds its limit.".into());
    }
    serde_json::from_str(&encoded)
        .map(Some)
        .map_err(|_| "Invalid Linux credential response.".into())
}
// XDG main Credential.xml SHA256
// 0d5569511eb7aee7645e7103968d8b8daaa28c3bf21f260718e0586e15ecc8b2,
// inspected 2026-11-30: both methods take public_key as a JSON string.
// Older experimental snapshots used a nested assertion dictionary. Never retry
// a credential effect with another shape; qualify the installed portal version.
fn request_fields<'a>(handle: &'a str, public: &'a str) -> HashMap<&'static str, Variant<'a>> {
    HashMap::from([
        ("handle_token", Variant::from(handle)),
        ("public_key", Variant::from(public)),
    ])
}
pub(super) fn credential(
    profile: &Profile,
    parent: &Parent,
    options: &Value,
    cancel: &Arc<Cancellation>,
) -> Result<Option<Value>> {
    profile.validate(options)?;
    if cancel.canceled() {
        return Ok(None);
    }
    runtime()?.block_on(async {
        let connection = tokio::time::timeout(Duration::from_secs(10), Connection::session())
            .await
            .map_err(|_| UNAVAILABLE)?
            .map_err(|_| UNAVAILABLE)?;
        let portal = tokio::time::timeout(Duration::from_secs(10), capability(&connection))
            .await
            .map_err(|_| UNAVAILABLE)??;
        let token = format!("bluefin_{}", uuid::Uuid::new_v4().simple());
        let sender = connection
            .unique_name()
            .ok_or("The portal has no connection owner.")?
            .as_str()
            .trim_start_matches(':')
            .replace('.', "_");
        let expected = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
        let request = Proxy::new(
            &connection,
            BUS,
            expected.as_str(),
            "org.freedesktop.portal.Request",
        )
        .await
        .map_err(|_| "The passkey cancellation handle is unavailable.")?;
        // Subscribe before invoking the portal: an immediate response belongs to
        // this exact connection and random handle, and cannot be missed.
        let mut replies = request
            .receive_signal("Response")
            .await
            .map_err(|_| "The passkey response channel is unavailable.")?;
        let public = options["publicKey"].to_string();
        let fields = request_fields(&token, &public);
        let registration = options["kind"] == "registration";
        if cancel.canceled() {
            return Ok(None);
        }
        // The portal permits an empty parent on compositors that do not export
        // a foreign window handle; it still owns a native, cancellable dialog.
        let started = tokio::time::timeout(Duration::from_secs(10), async {
            if registration {
                portal
                    .call::<_, _, OwnedObjectPath>(
                        "CreateCredential",
                        &(
                            parent.portal.as_str(),
                            profile.origin.as_str(),
                            "publicKey",
                            fields,
                        ),
                    )
                    .await
                    .map_err(|_| "The desktop denied native credential creation.".into())
            } else {
                portal
                    .call::<_, _, OwnedObjectPath>(
                        "GetCredential",
                        &(parent.portal.as_str(), profile.origin.as_str(), fields),
                    )
                    .await
                    .map_err(|_| "The desktop denied native credential access.".into())
            }
        })
        .await;
        let handle = match started {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => {
                close(&request).await;
                return Err(error);
            }
            Err(_) => {
                close(&request).await;
                return Err("The Linux passkey request did not start in time.".into());
            }
        };
        if handle.as_str() != expected {
            if let Ok(other) = Proxy::new(
                &connection,
                BUS,
                handle.as_str(),
                "org.freedesktop.portal.Request",
            )
            .await
            {
                close(&other).await;
            }
            close(&request).await;
            return Err("The credential service returned an unexpected request owner.".into());
        }
        let outcome = tokio::select! {
            biased;
            _=cancel.notified()=>Ok(None),
            message=replies.next()=>match message{
                Some(message)=>message.body().deserialize::<(u32,HashMap<String,OwnedVariant>)>()
                    .map_err(|_|"Invalid credential response envelope.".into())
                    .and_then(|value|response(value,registration)),
                None=>Err("The credential response channel closed. Resume this connection.".into())
            },
            _=tokio::time::sleep(Duration::from_secs(120))=>Ok(None),
        };
        close(&request).await;
        if cancel.canceled() { Ok(None) } else { outcome }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn string(value: &str) -> OwnedVariant {
        Variant::from(value).try_to_owned().unwrap()
    }
    #[test]
    fn portal_requests_keep_the_current_primary_spec_json_string_shape() {
        let public = r#"{"challenge":"AQID","rpId":"accounts.example"}"#;
        let fields = request_fields("bluefin_original", public);
        assert_eq!(fields.len(), 2);
        assert_eq!(
            String::try_from(fields["public_key"].try_to_owned().unwrap()).unwrap(),
            public
        );
        assert_eq!(
            String::try_from(fields["handle_token"].try_to_owned().unwrap()).unwrap(),
            "bluefin_original"
        );
        assert!(!fields.contains_key("request_json"));
        assert!(!fields.contains_key("top_origin"));
    }
    #[test]
    fn portal_response_requires_type_and_matching_response_kind() {
        let mut fields = HashMap::new();
        fields.insert("type".into(), string("publicKey"));
        fields.insert(
            "authentication_response_json".into(),
            string(r#"{"type":"public-key"}"#),
        );
        assert!(response((0, fields.clone()), false).unwrap().is_some());
        assert!(response((0, fields.clone()), true).is_err());
        fields.insert("type".into(), string("password"));
        assert!(response((0, fields), false).is_err());
        assert!(response((1, HashMap::new()), false).unwrap().is_none());
        assert!(response((2, HashMap::new()), false).is_err());
    }
}
