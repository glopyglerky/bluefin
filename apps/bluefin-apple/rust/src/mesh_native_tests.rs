use super::*;
use bluefin_mesh_connect::protocol::ML_DSA_65_SIGNATURE_BYTES;

fn paired() -> Journal {
    let challenge = "d".repeat(64);
    let address = bluefin_mesh_connect::ServerAddress {
        endpoint_id: [1; 32],
        server_certificate_sha256: [2; 32],
        service: "bluefin/connect/1".into(),
        relay_urls: vec![],
        direct_addresses: vec!["127.0.0.1:12345".parse().unwrap()],
    };
    Journal {
        version: 1,
        device_seed: "1".repeat(64),
        device_id: format!("mesh-{}", "e".repeat(64)),
        begin_request_id: "a".repeat(64),
        finish_request_id: "b".repeat(64),
        revoke_request_id: "c".repeat(64),
        invitation_expires: 2000,
        code: None,
        account_name: None,
        begin: Some(json!({"challengeId":challenge,"expiresAtUnixMs":1500,
            "passkey":{"browserUrl":format!("https://accounts.example/Bluefin/Accounts/Mesh/Passkey#{}.{}",challenge,"f".repeat(64))},
            "deviceProofMessage":"bluefin-mesh-device-v1:fixture","serverAddress":address,"apiOrigin":"https://accounts.example"})),
        finish: None,
        signup_handle: None,
        completion: None,
        discard_requested: false,
    }
}

fn prepared() -> Value {
    serde_json::to_value(Envelope::new(Request::Finish {
        request_id: [0xbb; 32],
        challenge_id: "d".repeat(64),
        passkey_response: json!({"browser":true}),
        device_signature: vec![3; ML_DSA_65_SIGNATURE_BYTES],
    }))
    .unwrap()
}

fn session() -> Value {
    json!({"kind":"session","id":"4".repeat(64),"userId":"fixture-owner"})
}

#[test]
fn exact_deadline_retires_only_an_attempt_without_prepared_finish() {
    let result = advance(paired(), "resume", 1500, |_, _| {
        panic!("An expired unsent attempt must not contact the owner")
    })
    .unwrap();
    assert!(result["journal"].is_null());
    assert_eq!(result["view"]["phase"], "empty");
}

#[test]
fn preparing_finish_returns_before_the_first_send_and_replay_survives_expiry() {
    let wire = prepared();
    let result = advance(paired(), "proceed", 1499, |op, _| {
        assert_eq!(op, "meshFinishPrepare");
        Ok(json!({"request":wire}))
    })
    .unwrap();
    assert_eq!(result["again"], true);
    let committed = Journal::read(&result["journal"]).unwrap();
    assert_eq!(committed.finish.as_ref().unwrap(), &wire);
    let received = advance(committed, "resume", 20_000, |op, fields| {
        assert_eq!(op, "meshFinish");
        assert_eq!(fields["request"], wire);
        Ok(session())
    })
    .unwrap();
    assert_eq!(received["session"]["sessionId"], "4".repeat(64));
}

#[test]
fn lost_finish_response_retains_the_same_request_for_every_retry() {
    let mut saved = paired();
    saved.finish = Some(prepared());
    let encoded = serde_json::to_value(&saved).unwrap();
    assert!(advance(saved.clone(), "resume", 20_000, |op, fields| {
        assert_eq!(op, "meshFinish");
        assert_eq!(fields["request"], encoded["finish"]);
        Err("Synthetic lost response".into())
    })
    .is_err());
    let restored = Journal::read(&encoded).unwrap();
    let response = advance(restored, "resume", 40_000, |op, fields| {
        assert_eq!(op, "meshFinish");
        assert_eq!(fields["request"], encoded["finish"]);
        Ok(session())
    })
    .unwrap();
    assert_eq!(response["journal"]["finish"], encoded["finish"]);
}

#[test]
fn cancel_is_committed_before_reconciliation_and_revocation() {
    let mut saved = paired();
    saved.finish = Some(prepared());
    let canceled = advance(saved, "discard", 20_000, |_, _| {
        panic!("Persist cancellation before effects")
    })
    .unwrap();
    assert_eq!(canceled["journal"]["discardRequested"], true);
    let reconciled = advance(
        Journal::read(&canceled["journal"]).unwrap(),
        "resume",
        20_000,
        |op, _| {
            assert_eq!(op, "meshFinish");
            Ok(session())
        },
    )
    .unwrap();
    assert!(reconciled["journal"]["completion"].is_object());
    let retired = advance(
        Journal::read(&reconciled["journal"]).unwrap(),
        "resume",
        20_000,
        |op, fields| {
            assert_eq!(op, "meshRevoke");
            assert_eq!(fields["requestId"], "c".repeat(64));
            assert_eq!(fields["mesh"]["sessionId"], "4".repeat(64));
            Ok(Value::Null)
        },
    )
    .unwrap();
    assert!(retired["journal"].is_null());
    assert_eq!(retired["retiredSession"]["sessionId"], "4".repeat(64));
}

#[test]
fn cancel_keeps_pending_signup_key_until_denial_or_grant_reconciliation() {
    let mut saved = paired();
    saved.finish = Some(prepared());
    saved.signup_handle = Some("5".repeat(64));
    saved.discard_requested = true;
    let pending = advance(saved, "resume", 20_000, |op, _| {
        assert_eq!(op, "meshStatus");
        Ok(json!({"state":"pending","session":null}))
    })
    .unwrap();
    assert!(pending["journal"].is_object());
    assert_eq!(pending["view"]["phase"], "disconnecting");
    let denied = advance(
        Journal::read(&pending["journal"]).unwrap(),
        "resume",
        20_000,
        |op, _| {
            assert_eq!(op, "meshStatus");
            Ok(json!({"state":"denied","session":null}))
        },
    )
    .unwrap();
    assert!(denied["journal"].is_null());
}

#[test]
fn another_attempts_finish_or_callback_cannot_advance_the_saved_owner() {
    let mut saved = paired();
    saved.finish = Some(prepared());
    saved.finish.as_mut().unwrap()["body"]["challenge_id"] = json!("9".repeat(64));
    assert!(Journal::read(&serde_json::to_value(saved).unwrap()).is_err());
    let value =
        json!({"journal":paired(),"callback":format!("bluefin://mesh-passkey/{}","9".repeat(64))});
    assert!(call(&value, "meshNativeCallback").is_err());
}

#[test]
fn a_bad_or_unknown_journal_is_preserved_as_an_error_not_empty() {
    let mut value = serde_json::to_value(paired()).unwrap();
    value["version"] = json!(2);
    assert!(call(&json!({"journal":value}), "meshNativeInspect").is_err());
    let mut value = serde_json::to_value(paired()).unwrap();
    value["extraAuthority"] = json!(true);
    assert!(Journal::read(&value).is_err());
}

#[test]
fn a_session_envelope_requires_the_seed_derived_device_and_strips_untrusted_fields() {
    let identity = mesh_connection::call(&json!({}), "meshIdentityCreate").unwrap();
    let mut saved = paired();
    saved.device_seed = identity["deviceSeed"].as_str().unwrap().into();
    saved.device_id = identity["deviceId"].as_str().unwrap().into();
    let mut credential = saved.session(&session()).unwrap();
    credential["token"] = json!("not-mesh-authority");
    credential["iroh"] = json!({"peerId":"untrusted"});
    let request = json!({"session":credential,"relayAllowlist":[]});
    let checked = call(&request, "meshNativeSession").unwrap();
    assert_eq!(checked["deviceId"], identity["deviceId"]);
    assert_eq!(checked["mesh"]["sessionId"], "4".repeat(64));
    assert!(checked.get("token").is_none());
    assert!(checked.get("iroh").is_none());
    assert!(checked["mesh"].get("token").is_none());
    let mut replaced = request.clone();
    replaced["session"]["deviceId"] = json!(format!("mesh-{}", "9".repeat(64)));
    assert!(call(&replaced, "meshNativeSession").is_err());
    let mut replaced = request;
    replaced["session"]["apiOrigin"] = json!("http://accounts.example");
    assert!(call(&replaced, "meshNativeSession").is_err());
}
