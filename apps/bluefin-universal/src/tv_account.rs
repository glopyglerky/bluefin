//! Shared TV boundary. JavaScript selects operations, never a server or seed.
use crate::{
    mesh,
    protocol::{Result, Session},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(
    remote = "Self",
    tag = "op",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Command {
    Begin {
        code: String,
    },
    Resume,
    Proceed,
    Discard,
    RequestAccess,
    Qr {
        code: String,
    },
    ApprovalStatus,
    Request {
        handle: String,
        method: String,
        path: String,
        query: Vec<(String, String)>,
        body: Option<Value>,
    },
    Artwork {
        handle: String,
        item: String,
        backdrop: bool,
    },
    Media {
        handle: String,
        path: String,
        kind: MediaKind,
    },
    StopMedia {
        handle: String,
    },
    Logout {
        handle: String,
    },
    Suspend,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MediaKind {
    Audio,
    Video,
}
impl<'de> Deserialize<'de> for Command {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Fields;
        impl<'de> serde::de::Visitor<'de> for Fields {
            type Value = serde_json::Map<String, Value>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("one TV account command")
            }
            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                let mut fields = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(serde::de::Error::custom("Duplicate TV account field."));
                    }
                    fields.insert(key, map.next_value()?);
                }
                Ok(fields)
            }
        }
        let fields = deserializer.deserialize_map(Fields)?;
        let allowed: &[&str] = match fields.get("op").and_then(Value::as_str) {
            Some(
                "resume" | "proceed" | "discard" | "requestAccess" | "approvalStatus" | "suspend",
            ) => &[],
            Some("begin" | "qr") => &["code"],
            Some("request") => &["handle", "method", "path", "query", "body"],
            Some("artwork") => &["handle", "item", "backdrop"],
            Some("media") => &["handle", "path", "kind"],
            Some("stopMedia" | "logout") => &["handle"],
            _ => return Err(serde::de::Error::custom("Unknown TV account command.")),
        };
        if fields
            .keys()
            .any(|key| key != "op" && !allowed.contains(&key.as_str()))
        {
            return Err(serde::de::Error::custom("Unknown TV account field."));
        }
        Command::deserialize(Value::Object(fields)).map_err(serde::de::Error::custom)
    }
}
impl Command {
    pub(crate) fn parse(input: &str) -> Result<Self> {
        if input.len() > 65536 {
            return Err("TV account command limit.".into());
        }
        let command: Self =
            serde_json::from_str(input).map_err(|_| "Invalid TV account command.")?;
        if let Self::Begin { code } = &command {
            if code.len() > 3072 {
                return Err("Connection code limit.".into());
            }
            let invite = mesh_connect::ConnectInvite::parse(code)
                .map_err(|_| "Use a valid Bluefin connection code.")?;
            if !matches!(
                invite.intent,
                mesh_connect::InviteIntent::DeviceConnect
                    | mesh_connect::InviteIntent::DeviceApproval
            ) {
                return Err(
                    "Connect this TV with a device invitation from a signed-in Bluefin app.".into(),
                );
            }
        }
        if let Self::Qr { code } = &command {
            if code.len() > 3072
                || (mesh_connect::ConnectInvite::parse(code).is_err()
                    && mesh_connect::DeviceApprovalRequest::parse(code).is_err())
            {
                return Err("Use a valid Bluefin connection or approval code.".into());
            }
        }
        if let Self::Request {
            method,
            path,
            query,
            body,
            ..
        } = &command
        {
            if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "DELETE")
                || path.len() > 2048
                || query.len() > 64
                || serde_json::to_vec(query)
                    .map_err(|_| "Invalid query.")?
                    .len()
                    > 8192
                || body
                    .as_ref()
                    .map(serde_json::to_vec)
                    .transpose()
                    .map_err(|_| "Invalid request.")?
                    .is_some_and(|body| {
                        body.len() > crate::web_request::body_limit(method, path, query.is_empty())
                    })
            {
                return Err("TV account request limit.".into());
            }
            let base = url::Url::parse("https://bluefin.invalid/").unwrap();
            let refs = query
                .iter()
                .map(|(k, v)| (k.as_str(), v.clone()))
                .collect::<Vec<_>>();
            crate::protocol::api_url(&base, path, &refs)?;
        }
        if let Self::Media { path, .. } = &command {
            media_path(path)?;
        }
        Ok(command)
    }
    pub(crate) fn handle(&self) -> Option<&str> {
        match self {
            Self::Request { handle, .. }
            | Self::Artwork { handle, .. }
            | Self::Media { handle, .. }
            | Self::StopMedia { handle }
            | Self::Logout { handle } => Some(handle),
            _ => None,
        }
    }
}
pub(crate) fn media_path(path: &str) -> Result<()> {
    let parts = path.split('/').collect::<Vec<_>>();
    if let ["Bluefin", "TV", "v1", "media", grant, resource] = parts.as_slice() {
        if grant.len() == 64
            && grant
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && !resource.is_empty()
            && resource.len() <= 10
            && resource.bytes().all(|b| b.is_ascii_digit())
            && resource
                .parse::<u32>()
                .is_ok_and(|number| number.to_string() == *resource)
        {
            return Ok(());
        }
    }
    Err("The TV media resource is outside its captured lease.".into())
}
pub(crate) fn connected(session: &Session) -> Value {
    // The endpoint, account grant and installation seed never cross this port.
    json!({"kind":"connected","handle":session.token,"user":session.user})
}
pub(crate) fn image(bytes: Vec<u8>) -> Result<Value> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return Err("Unsupported artwork format.".into());
    };
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("Artwork limit.".into());
    }
    Ok(json!({"uri":format!("data:{mime};base64,{}",STANDARD.encode(bytes))}))
}
pub(crate) fn progress(value: mesh::Progress) -> Value {
    match value {
        mesh::Progress::Empty => json!({"kind":"empty"}),
        mesh::Progress::AccountUnavailable => {
            json!({"kind":"empty","reason":"account_unavailable"})
        }
        mesh::Progress::ClaimExpired => json!({"kind":"empty","reason":"claim_expired"}),
        mesh::Progress::Connected(session) => connected(&session),
        mesh::Progress::Pairing(step) => {
            json!({"kind":"pairing","awaitingPassword":step.awaiting_password,
            "awaitingApproval":step.awaiting_approval,"needsBeginRetry":step.needs_begin_retry,
            "needsFinishRetry":step.needs_finish_retry,"deviceEnrollment":step.device_enrollment,
            "needsFreshCode":step.needs_fresh_code,"awaitingDeviceApproval":step.awaiting_device_approval})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn callers_cannot_supply_transport_custody_or_unbounded_requests() {
        assert!(Command::parse(r#"{"op":"resume","op":"suspend"}"#).is_err());
        for value in [
            json!({"op":"resume","server":"https://elsewhere.invalid"}),
            json!({"op":"resume","deviceSeed":"00".repeat(32)}),
            json!({"op":"request","handle":"x","method":"GET","path":"https://elsewhere.invalid","query":[],"body":null}),
            json!({"op":"request","handle":"x","method":"GET","path":"Items","query":[["api_key","secret"]],"body":null}),
        ] {
            assert!(Command::parse(&value.to_string()).is_err());
        }
    }
    #[test]
    fn media_is_the_exact_opaque_tv_lease() {
        let path = format!("Bluefin/TV/v1/media/{}/0", "a".repeat(64));
        assert!(media_path(&path).is_ok());
        for bad in [
            format!("/{path}"),
            format!("{path}?token=secret"),
            format!("{path}/../1"),
            path.replace("media", "leases"),
            path.replace("/0", "/4294967296"),
        ] {
            assert!(media_path(&bad).is_err());
        }
    }
}
