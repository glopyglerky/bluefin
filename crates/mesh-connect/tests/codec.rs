use mesh_connect::{ConnectInvite, Error, InviteIntent, protocol};
use serde_json::Value;

fn fixture() -> (ConnectInvite, Value) {
    let f: Value = serde_json::from_str(include_str!("fixtures/invite-v1.json")).unwrap();
    (serde_json::from_value(f["invite"].clone()).unwrap(), f)
}
#[test]
fn independent_binary_fixture_and_all_text_entry_forms_agree() {
    let (invite, f) = fixture();
    let bytes = invite.to_bytes().unwrap();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, f["binary_hex"]);
    assert_eq!(invite.to_code().unwrap(), f["code"]);
    assert_eq!(invite.to_uri().unwrap(), f["uri"]);
    for text in [
        f["code"].as_str().unwrap().to_owned(),
        f["code"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .replace('-', " \n"),
        f["uri"].as_str().unwrap().to_owned(),
        format!("bluefin://connect/{}", invite.to_code().unwrap()),
        invite.to_code().unwrap().replace('-', ""),
    ] {
        assert_eq!(
            ConnectInvite::parse_at(&text, 1_900_000_000_000).unwrap(),
            invite
        );
    }
}

#[test]
fn approved_device_capsule_and_enroll_cannot_enter_the_passkey_begin_path() {
    let (mut invite, _) = fixture();
    invite.intent = InviteIntent::DeviceApproval;
    invite.account_hint = Some([19; 32]);
    let code = invite.to_code().unwrap();
    assert_eq!(ConnectInvite::parse(&code).unwrap(), invite);
    let request = protocol::Request::DeviceEnroll {
        request_id: [17; 32],
        invitation: invite.clone(),
        device_label: "Phone".into(),
    };
    request.validate().unwrap();
    let encoded = serde_json::to_value(&request).unwrap();
    assert_eq!(encoded["type"], "device_enroll");
    assert_eq!(encoded["invitation"]["intent"], "device_approval");
    let restored: protocol::Request = serde_json::from_value(encoded).unwrap();
    assert_eq!(
        restored.fingerprint().unwrap(),
        request.fingerprint().unwrap()
    );
    assert!(
        protocol::Request::Begin {
            request_id: [1; 32],
            invitation: invite.clone(),
            device_public_key: vec![1; 1952],
            device_label: "Phone".into(),
            account_name: None
        }
        .validate()
        .is_err()
    );
    for label in ["", "Phone\nTV"] {
        assert!(
            protocol::Request::DeviceEnroll {
                request_id: [1; 32],
                invitation: invite.clone(),
                device_label: label.into()
            }
            .validate()
            .is_err()
        );
    }
    assert!(
        protocol::Request::DeviceEnroll {
            request_id: [0; 32],
            invitation: invite.clone(),
            device_label: "Phone".into()
        }
        .validate()
        .is_err()
    );
    let mut missing = invite.clone();
    missing.account_hint = None;
    assert!(missing.validate().is_err());
    invite.intent = InviteIntent::Login;
    assert!(
        protocol::Request::DeviceEnroll {
            request_id: [1; 32],
            invitation: invite,
            device_label: "Phone".into()
        }
        .validate()
        .is_err()
    );
}
#[test]
fn malformed_unknown_and_expired_codes_fail_closed_without_echoing_secret() {
    let (invite, _) = fixture();
    assert!(matches!(
        invite.validate_at(invite.expires_at_unix_ms),
        Err(Error::Expired)
    ));
    let mut bytes = invite.to_bytes().unwrap();
    bytes[70] ^= 1;
    assert!(matches!(
        ConnectInvite::from_bytes(&bytes),
        Err(Error::Checksum)
    ));
    bytes[2] = 2;
    assert!(matches!(
        ConnectInvite::from_bytes(&bytes),
        Err(Error::UnsupportedVersion)
    ));
    let code = invite.to_code().unwrap();
    for bad in [
        format!("{code}0"),
        format!("{code}="),
        format!("https://example.com/{code}"),
        format!("{code}☃"),
        "X".repeat(2049),
    ] {
        assert!(ConnectInvite::parse(&bad).is_err());
    }
    let debug = format!("{invite:?}");
    assert!(debug.contains("REDACTED"));
    assert!(!debug.contains(&code));
    assert!(!debug.contains("6, 6, 6"));
}
#[test]
fn untrusted_relay_fields_and_ambiguous_address_forms_are_rejected() {
    let (mut invite, _) = fixture();
    for bad in [
        "http://relay.example/",
        "https://user@relay.example/",
        "https://relay.example/?token=x",
        "https://relay.example/#x",
        "https://relay.example/path",
        "https://relay.example",
        "https://RELAY.example/",
    ] {
        invite.relay_urls = vec![bad.into()];
        assert!(invite.to_code().is_err());
    }
    let (mut invite, _) = fixture();
    invite.direct_addresses.push(invite.direct_addresses[0]);
    assert!(invite.validate().is_err());
    invite.direct_addresses = vec!["[fe80::1%5]:4433".parse().unwrap()];
    assert!(invite.validate().is_err());
}
#[test]
fn persistent_server_address_does_not_keep_one_use_capability() {
    let (invite, _) = fixture();
    let address = serde_json::to_string(&invite.server_address()).unwrap();
    assert!(!address.contains("secret"));
    assert!(!address.contains("invitation_id"));
    assert!(!address.contains("expires_at"));
    assert!(!address.contains("account_hint"));
}
#[test]
fn login_cannot_supply_signup_account_and_frames_are_bounded() {
    let (invite, _) = fixture();
    let request = protocol::Request::Begin {
        request_id: [7; 32],
        invitation: invite,
        device_public_key: vec![1; 1952],
        device_label: "Phone".into(),
        account_name: Some("admin".into()),
    };
    assert!(request.validate().is_err());
    assert!(protocol::decode::<Value>(&vec![b' '; 65537]).is_err());
    assert!(
        protocol::decode::<protocol::Envelope<protocol::Request>>(
            br#"{"version":1,"body":{"type":"future"}}"#
        )
        .is_err()
    );
    let (mut invite, _) = fixture();
    invite.intent = InviteIntent::Signup;
    assert!(
        protocol::Request::Begin {
            request_id: [7; 32],
            invitation: invite,
            device_public_key: vec![1; 1952],
            device_label: "Phone".into(),
            account_name: Some("new-user".into())
        }
        .validate()
        .is_ok()
    );
}

#[test]
fn device_connect_is_an_explicit_owner_capability_with_separate_codec_and_begin_fences() {
    let (mut invitation, _) = fixture();
    let old_login = invitation.to_code().unwrap();
    invitation.intent = InviteIntent::DeviceConnect;
    invitation.account_hint = Some([41; 32]);
    let code = invitation.to_code().unwrap();
    assert_ne!(code, old_login);
    assert_eq!(ConnectInvite::parse(&code).unwrap(), invitation);
    let request = protocol::Request::DeviceEnroll {
        request_id: [42; 32],
        invitation: invitation.clone(),
        device_label: "Bluefin TV".into(),
    };
    request.validate().unwrap();
    let wire = serde_json::to_value(&request).unwrap();
    assert_eq!(wire["invitation"]["intent"], "device_connect");
    let restored: protocol::Request = serde_json::from_value(wire).unwrap();
    assert_eq!(
        restored.fingerprint().unwrap(),
        request.fingerprint().unwrap()
    );
    assert!(
        protocol::Request::Begin {
            request_id: [43; 32],
            invitation: invitation.clone(),
            device_public_key: vec![1; protocol::ML_DSA_65_PUBLIC_KEY_BYTES],
            device_label: "TV".into(),
            account_name: None,
        }
        .validate()
        .is_err()
    );
    invitation.account_hint = None;
    assert!(invitation.validate().is_err());
}

#[test]
fn device_enroll_resolution_and_rejection_require_the_exact_operation_and_all_four_bindings() {
    use sha2::{Digest, Sha256};
    let (mut invitation, _) = fixture();
    invitation.intent = InviteIntent::DeviceConnect;
    invitation.account_hint = Some([51; 32]);
    let request = protocol::Request::DeviceEnroll {
        request_id: [52; 32],
        invitation: invitation.clone(),
        device_label: "TV".into(),
    };
    let key = vec![53; protocol::ML_DSA_65_PUBLIC_KEY_BYTES];
    let response = protocol::Response::DeviceEnrollRejected {
        request_id: request.request_id(),
        request_hash: request.fingerprint().unwrap(),
        invitation_id: invitation.invitation_id,
        device_fingerprint: Sha256::digest(&key).into(),
    };
    assert!(
        response
            .verified_device_enroll_rejection(&request, &key)
            .unwrap()
    );
    for field in [
        "request_id",
        "request_hash",
        "invitation_id",
        "device_fingerprint",
    ] {
        let mut changed = serde_json::to_value(&response).unwrap();
        changed[field] = serde_json::json!(vec![54u8; 32]);
        let changed: protocol::Response = serde_json::from_value(changed).unwrap();
        assert!(
            changed
                .verified_device_enroll_rejection(&request, &key)
                .is_err(),
            "{field}"
        );
    }
    assert!(
        response
            .verified_device_enroll_rejection(&request, &vec![55; key.len()])
            .is_err()
    );
    let mut renamed = request.clone();
    if let protocol::Request::DeviceEnroll { device_label, .. } = &mut renamed {
        *device_label = "Another label".into();
    }
    assert!(
        response
            .verified_device_enroll_rejection(&renamed, &key)
            .is_err()
    );
    let resolution = protocol::DeviceEnrollResolutionRequest::new(request.clone()).unwrap();
    let mut wire = serde_json::to_value(protocol::Envelope::new(resolution)).unwrap();
    assert_eq!(wire["body"]["type"], "device_enroll_resolve");
    assert_eq!(
        wire["body"]["enrollment"],
        serde_json::to_value(&request).unwrap()
    );
    assert!(serde_json::from_value::<protocol::Envelope<protocol::Request>>(wire.clone()).is_err());
    let restored: protocol::Envelope<protocol::DeviceEnrollResolutionRequest> =
        serde_json::from_value(wire.clone()).unwrap();
    restored.require_version().unwrap();
    restored.body.validate().unwrap();
    wire["body"]["unknown"] = serde_json::json!(true);
    assert!(
        serde_json::from_value::<protocol::Envelope<protocol::DeviceEnrollResolutionRequest>>(wire)
            .is_err()
    );
    let other = protocol::Request::Finish {
        request_id: [56; 32],
        challenge_id: "a".repeat(64),
        passkey_response: serde_json::json!({}),
        device_signature: vec![1; protocol::ML_DSA_65_SIGNATURE_BYTES],
    };
    assert!(protocol::DeviceEnrollResolutionRequest::new(other.clone()).is_err());
    assert!(
        response
            .verified_device_enroll_rejection(&other, &key)
            .is_err()
    );
    for code in [
        protocol::FailureCode::Used,
        protocol::FailureCode::Expired,
        protocol::FailureCode::Denied,
    ] {
        assert!(
            !protocol::Response::Error {
                request_id: request.request_id(),
                code
            }
            .verified_device_enroll_rejection(&request, &key)
            .unwrap()
        );
    }
}
