//! Current key-enrollment policy and retained legacy credential boundary fixtures.
use mesh_connect::{ConnectInvite, InviteIntent};

pub(super) fn require_device_connection(invite: &ConnectInvite) -> Result<(), String> {
    if invite.service != "bluefin/connect/1"
        || !matches!(
            invite.intent,
            InviteIntent::DeviceConnect | InviteIntent::DeviceApproval
        )
    {
        return Err("Ask a connected Bluefin app for a fresh Bluefin Connect code. Legacy sign-in and signup codes cannot start a new device connection.".into());
    }
    Ok(())
}

#[cfg(test)]
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
#[cfg(test)]
use mesh_connect::ServerAddress;
#[cfg(test)]
use serde_json::Value;
#[cfg(test)]
use url::Url;

#[cfg(test)]
fn handle(value: &Value) -> Result<[u8; 16], String> {
    let encoded = value
        .as_str()
        .ok_or("The passkey does not identify this NAS account.")?;
    let bytes = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| "The passkey does not identify this NAS account.")?;
    let decoded: [u8; 16] = bytes
        .try_into()
        .map_err(|_| "The passkey does not identify this NAS account.")?;
    if URL_SAFE_NO_PAD.encode(decoded) != encoded {
        return Err("The passkey does not identify this NAS account.".into());
    }
    Ok(decoded)
}

/// The trusted distribution origin selects the credential provider. The pinned
/// NAS and stable account binding independently select this NAS's credential.
#[cfg(test)]
pub(super) fn validate(
    options: &Value,
    page_origin: &str,
    server: &ServerAddress,
) -> Result<[u8; 16], String> {
    let rp_id = options["rpId"]
        .as_str()
        .ok_or("The server returned an invalid passkey identity.")?;
    let expected = format!("https://{rp_id}");
    let owner = Url::parse(&expected).map_err(|_| "Invalid native passkey identity.")?;
    if owner.scheme() != "https"
        || owner.domain() != Some(rp_id)
        || owner.origin().ascii_serialization() != expected
        || options["origin"].as_str() != Some(expected.as_str())
    {
        return Err("The server returned an invalid passkey identity.".into());
    }
    if page_origin != expected {
        return Err("This Bluefin web app is not configured for this passkey identity. Use the installed Bluefin app or the matching Bluefin web distribution.".into());
    }
    let binding = options["accountBindingId"]
        .as_str()
        .ok_or("The server returned no NAS account binding.")?;
    let expected_handle = server
        .native_passkey_user_handle(binding)
        .map_err(|_| "The server returned an invalid NAS account binding.")?;
    let public_key = &options["publicKey"];
    match options["kind"].as_str() {
        Some("account_verification") if public_key.is_null() => {}
        Some("assertion")
            if public_key.is_object() && public_key["rpId"].as_str() == Some(rp_id) => {}
        Some("registration")
            if public_key.is_object() && public_key["rp"]["id"].as_str() == Some(rp_id) =>
        {
            if handle(&public_key["user"]["id"])? != expected_handle {
                return Err("The passkey registration belongs to a different NAS account.".into());
            }
        }
        _ => return Err("The server returned invalid native passkey options.".into()),
    }
    Ok(expected_handle)
}

/// Check before preparing a durable Finish. A malicious NAS must never receive
/// an assertion from another NAS sharing the same distribution RP.
#[cfg(test)]
pub(super) fn validate_response(
    kind: &str,
    response: &Value,
    expected_handle: &[u8; 16],
) -> Result<(), String> {
    if response["type"] != "public-key" || !response["response"].is_object() {
        return Err("The platform returned an invalid passkey credential.".into());
    }
    match kind {
        "registration" => Ok(()),
        "assertion" if handle(&response["response"]["userHandle"])? == *expected_handle => Ok(()),
        _ => Err("The selected passkey belongs to a different NAS account.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn server() -> ServerAddress {
        ServerAddress {
            endpoint_id: [1; 32],
            server_certificate_sha256: [2; 32],
            service: "bluefin/connect/1".into(),
            direct_addresses: vec!["192.0.2.4:4433".parse().unwrap()],
            relay_urls: vec![],
        }
    }
    fn options(kind: &str) -> Value {
        let public = match kind {
            "assertion" => json!({"rpId":"accounts.example","challenge":"AQID"}),
            "registration" => json!({"rp":{"id":"accounts.example"},"challenge":"AQID",
                "user":{"id":"yHb_gwWt1l1xeKtETfWsuA"}}),
            _ => Value::Null,
        };
        json!({"kind":kind,"rpId":"accounts.example","origin":"https://accounts.example",
            "accountBindingId":"11111111111111111111111111111111","publicKey":public})
    }

    #[test]
    fn native_profile_allows_account_verification_and_platform_credentials_in_this_app() {
        for kind in ["account_verification", "assertion", "registration"] {
            assert!(validate(&options(kind), "https://accounts.example", &server()).is_ok());
        }
    }

    #[test]
    fn another_web_origin_never_receives_a_passkey_handoff() {
        for kind in ["account_verification", "assertion", "registration"] {
            for origin in [
                "https://other.example",
                "http://accounts.example",
                "https://accounts.example:8443",
                "https://accounts.example/",
            ] {
                assert!(validate(&options(kind), origin, &server()).is_err());
            }
        }
    }

    #[test]
    fn profile_and_platform_rp_must_match_exactly() {
        for field in ["rpId", "origin"] {
            let mut value = options("assertion");
            value[field] = json!("https://other.example");
            assert!(validate(&value, "https://accounts.example", &server()).is_err());
        }
        let mut assertion = options("assertion");
        assertion["publicKey"]["rpId"] = json!("other.example");
        assert!(validate(&assertion, "https://accounts.example", &server()).is_err());
        let mut registration = options("registration");
        registration["publicKey"]["rp"]["id"] = json!("other.example");
        assert!(validate(&registration, "https://accounts.example", &server()).is_err());
        let mut verification = options("account_verification");
        verification["publicKey"] = json!({});
        assert!(validate(&verification, "https://accounts.example", &server()).is_err());
        assert!(validate(&options("verified"), "https://accounts.example", &server()).is_err());
    }

    #[test]
    fn same_rp_registration_and_assertion_are_bound_to_endpoint_certificate_and_service() {
        let registration = options("registration");
        let assertion = options("assertion");
        let credential =
            json!({"type":"public-key","response":{"userHandle":"yHb_gwWt1l1xeKtETfWsuA"}});
        let expected = validate(&assertion, "https://accounts.example", &server()).unwrap();
        assert!(validate_response("assertion", &credential, &expected).is_ok());
        for change in 0..3 {
            let mut other = server();
            match change {
                0 => other.endpoint_id = [3; 32],
                1 => other.server_certificate_sha256 = [3; 32],
                _ => other.service = "bluefin/connect/2".into(),
            }
            assert!(validate(&registration, "https://accounts.example", &other).is_err());
            let other_handle = validate(&assertion, "https://accounts.example", &other).unwrap();
            assert_ne!(other_handle, expected);
            assert!(validate_response("assertion", &credential, &other_handle).is_err());
        }
    }

    #[test]
    fn binding_and_assertion_user_handle_are_required_and_canonical() {
        for binding in [
            Value::Null,
            json!(""),
            json!("0".repeat(32)),
            json!("A".repeat(32)),
            json!("1".repeat(31)),
        ] {
            let mut value = options("assertion");
            value["accountBindingId"] = binding;
            assert!(validate(&value, "https://accounts.example", &server()).is_err());
        }
        let mut another_account = options("registration");
        another_account["accountBindingId"] = json!("2".repeat(32));
        assert!(validate(&another_account, "https://accounts.example", &server()).is_err());
        let expected =
            validate(&options("assertion"), "https://accounts.example", &server()).unwrap();
        for user in [
            Value::Null,
            json!(""),
            json!("AQID"),
            json!("yHb_gwWt1l1xeKtETfWsuA=="),
            json!("yHb/gwWt1l1xeKtETfWsuA"),
            json!("AQEBAQEBAQEBAQEBAQEBAQ"),
        ] {
            assert!(
                validate_response(
                    "assertion",
                    &json!({"type":"public-key","response":{"userHandle":user}}),
                    &expected
                )
                .is_err()
            );
        }
    }
}

#[cfg(test)]
mod device_connection_tests {
    use super::*;
    #[test]
    fn only_explicit_key_connect_and_device_approval_skip_legacy_credentials() {
        let mut invite = ConnectInvite {
            authority_id: [1; 32],
            authority_generation: 1,
            authority_epoch: [2; 32],
            endpoint_id: [3; 32],
            server_certificate_sha256: [4; 32],
            invitation_id: [5; 32],
            secret: [6; 32],
            expires_at_unix_ms: 1000,
            service: "bluefin/connect/1".into(),
            intent: InviteIntent::DeviceConnect,
            account_hint: Some([1; 32]),
            relay_urls: vec![],
            direct_addresses: vec!["127.0.0.1:12345".parse().unwrap()],
        };
        for intent in [InviteIntent::DeviceConnect, InviteIntent::DeviceApproval] {
            invite.intent = intent;
            assert!(require_device_connection(&invite).is_ok());
        }
        for intent in [InviteIntent::Login, InviteIntent::Signup] {
            invite.intent = intent;
            assert!(require_device_connection(&invite).is_err());
        }
        invite.intent = InviteIntent::DeviceConnect;
        invite.service = "bluefin/peer-link/2".into();
        assert!(require_device_connection(&invite).is_err());
    }
}
