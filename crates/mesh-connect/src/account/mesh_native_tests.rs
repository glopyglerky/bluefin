use super::*;
use crate::protocol::ML_DSA_65_SIGNATURE_BYTES;

fn paired() -> Journal {
    let challenge = "d".repeat(64);
    let address = crate::ServerAddress {
        endpoint_id: [1; 32],
        server_certificate_sha256: [2; 32],
        service: "bluefin/connect/1".into(),
        relay_urls: vec![],
        direct_addresses: vec!["127.0.0.1:12345".parse().unwrap()],
    };
    Journal {
        version: 1,
        device_enrollment: false,
        approval_return: None,
        device_seed: "1".repeat(64),
        device_id: format!("mesh-{}", "e".repeat(64)),
        device_label: None,
        begin_request_id: "a".repeat(64),
        finish_request_id: "b".repeat(64),
        revoke_request_id: "c".repeat(64),
        invitation_expires: 2000,
        code: None,
        account_name: None,
        begin: Some(json!({"challengeId":challenge,"expiresAtUnixMs":1500,
            "passkey":{"browserUrl":format!("https://accounts.example/Bluefin/Accounts/Mesh/Passkey#{}.{}",challenge,"f".repeat(64))},
            "deviceProofMessage":"bluefin-mesh-device-v1:fixture","serverAddress":address,"apiOrigin":"https://accounts.example"})),
        native_passkey_options: None,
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
        passkey_response: json!({"id":"native-credential","type":"public-key","response":{"userHandle":"yHb_gwWt1l1xeKtETfWsuA"}}),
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
    let mut saved = paired();
    saved.native_passkey_options = Some(native_options("assertion"));
    let result = prepare_credential(saved, &json!({"id":"native-credential","type":"public-key","response":{"userHandle":"yHb_gwWt1l1xeKtETfWsuA"}}), 1499, |op, fields| {
        assert_eq!(op, "meshFinishPrepare");
        assert_eq!(fields["passkeyResponse"]["id"], "native-credential");
        assert!(fields["passkeyResponse"]["browser"].is_null());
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
    assert!(
        advance(saved.clone(), "resume", 20_000, |op, fields| {
            assert_eq!(op, "meshFinish");
            assert_eq!(fields["request"], encoded["finish"]);
            Err("Synthetic lost response".into())
        })
        .is_err()
    );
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

fn native_options(kind: &str) -> Value {
    let public = if kind == "account_verification" {
        Value::Null
    } else if kind == "registration" {
        json!({"rp":{"id":"login.bluefin.example"},"challenge":"Y2hhbGxlbmdl","user":{"id":"yHb_gwWt1l1xeKtETfWsuA"}})
    } else {
        json!({"rpId":"login.bluefin.example","challenge":"Y2hhbGxlbmdl"})
    };
    json!({"kind":kind,"rpId":"login.bluefin.example","origin":"https://login.bluefin.example",
        "accountBindingId":"11111111111111111111111111111111","expectedUserHandle":"yHb_gwWt1l1xeKtETfWsuA",
        "username":"fixture-owner","publicKey":public})
}

#[test]
fn native_journal_exposes_in_app_options_without_a_browser_handoff() {
    let mut saved = paired();
    saved.native_passkey_options = Some(native_options("registration"));
    let result = output(Some(&saved), false, "").unwrap();
    assert!(result["view"]["browserUrl"].is_null());
    assert_eq!(result["view"]["passkey"]["kind"], "registration");
    assert_eq!(result["view"]["needsFinishRetry"], false);
    assert!(
        !result["view"]["message"]
            .as_str()
            .unwrap()
            .contains("browser")
    );
    let inspected = Journal::read(&result["journal"]).unwrap();
    let unchanged = advance(inspected, "resume", 1499, |_, _| {
        panic!("Resume must not start a platform prompt")
    })
    .unwrap();
    assert_eq!(unchanged["journal"], result["journal"]);
}

#[test]
fn native_credential_requires_options_and_cannot_replace_an_uncertain_finish() {
    assert!(
        prepare_credential(paired(), &json!({"id":"credential"}), 1499, |_, _| panic!(
            "No validated options"
        ))
        .is_err()
    );
    let mut saved = paired();
    saved.native_passkey_options = Some(json!({"kind":"account_verification","username":"viewer",
        "rpId":"login.bluefin.example","origin":"https://login.bluefin.example","publicKey":null}));
    assert!(
        prepare_credential(saved, &json!({"id":"credential"}), 1499, |_, _| panic!(
            "No verified account"
        ))
        .is_err()
    );
    let mut saved = paired();
    saved.finish = Some(prepared());
    let retry = prepare_credential(saved, &json!({"id":"replacement"}), 20_000, |_, _| {
        panic!("Replay the saved request first")
    })
    .unwrap();
    assert_eq!(retry["journal"]["finish"], prepared());
    assert!(retry["view"]["passkey"].is_null());
    assert_eq!(retry["view"]["needsFinishRetry"], true);
    assert_eq!(retry["again"], true);
}

#[test]
fn native_options_must_match_the_same_canonical_relying_party() {
    let mut saved = paired();
    let mut options = native_options("assertion");
    options["publicKey"]["rpId"] = json!("another.example");
    saved.native_passkey_options = Some(options);
    assert!(Journal::read(&serde_json::to_value(saved).unwrap()).is_err());
    let advanced = advance(paired(), "proceed", 1499, |_, _| {
        panic!("A continue action is not a credential")
    })
    .unwrap();
    assert!(advanced["journal"]["finish"].is_null());
}

#[test]
fn native_passkey_scope_refuses_cross_nas_requests_and_relayed_assertions() {
    let saved = paired();
    let address =
        mesh_connection::address(&saved.begin.as_ref().unwrap()["serverAddress"]).unwrap();
    let mut verification = native_options("account_verification");
    verification
        .as_object_mut()
        .unwrap()
        .remove("expectedUserHandle");
    let checked_verification =
        mesh_connection::validate_native_passkey_options(&address, &verification).unwrap();
    assert_eq!(
        checked_verification["accountBindingId"],
        verification["accountBindingId"]
    );
    assert_eq!(
        checked_verification["expectedUserHandle"],
        "yHb_gwWt1l1xeKtETfWsuA"
    );
    assert!(checked_verification["publicKey"].is_null());
    let creation = native_options("registration");
    let validated = mesh_connection::validate_native_passkey_options(&address, &creation).unwrap();
    assert_eq!(validated["expectedUserHandle"], "yHb_gwWt1l1xeKtETfWsuA");
    let mut other = address.clone();
    other.endpoint_id = [3; 32];
    let other_verification =
        mesh_connection::validate_native_passkey_options(&other, &verification).unwrap();
    assert_ne!(
        other_verification["expectedUserHandle"],
        checked_verification["expectedUserHandle"]
    );
    assert!(
        mesh_connection::validate_native_passkey_options(&other, &creation).is_err(),
        "same RP and account binding cannot replace another NAS credential"
    );
    let mut malicious = creation.clone();
    malicious
        .as_object_mut()
        .unwrap()
        .remove("expectedUserHandle");
    assert!(
        mesh_connection::validate_native_passkey_options(&other, &malicious).is_err(),
        "registration validates publicKey.user.id itself"
    );
    let mut assertion = native_options("assertion");
    assertion
        .as_object_mut()
        .unwrap()
        .remove("expectedUserHandle");
    let other_options =
        mesh_connection::validate_native_passkey_options(&other, &assertion).unwrap();
    let relayed = json!({"type":"public-key","response":{"userHandle":"yHb_gwWt1l1xeKtETfWsuA"}});
    assert!(
        mesh_connection::validate_native_passkey_credential(&other, &other_options, &relayed)
            .is_err(),
        "valid same-RP output cannot be forwarded to another NAS"
    );
    assert!(
        mesh_connection::validate_native_passkey_credential(
            &address,
            &assertion,
            &json!({"type":"public-key","response":{}})
        )
        .is_err(),
        "an absent handle is not an unscoped fallback"
    );
    let mut wrong = paired();
    wrong.native_passkey_options = Some(native_options("assertion"));
    assert!(
        prepare_credential(
            wrong,
            &json!({"type":"public-key","response":{"userHandle":"wrong"}}),
            1499,
            |_, _| panic!("no mismatched assertion may reach Finish preparation")
        )
        .is_err()
    );
}

fn rejection_result(wire: &Value, reason: FinishRejectionReason) -> Value {
    let envelope: Envelope<Request> = serde_json::from_value(wire.clone()).unwrap();
    let hash = envelope.body.fingerprint().unwrap();
    let Request::Finish {
        request_id,
        challenge_id,
        ..
    } = envelope.body
    else {
        panic!("finish fixture");
    };
    json!({"kind":"finish_rejected","requestId":mesh_connection::hex(&request_id),
        "requestHash":mesh_connection::hex(&hash),"challengeId":challenge_id,"reason":reason})
}

#[test]
fn proven_finish_rejection_is_saved_with_a_fresh_id_before_any_new_prompt() {
    let mut saved = paired();
    saved.finish = Some(prepared());
    let original = serde_json::to_value(&saved).unwrap();
    let rejected = rejection_result(
        saved.finish.as_ref().unwrap(),
        FinishRejectionReason::AccountChanged,
    );
    let mut calls = Vec::new();
    let result = advance(saved, "resume", 1499, |operation, fields| {
        calls.push(operation.to_owned());
        match operation {
            "meshFinish" => {
                assert_eq!(fields["request"], original["finish"]);
                Ok(rejected.clone())
            }
            "meshRequestIdCreate" => Ok(json!({"requestId":"5".repeat(64)})),
            _ => panic!("a new prompt or Options must wait for the journal commit"),
        }
    })
    .unwrap();
    assert_eq!(calls, vec!["meshFinish", "meshRequestIdCreate"]);
    assert_eq!(result["finishRejected"], rejected);
    assert_eq!(result["again"], true);
    assert_eq!(result["view"]["needsFinishRetry"], false);
    assert!(result["view"]["passkey"].is_null());
    let persisted = Journal::read(&result["journal"]).unwrap();
    assert!(persisted.finish.is_none());
    assert!(persisted.native_passkey_options.is_none());
    assert_eq!(persisted.finish_request_id, "5".repeat(64));
    assert_eq!(persisted.begin.as_ref().unwrap(), &original["begin"]);
    assert_eq!(
        persisted.device_seed,
        original["deviceSeed"].as_str().unwrap()
    );
    assert!(
        advance(persisted, "resume", 1499, |_, _| panic!(
            "Options are a separate persisted transition"
        ))
        .is_ok()
    );
}

#[test]
fn unbound_rejections_and_generic_denials_preserve_the_exact_prepared_finish() {
    let mut saved = paired();
    saved.finish = Some(prepared());
    let original = serde_json::to_value(&saved).unwrap();
    let rejected = rejection_result(
        saved.finish.as_ref().unwrap(),
        FinishRejectionReason::CredentialChanged,
    );
    for field in ["requestId", "requestHash", "challengeId", "reason"] {
        let mut forged = rejected.clone();
        forged[field] = if field == "reason" {
            json!("unknown")
        } else {
            json!("9".repeat(64))
        };
        assert!(
            advance(saved.clone(), "resume", 1499, |operation, _| {
                assert_eq!(
                    operation, "meshFinish",
                    "a mismatched receipt cannot rotate an identity or prompt"
                );
                Ok(forged.clone())
            })
            .is_err(),
            "{field}"
        );
        assert_eq!(serde_json::to_value(&saved).unwrap(), original);
    }
    for generic in [
        json!({"kind":"error","code":"denied"}),
        json!({"kind":"error","code":"used"}),
        json!({"kind":"finish_rejected"}),
    ] {
        assert!(
            advance(saved.clone(), "resume", 20_000, |operation, _| {
                assert_eq!(operation, "meshFinish");
                Ok(generic.clone())
            })
            .is_err()
        );
        assert_eq!(
            serde_json::to_value(&saved).unwrap(),
            original,
            "expiry cannot clear an uncertain issued receipt"
        );
    }
    assert!(
        advance(saved.clone(), "resume", 20_000, |_, _| Err(
            "lost rejection reply".into()
        ))
        .is_err()
    );
    assert_eq!(serde_json::to_value(&saved).unwrap(), original);
}

#[test]
fn proven_rejection_allows_terminal_cancel_expiry_and_unavailable_account_cleanup() {
    for (discard, now, reason) in [
        (true, 1499, FinishRejectionReason::AccountChanged),
        (false, 1500, FinishRejectionReason::CredentialChanged),
        (false, 1499, FinishRejectionReason::AccountUnavailable),
    ] {
        let mut saved = paired();
        saved.finish = Some(prepared());
        saved.discard_requested = discard;
        let rejected = rejection_result(saved.finish.as_ref().unwrap(), reason);
        let result = advance(saved, "resume", now, |operation, _| {
            assert_eq!(operation, "meshFinish");
            Ok(rejected.clone())
        })
        .unwrap();
        assert!(result["journal"].is_null());
        assert_eq!(result["again"], false);
        assert_eq!(result["view"]["phase"], "empty");
        assert!(result.get("session").is_none());
        assert!(result.get("retiredSession").is_none());
        assert_eq!(result["finishRejected"], rejected);
    }
}

#[test]
fn finish_rejection_ffi_checks_hash_before_the_adapter_mutation_boundary() {
    let request = prepared();
    let result = rejection_result(&request, FinishRejectionReason::AccountChanged);
    assert_eq!(
        mesh_connection::call(
            &json!({"request":request,"result":result}),
            "meshFinishRejectionValidate"
        )
        .unwrap(),
        result
    );
    let mut wrong = result.clone();
    wrong["requestHash"] = json!("9".repeat(64));
    assert!(
        mesh_connection::call(
            &json!({"request":request,"result":wrong}),
            "meshFinishRejectionValidate"
        )
        .is_err()
    );
    let mut wrong = request.clone();
    wrong["version"] = json!(2);
    assert!(
        mesh_connection::call(
            &json!({"request":wrong,"result":result}),
            "meshFinishRejectionValidate"
        )
        .is_err()
    );
}

#[test]
fn proven_claim_expiry_retires_resume_and_cancel_without_a_new_prompt() {
    for cancel in [false, true] {
        let mut saved = paired();
        saved.finish = Some(prepared());
        // A persisted Finish has consumed its options before Resume or Cancel.
        saved.validate().unwrap();
        if cancel {
            let staged = advance(saved, "discard", 1499, |_, _| {
                panic!("Cancel is journaled before network effects")
            })
            .unwrap();
            assert_eq!(staged["again"], true);
            saved = Journal::read(&staged["journal"]).unwrap();
        }
        let original = serde_json::to_value(&saved).unwrap();
        let rejected = rejection_result(
            saved.finish.as_ref().unwrap(),
            FinishRejectionReason::ClaimExpired,
        );
        assert!(
            advance(saved.clone(), "resume", 1499, |operation, fields| {
                assert_eq!(operation, "meshFinish");
                assert_eq!(fields["request"], original["finish"]);
                Err("lost expiry rejection reply".into())
            })
            .is_err()
        );
        assert_eq!(serde_json::to_value(&saved).unwrap(), original);
        for field in ["requestId", "requestHash", "challengeId"] {
            let mut wrong = rejected.clone();
            wrong[field] = json!("9".repeat(64));
            assert!(
                advance(saved.clone(), "resume", 1499, |operation, _| {
                    assert_eq!(operation, "meshFinish");
                    Ok(wrong.clone())
                })
                .is_err(),
                "{field}"
            );
            assert_eq!(serde_json::to_value(&saved).unwrap(), original);
        }
        assert_eq!(
            mesh_connection::call(
                &json!({"request":original["finish"],"result":rejected}),
                "meshFinishRejectionValidate"
            )
            .unwrap(),
            rejected
        );
        let terminal = advance(saved, "resume", 1499, |operation, fields| {
            assert_eq!(
                operation, "meshFinish",
                "no fresh ID, Options or platform prompt may run"
            );
            assert_eq!(fields["request"], original["finish"]);
            Ok(rejected.clone())
        })
        .unwrap();
        assert!(
            terminal["journal"].is_null(),
            "typed remote expiry is terminal even before the local deadline"
        );
        assert_eq!(terminal["again"], false);
        assert_eq!(terminal["view"]["phase"], "empty");
        assert!(
            terminal["view"]["message"]
                .as_str()
                .unwrap()
                .contains("Ask for a new code")
        );
        assert!(terminal.get("session").is_none());
        assert!(terminal.get("retiredSession").is_none());
        assert_eq!(terminal["finishRejected"], rejected);
    }
}

#[test]
fn begin_retries_keep_the_persisted_platform_label_and_legacy_journals_keep_their_label() {
    for label in [
        None,
        Some("Bluefin Windows".to_owned()),
        Some("Bluefin Linux".to_owned()),
    ] {
        let mut saved = paired();
        let begin = saved.begin.take().unwrap();
        let server: crate::ServerAddress =
            serde_json::from_value(begin["serverAddress"].clone()).unwrap();
        let invite = crate::ConnectInvite {
            authority_id: [1; 32],
            authority_generation: 1,
            authority_epoch: [2; 32],
            endpoint_id: server.endpoint_id,
            server_certificate_sha256: server.server_certificate_sha256,
            invitation_id: [3; 32],
            secret: [4; 32],
            expires_at_unix_ms: saved.invitation_expires,
            service: server.service,
            intent: crate::InviteIntent::Login,
            account_hint: None,
            relay_urls: server.relay_urls,
            direct_addresses: server.direct_addresses,
        };
        saved.code = Some(invite.to_code().unwrap());
        saved.device_label = label.clone();
        let persisted = serde_json::to_value(&saved).unwrap();
        let expected = label.as_deref().unwrap_or("Bluefin Android");
        let mut requests = Vec::new();
        for _ in 0..2 {
            let attempt = Journal::read(&persisted).unwrap();
            assert!(
                advance(attempt, "resume", 1, |operation, fields| {
                    assert_eq!(operation, "meshBegin");
                    assert_eq!(fields["deviceLabel"], expected);
                    requests.push(fields);
                    Err("Connection interrupted".into())
                })
                .is_err()
            );
        }
        assert_eq!(requests[0], requests[1]);
    }
}

fn device_invite(intent: InviteIntent) -> ConnectInvite {
    ConnectInvite {
        authority_id: [1; 32],
        authority_generation: 1,
        authority_epoch: [2; 32],
        endpoint_id: [1; 32],
        server_certificate_sha256: [3; 32],
        invitation_id: [4; 32],
        secret: [5; 32],
        expires_at_unix_ms: mesh_onboarding::now_ms().unwrap() + 300_000,
        service: "bluefin/connect/1".into(),
        intent,
        account_hint: if matches!(
            intent,
            InviteIntent::DeviceConnect | InviteIntent::DeviceApproval
        ) {
            Some([1; 32])
        } else {
            None
        },
        relay_urls: vec![],
        direct_addresses: vec!["127.0.0.1:12345".parse().unwrap()],
    }
}
fn enrollment() -> Journal {
    let invite = device_invite(InviteIntent::DeviceConnect);
    let created = call(
        &json!({"code":invite.to_code().unwrap(),"deviceSeed":"4d".repeat(32),
        "deviceLabel":"Bluefin test","relayAllowlist":[]}),
        "meshNativeCreate",
    )
    .unwrap();
    Journal::read(&created["journal"]).unwrap()
}
fn enrollment_session(saved: &Journal) -> Value {
    json!({"kind":"session","id":"4".repeat(64),"userId":"11111111111141118111111111111111",
        "username":"fixture","expiresAtUnixMs":mesh_onboarding::now_ms().unwrap()+60_000,
        "server":saved.enrollment_invite().unwrap().server_address(),
        "apiOrigin":"https://nas.example","authentication":"mldsa65-device"})
}

#[test]
fn installation_key_is_reused_while_enrollment_ids_are_new() {
    let first = enrollment();
    let second = call(
        &json!({"code":first.code,"deviceSeed":first.device_seed,
        "deviceLabel":"Bluefin test"}),
        "meshNativeCreate",
    )
    .unwrap();
    let second = Journal::read(&second["journal"]).unwrap();
    assert_eq!(first.device_seed, second.device_seed);
    assert_eq!(first.device_id, second.device_id);
    assert_ne!(first.begin_request_id, second.begin_request_id);
    assert_ne!(first.finish_request_id, second.finish_request_id);
    assert_ne!(first.revoke_request_id, second.revoke_request_id);
    assert!(first.begin.is_none());
    assert!(first.finish.is_none());
    assert!(first.device_enrollment);
}

#[test]
fn fresh_login_and_signup_never_start_a_native_credential_ceremony() {
    for intent in [InviteIntent::Login, InviteIntent::Signup] {
        let code = device_invite(intent).to_code().unwrap();
        let error = call(
            &json!({"code":code,"accountName":"fixture",
            "deviceSeed":"4d".repeat(32)}),
            "meshNativeCreate",
        )
        .unwrap_err();
        assert!(error.contains("fresh Bluefin Connect code"));
    }
}

#[test]
fn production_legacy_journal_without_finish_is_kept_until_explicit_discard() {
    let old = serde_json::to_value(paired()).unwrap();
    for operation in [
        "meshNativeInspect",
        "meshNativeStep",
        "meshNativePasskeyOptions",
        "meshNativeCredential",
    ] {
        let result = call(
            &json!({"journal":old,"action":"resume","credential":{}}),
            operation,
        )
        .unwrap();
        assert_eq!(result["journal"], old);
        assert_eq!(result["view"]["phase"], "legacy");
        assert!(result["view"]["passkey"].is_null());
        assert_eq!(result["again"], false);
    }
    let discarded = call(&json!({"journal":old,"action":"discard"}), "meshNativeStep").unwrap();
    assert!(discarded["journal"].is_null());
}

#[test]
fn lost_device_enrollment_response_replays_exact_key_code_label_and_id() {
    let saved = enrollment();
    let original = serde_json::to_value(&saved).unwrap();
    let mut calls = Vec::new();
    for _ in 0..2 {
        let restored = Journal::read(&original).unwrap();
        assert!(
            advance(restored, "resume", u64::MAX, |operation, fields| {
                assert_eq!(operation, "meshDeviceEnroll");
                calls.push(fields);
                Err("Synthetic lost reply".into())
            })
            .is_err()
        );
    }
    assert_eq!(calls[0], calls[1]);
    assert_eq!(calls[0]["requestId"], original["beginRequestId"]);
    assert_eq!(calls[0]["code"], original["code"]);
    assert_eq!(calls[0]["deviceLabel"], "Bluefin test");
    assert_eq!(serde_json::to_value(&saved).unwrap(), original);
}

#[test]
fn device_discard_is_saved_before_resolution_and_never_mints_a_new_grant() {
    let saved = enrollment();
    let pending = advance(saved, "discard", 1, |_, _| {
        panic!("Commit discard before effects")
    })
    .unwrap();
    assert_eq!(pending["journal"]["discardRequested"], true);
    let saved = Journal::read(&pending["journal"]).unwrap();
    assert!(
        advance(saved, "resume", 1, |operation, _| {
            assert_eq!(operation, "meshDeviceEnrollResolve");
            Err("Resolution lost".into())
        })
        .is_err()
    );
}

#[test]
fn device_rejection_must_pass_the_exact_shared_verifier_before_erasure() {
    let mut saved = enrollment();
    saved.discard_requested = true;
    let original = serde_json::to_value(&saved).unwrap();
    let mut operations = Vec::new();
    assert!(
        advance(saved.clone(), "resume", 1, |operation, fields| {
            operations.push(operation.to_owned());
            match operation {
                "meshDeviceEnrollResolve" => {
                    Ok(json!({"kind":"device_enroll_rejected","requestId":"9".repeat(64)}))
                }
                "meshDeviceEnrollRejectionValidate" => {
                    assert_eq!(fields["requestId"], original["beginRequestId"]);
                    assert_eq!(fields["code"], original["code"]);
                    assert_eq!(fields["deviceSeed"], original["deviceSeed"]);
                    Err("Wrong exact-request binding".into())
                }
                _ => panic!("Unexpected effect"),
            }
        })
        .is_err()
    );
    assert_eq!(
        operations,
        vec![
            "meshDeviceEnrollResolve",
            "meshDeviceEnrollRejectionValidate"
        ]
    );
    assert_eq!(serde_json::to_value(&saved).unwrap(), original);
}

#[test]
fn a_resolved_prior_grant_is_committed_then_revoked_before_discard() {
    let mut saved = enrollment();
    saved.discard_requested = true;
    let session = enrollment_session(&saved);
    let committed = advance(saved, "resume", 1, |operation, _| {
        assert_eq!(operation, "meshDeviceEnrollResolve");
        Ok(json!({"kind":"session","session":session}))
    })
    .unwrap();
    assert_eq!(committed["journal"]["completion"]["id"], "4".repeat(64));
    let revoked = advance(
        Journal::read(&committed["journal"]).unwrap(),
        "resume",
        1,
        |operation, fields| {
            assert_eq!(operation, "meshRevoke");
            assert_eq!(fields["mesh"]["sessionId"], "4".repeat(64));
            Ok(Value::Null)
        },
    )
    .unwrap();
    assert!(revoked["journal"].is_null());
}

#[test]
fn returned_approval_is_journaled_before_receiver_ack_and_enrollment() {
    let mut saved = enrollment();
    let now = mesh_onboarding::now_ms().unwrap();
    let mut listener = device_invite(InviteIntent::Login);
    listener.service = crate::approval_request::RETURN_SERVICE.into();
    listener.expires_at_unix_ms = now + crate::DEFAULT_CONNECT_WINDOW_SECONDS * 1_000;
    let request = crate::DeviceApprovalRequest::new(
        installation_fingerprint(&saved.device_seed).unwrap(),
        "Bluefin test".into(),
        now,
    )
    .unwrap()
    .with_return(listener)
    .unwrap();
    let mut grant = device_invite(InviteIntent::DeviceApproval);
    grant.expires_at_unix_ms = request.expires_at_unix_ms;
    let delivery = crate::approval_return::Delivery {
        request_hash: request.request_hash().unwrap(),
        delivery_id: [7; 32],
        approval_hash: crate::approval_return::approval_hash(&grant).unwrap(),
        code: grant.to_code().unwrap(),
        recipient_fingerprint: request.recipient_fingerprint,
        sender_endpoint_id: [8; 32],
        sender_certificate_sha256: [9; 32],
    };
    saved.device_enrollment = false;
    saved.code = None;
    saved.invitation_expires = request.expires_at_unix_ms;
    saved.approval_return = Some(ReturnJournal {
        request_code: request.to_code().unwrap(),
        return_nonce: "6".repeat(64),
        delivery: None,
    });
    let pending = advance(saved, "resume", now, |operation, fields| {
        assert_eq!(operation, "meshApprovalReturnListen");
        assert!(fields.get("savedDelivery").is_none());
        Ok(json!({"state":"received","delivery":delivery}))
    })
    .unwrap();
    assert_eq!(
        pending["journal"]["approvalReturn"]["delivery"],
        json!(delivery)
    );
    assert_eq!(pending["journal"]["code"], delivery.code);
    assert_eq!(pending["journal"]["deviceEnrollment"], true);
    let mut calls = Vec::new();
    assert!(
        advance(
            Journal::read(&pending["journal"]).unwrap(),
            "resume",
            now,
            |operation, fields| {
                calls.push(operation.to_owned());
                if operation == "meshApprovalReturnListen" {
                    assert_eq!(fields["savedDelivery"], json!(delivery));
                    Ok(json!({"state":"persisted","delivery":delivery}))
                } else {
                    assert_eq!(operation, "meshDeviceEnroll");
                    assert_eq!(fields["requestId"], pending["journal"]["beginRequestId"]);
                    Err("Transport lost after durable acknowledgement".into())
                }
            }
        )
        .is_err()
    );
    assert_eq!(calls, vec!["meshApprovalReturnListen", "meshDeviceEnroll"]);
}
