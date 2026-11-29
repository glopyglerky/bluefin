//! Persist-before-effect onboarding for native storage adapters.
//! Each call returns one journal transition. The adapter must commit that result
//! with its observed storage revision before requesting the following step.
use super::{err, mesh_browser, mesh_connection, mesh_onboarding, text, Result};
use bluefin_mesh_connect::{
    protocol::{Envelope, Request},
    ConnectInvite,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// The browser and native adapters use the same dependency-free retirement rule.
#[path = "../../../bluefin-universal/src/mesh_recovery.rs"]
mod recovery;

const JOURNAL_MAX: usize = 48 * 1024;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Journal {
    version: u8,
    device_seed: String,
    device_id: String,
    begin_request_id: String,
    finish_request_id: String,
    revoke_request_id: String,
    invitation_expires: u64,
    code: Option<String>,
    account_name: Option<String>,
    begin: Option<Value>,
    finish: Option<Value>,
    signup_handle: Option<String>,
    completion: Option<Value>,
    discard_requested: bool,
}

fn invalid() -> String {
    err("The protected connection state is invalid. Keep it for recovery.")
}

fn id(value: &str) -> Result<()> {
    if value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        Ok(())
    } else {
        Err(invalid())
    }
}

impl Journal {
    fn read(value: &Value) -> Result<Self> {
        if value.to_string().len() > JOURNAL_MAX {
            return Err(invalid());
        }
        let saved: Self = serde_json::from_value(value.clone()).map_err(|_| invalid())?;
        saved.validate()?;
        Ok(saved)
    }

    fn validate(&self) -> Result<()> {
        if self.version != 1 || self.invitation_expires == 0 {
            return Err(invalid());
        }
        for value in [
            &self.device_seed,
            &self.begin_request_id,
            &self.finish_request_id,
            &self.revoke_request_id,
        ] {
            id(value)?;
        }
        if !self.device_id.starts_with("mesh-") {
            return Err(invalid());
        }
        id(&self.device_id[5..])?;
        if self.begin_request_id == self.finish_request_id
            || self.finish_request_id == self.revoke_request_id
            || self.begin_request_id == self.revoke_request_id
        {
            return Err(invalid());
        }
        if self
            .account_name
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 64 || s.chars().any(char::is_control))
        {
            return Err(invalid());
        }
        match (&self.code, &self.begin) {
            (Some(code), None) => {
                let invite = ConnectInvite::parse(code).map_err(|_| invalid())?;
                if invite.service != "bluefin/connect/1"
                    || invite.expires_at_unix_ms != self.invitation_expires
                {
                    return Err(invalid());
                }
            }
            (None, Some(begin)) => {
                id(text(begin, "challengeId")?)?;
                if begin["expiresAtUnixMs"].as_u64().is_none() {
                    return Err(invalid());
                }
                mesh_connection::address(&begin["serverAddress"])?;
                browser(begin)?;
                if !text(begin, "deviceProofMessage")?.starts_with("bluefin-mesh-device-v1:") {
                    return Err(invalid());
                }
            }
            _ => return Err(invalid()),
        }
        if let Some(finish) = &self.finish {
            let envelope: Envelope<Request> =
                serde_json::from_value(finish.clone()).map_err(|_| invalid())?;
            envelope.require_version().map_err(|_| invalid())?;
            envelope.body.validate().map_err(|_| invalid())?;
            let Some(begin) = &self.begin else {
                return Err(invalid());
            };
            match envelope.body {
                Request::Finish {
                    request_id,
                    challenge_id,
                    ..
                } if json!(request_id) == request_id_value(&self.finish_request_id)?
                    && challenge_id == text(begin, "challengeId")? => {}
                _ => return Err(invalid()),
            }
        }
        if let Some(handle) = &self.signup_handle {
            id(handle)?;
        }
        if (self.signup_handle.is_some() || self.completion.is_some()) && self.finish.is_none() {
            return Err(invalid());
        }
        if let Some(completion) = &self.completion {
            self.session(completion)?;
        }
        Ok(())
    }

    fn expired(&self, now: u64) -> bool {
        recovery::expired_before_finish(
            self.invitation_expires,
            self.begin
                .as_ref()
                .and_then(|v| v["expiresAtUnixMs"].as_u64()),
            self.finish.is_some(),
            now,
        )
    }

    fn session(&self, completion: &Value) -> Result<Value> {
        if completion["kind"] != "session" {
            return Err(invalid());
        }
        id(text(completion, "id")?)?;
        let user = text(completion, "userId")?;
        if user.len() > 128
            || !user
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err(invalid());
        }
        let begin = self.begin.as_ref().ok_or_else(invalid)?;
        Ok(
            json!({"deviceSeed":self.device_seed,"deviceId":self.device_id,
            "sessionId":completion["id"],"userId":user,"apiOrigin":begin["apiOrigin"],
            "serverAddress":begin["serverAddress"],"revokeRequestId":self.revoke_request_id}),
        )
    }
}

fn request_id_value(value: &str) -> Result<Value> {
    id(value)?;
    let bytes: Vec<u8> = (0..32)
        .map(|i| u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).map_err(|_| invalid()))
        .collect::<Result<_>>()?;
    Ok(json!(bytes))
}

fn browser(begin: &Value) -> Result<Value> {
    mesh_browser::call(
        &json!({"apiOrigin":begin["apiOrigin"],"challengeId":begin["challengeId"],
        "browserUrl":begin["passkey"]["browserUrl"]}),
        "meshBrowserValidate",
    )
}

fn output(saved: Option<&Journal>, again: bool, message: &str) -> Result<Value> {
    let Some(saved) = saved else {
        return Ok(
            json!({"journal":null,"again":false,"view":{"phase":"empty","message":message}}),
        );
    };
    saved.validate()?;
    if serde_json::to_vec(saved).map_err(|_| invalid())?.len() > JOURNAL_MAX {
        return Err(invalid());
    }
    let phase = if saved.discard_requested {
        "disconnecting"
    } else if saved.completion.is_some() {
        "pairing"
    } else if saved.signup_handle.is_some() {
        "signup"
    } else if saved.begin.is_some() {
        "passkey"
    } else {
        "pairing"
    };
    let browser_url = if !saved.discard_requested && saved.finish.is_none() {
        saved
            .begin
            .as_ref()
            .map(browser)
            .transpose()?
            .map(|v| v["url"].clone())
    } else {
        None
    };
    let session = saved
        .completion
        .as_ref()
        .map(|v| saved.session(v))
        .transpose()?;
    let message = if !message.is_empty() {
        message
    } else if saved.discard_requested {
        "Resume to reconcile the saved request and finish disconnecting."
    } else if saved.completion.is_some() {
        "Resume to verify your saved library connection."
    } else if saved.signup_handle.is_some() {
        "Waiting for administrator approval. Check again after approval."
    } else if saved.finish.is_some() {
        "The sign-in response is unconfirmed. Resume the exact saved request."
    } else if saved.begin.is_some() {
        "Complete the passkey page, then continue."
    } else {
        "Resume the saved connection attempt."
    };
    Ok(
        json!({"journal":saved,"again":again,"session":session,"view":{
        "attemptId":saved.begin_request_id,"phase":phase,"message":message,"browserUrl":browser_url}}),
    )
}

fn advance<F>(mut saved: Journal, action: &str, now: u64, mut invoke: F) -> Result<Value>
where
    F: FnMut(&str, Value) -> Result<Value>,
{
    // Retiring a locally prepared Finish would lose a possibly issued session.
    if saved.expired(now) {
        return output(
            None,
            false,
            "This connection code expired. Ask for a new code.",
        );
    }
    if action == "discard" && !saved.discard_requested {
        saved.discard_requested = true;
        return output(Some(&saved), true, "Saving the disconnect request.");
    }
    if saved.discard_requested && saved.finish.is_none() {
        return output(None, false, "Connection canceled.");
    }
    if let Some(completion) = &saved.completion {
        if saved.discard_requested {
            let retired = saved.session(completion)?;
            invoke(
                "meshRevoke",
                json!({"mesh":retired,"requestId":saved.revoke_request_id}),
            )?;
            let mut result = output(None, false, "Connection revoked.")?;
            result["retiredSession"] = retired;
            return Ok(result);
        }
        return output(Some(&saved), false, "Verifying your library connection.");
    }
    if let Some(handle) = &saved.signup_handle {
        let begin = saved.begin.as_ref().ok_or_else(invalid)?;
        let status = invoke(
            "meshStatus",
            json!({"deviceSeed":saved.device_seed,
            "serverAddress":begin["serverAddress"],"handle":handle}),
        )?;
        if status["session"].is_object() {
            saved.session(&status["session"])?;
            saved.completion = Some(status["session"].clone());
            return output(Some(&saved), true, "Saving the approved connection.");
        }
        return match status["state"].as_str() {
            Some("denied") => output(
                None,
                false,
                "The administrator denied this request. Ask for a new code.",
            ),
            Some("pending") => output(
                Some(&saved),
                false,
                if saved.discard_requested {
                    "The request may still be approved. Its protected cleanup key is retained. Ask the administrator to deny it, or check again."
                } else {
                    "Waiting for administrator approval. Check again after approval."
                },
            ),
            _ => Err(err(
                "The signup outcome is unconfirmed. Retry this saved request.",
            )),
        };
    }
    if let Some(finish) = &saved.finish {
        let begin = saved.begin.as_ref().ok_or_else(invalid)?;
        // This branch is reachable only from the exact journal the adapter loaded.
        // Preparation returns first, so persistence must precede this network effect.
        let completion = invoke(
            "meshFinish",
            json!({"deviceSeed":saved.device_seed,
            "serverAddress":begin["serverAddress"],"request":finish}),
        )?;
        match completion["kind"].as_str() {
            Some("signup") => {
                let handle = text(&completion, "handle")?.to_owned();
                id(&handle)?;
                saved.signup_handle = Some(handle);
                // Keep the exact Finish even after signup, including on discard.
                output(Some(&saved), false, "Waiting for administrator approval.")
            }
            Some("session") => {
                saved.session(&completion)?;
                saved.completion = Some(completion);
                output(Some(&saved), true, "Saving the issued connection.")
            }
            _ => Err(invalid()),
        }
    } else if let Some(begin) = &saved.begin {
        if action != "proceed" {
            return output(
                Some(&saved),
                false,
                "Complete the passkey page, then continue.",
            );
        }
        let prepared = invoke(
            "meshFinishPrepare",
            json!({"deviceSeed":saved.device_seed,
            "requestId":saved.finish_request_id,"challengeId":begin["challengeId"],
            "deviceProofMessage":begin["deviceProofMessage"],"passkeyResponse":{"browser":true}}),
        )?;
        saved.finish = Some(prepared["request"].clone());
        output(Some(&saved), true, "Saving the exact connection request.")
    } else {
        let begin = invoke(
            "meshBegin",
            json!({"deviceSeed":saved.device_seed,"code":saved.code,
            "requestId":saved.begin_request_id,"deviceLabel":"Bluefin Android","accountName":saved.account_name}),
        )?;
        saved.begin = Some(begin);
        saved.code = None;
        output(
            Some(&saved),
            false,
            "Complete the passkey page, then continue.",
        )
    }
}

pub(super) fn call(v: &Value, operation: &str) -> Result<Value> {
    let invoke = |op: &str, mut fields: Value| {
        fields["relayAllowlist"] = v["relayAllowlist"].clone();
        mesh_connection::call(&fields, op)
    };
    if operation == "meshNativeCreate" {
        let invite = mesh_onboarding::call(v, "meshInviteDecode")?;
        let account_name = if invite["intent"] == "signup" {
            let name = v["accountName"].as_str().unwrap_or("").trim();
            if name.is_empty() || name.len() > 64 || name.chars().any(char::is_control) {
                return Err(err(
                    "Choose an account name of at most 64 bytes for this signup invitation.",
                ));
            }
            Some(name.to_owned())
        } else {
            None
        };
        let identity = invoke("meshIdentityCreate", json!({}))?;
        let revoke = invoke("meshRequestIdCreate", json!({}))?;
        let saved = Journal {
            version: 1,
            device_seed: text(&identity, "deviceSeed")?.into(),
            device_id: text(&identity, "deviceId")?.into(),
            begin_request_id: text(&identity, "beginRequestId")?.into(),
            finish_request_id: text(&identity, "finishRequestId")?.into(),
            revoke_request_id: text(&revoke, "requestId")?.into(),
            invitation_expires: invite["expiresAtUnixMs"].as_u64().ok_or_else(invalid)?,
            code: Some(text(&invite, "code")?.into()),
            account_name,
            begin: None,
            finish: None,
            signup_handle: None,
            completion: None,
            discard_requested: false,
        };
        return output(Some(&saved), true, "Saving the new connection attempt.");
    }
    if operation == "meshNativeSession" {
        let session = &v["session"];
        mesh_connection::Config::from_request(
            &json!({"mesh":session,"relayAllowlist":v["relayAllowlist"]}),
        )?;
        id(text(session, "revokeRequestId")?)?;
        let identity = mesh_connection::identity(session)?;
        use sha2::{Digest, Sha256};
        use std::fmt::Write;
        let expected = Sha256::digest(identity.public_key()).iter().fold(
            String::from("mesh-"),
            |mut out, b| {
                let _ = write!(out, "{b:02x}");
                out
            },
        );
        if text(session, "deviceId")? != expected {
            return Err(invalid());
        }
        let user = text(session, "userId")?;
        if user.len() > 128
            || !user
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err(invalid());
        }
        return Ok(
            json!({"mesh":{"deviceSeed":session["deviceSeed"],"serverAddress":session["serverAddress"],
            "sessionId":session["sessionId"],"apiOrigin":session["apiOrigin"]},"deviceId":expected,
            "userId":user,"server":session["apiOrigin"],"requestId":session["revokeRequestId"]}),
        );
    }
    if v["journal"].is_null() {
        if operation == "meshNativeInspect" {
            return output(None, false, "");
        }
        return Err(err("There is no saved connection to resume."));
    }
    let saved = Journal::read(&v["journal"])?;
    if operation == "meshNativeInspect" {
        let mut result = output(Some(&saved), false, "")?;
        if saved.expired(mesh_onboarding::now_ms()?) {
            result["view"]["phase"] = json!("pairing");
            result["view"]["browserUrl"] = Value::Null;
            result["view"]["message"] =
                json!("This saved code expired. Resume to retire it and enter a new code.");
        }
        return Ok(result);
    }
    if operation == "meshNativeCallback" {
        let begin = saved.begin.as_ref().ok_or_else(invalid)?;
        mesh_browser::call(
            &json!({"challengeId":begin["challengeId"],"callback":v["callback"]}),
            "meshBrowserCallback",
        )?;
        return advance(saved, "proceed", mesh_onboarding::now_ms()?, invoke);
    }
    if operation != "meshNativeStep" {
        return Err(err("Unsupported native connection operation."));
    }
    let action = text(v, "action")?;
    if !matches!(action, "resume" | "proceed" | "discard") {
        return Err(invalid());
    }
    advance(saved, action, mesh_onboarding::now_ms()?, invoke)
}

#[cfg(test)]
#[path = "mesh_native_tests.rs"]
mod tests;
