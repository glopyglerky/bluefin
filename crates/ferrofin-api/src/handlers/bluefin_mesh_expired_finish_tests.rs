//! Expiry recovery uses the production PQ router and immutable receipt owner.
use super::*;

async fn expire(f: &Fixture, start: &Value) {
    let challenge = start["body"]["challenge_id"].as_str().unwrap();
    // Advance the invitation's durable deadline without rewriting the immutable
    // signed claim evidence. The published local Begin can still appear live.
    sqlx::query("UPDATE BluefinMeshInvites SET Expires=? WHERE ClaimChallengeId=?")
        .bind(now() - 1)
        .bind(challenge)
        .execute(f.db.writer())
        .await
        .unwrap();
    if let Some(pending) = f.service.pending.lock().await.get_mut(challenge) {
        pending.expires = now() - 1;
    }
}

async fn restart(wire: Wire, seed: u8) -> Wire {
    let Wire {
        mut f,
        address: previous,
        stop,
        task,
    } = wire;
    stop.send(true).unwrap();
    task.await.unwrap();
    let server = PqcEndpoint::server(
        &DeviceIdentity::from_seed([seed; 32]).unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        vec![],
        SERVICE,
    )
    .await
    .unwrap();
    let address = server.server_address().unwrap();
    assert_eq!(
        address.identity(),
        previous.identity(),
        "restart preserves the pinned authority, not its route"
    );
    f.service = Service::new_with_native_passkeys(
        f.db.clone(),
        "https://unreachable-nas.example",
        address.clone(),
        None,
        Some(&profile()),
    )
    .await
    .unwrap();
    f.state = f.state.clone().with_mesh_accounts(f.service.clone());
    let (stop, stopping) = tokio::sync::watch::channel(false);
    let state = f.state.clone();
    let task = tokio::spawn(async move {
        let result = crate::mesh_transport::run(
            server,
            state.clone(),
            crate::create_router(state),
            stopping,
        )
        .await
        .unwrap();
        assert!(result.endpoint_closed);
    });
    Wire {
        f,
        address,
        stop,
        task,
    }
}

async fn wait_receipt(wire: &Wire, id: u8) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM BluefinMeshReceipts WHERE RequestId=?)",
            )
            .bind(vec![id; 32])
            .fetch_one(wire.f.db.pool())
            .await
            .unwrap();
            if exists {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

async fn no_grant(f: &Fixture, receipt_count: i64) {
    assert_eq!(counts(f).await, (0, 0, receipt_count));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM BluefinMeshSignups")
            .fetch_one(f.db.pool())
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM Devices WHERE DeviceId LIKE 'bluefin-mesh:%'"
        )
        .fetch_one(f.db.pool())
        .await
        .unwrap(),
        0
    );
}

#[tokio::test]
async fn mesh_native_unsent_finish_expiry_commits_one_terminal_receipt_over_pq() {
    let wire = Wire::new(150).await;
    let user = account(&wire.f, "unsent_expired_native").await;
    let device = DeviceIdentity::from_seed([151; 32]).unwrap();
    let client = PqcEndpoint::client(&device).await.unwrap();
    let start = wire.begin(&client, &device, user, 1).await;
    let registration = wire.options(&client, &start, 2, Some(PASSWORD)).await;
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let finish = finish_request(
        &start,
        &device,
        3,
        credential(&mut authenticator, &registration, &wire.address),
    );
    assert!(
        wire.f
            .service
            .pending
            .lock()
            .await
            .get(start["body"]["challenge_id"].as_str().unwrap())
            .unwrap()
            .finish_attempt
            .is_none()
    );
    no_grant(&wire.f, 0).await;
    expire(&wire.f, &start).await;

    // The first ever delivery occurs after expiry, and its committed reply is lost.
    let mut lost = client.connect_server(&wire.address).await.unwrap();
    lost.send(&finish).await.unwrap();
    wait_receipt(&wire, 3).await;
    lost.abort();
    let stored = wire.stored(&finish).await;
    assert_eq!(
        verified(&stored, &finish),
        Some(FinishRejectionReason::ClaimExpired)
    );
    assert_eq!(wire.request(&client, &finish).await, stored);
    no_grant(&wire.f, 1).await;
    let (state, terminal): (String, Option<Vec<u8>>) = sqlx::query_as(
        "SELECT State,ClaimExpiredRequestId FROM BluefinMeshInvites WHERE ClaimChallengeId=?",
    )
    .bind(start["body"]["challenge_id"].as_str().unwrap())
    .fetch_one(wire.f.db.pool())
    .await
    .unwrap();
    assert_eq!(state, "revoked");
    assert_eq!(terminal, Some(vec![3; 32]));
    for field in [
        "request_id",
        "challenge_id",
        "passkey_response",
        "device_signature",
    ] {
        let mut wrong = finish.clone();
        wrong["body"][field] = match field {
            "request_id" => json!(vec![4u8; 32]),
            "challenge_id" => json!("f".repeat(64)),
            "passkey_response" => json!({"different":"credential"}),
            _ => json!(vec![0u8; bluefin_mesh_connect::protocol::ML_DSA_65_SIGNATURE_BYTES]),
        };
        assert_eq!(
            wire.request(&client, &wrong).await["body"]["type"],
            "error",
            "{field}"
        );
    }
    let other = DeviceIdentity::from_seed([152; 32]).unwrap();
    let thief = PqcEndpoint::client(&other).await.unwrap();
    assert_eq!(wire.request(&thief, &finish).await["body"]["type"], "error");
    thief.close().await;
    assert_eq!(
        wire.request(&client, &options_request(&start, 5, None))
            .await["body"]["type"],
        "error"
    );
    assert_eq!(
        wire.begin(&client, &device, user, 6).await["body"]["type"],
        "begin_result"
    );
    no_grant(&wire.f, 1).await;
    client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_native_expired_finish_recovers_after_pending_eviction_and_restart_over_pq() {
    let wire = Wire::new(153).await;
    let user = account(&wire.f, "restarted_expired_native").await;
    let device = DeviceIdentity::from_seed([154; 32]).unwrap();
    let client = PqcEndpoint::client(&device).await.unwrap();
    let start = wire.begin(&client, &device, user, 1).await;
    let registration = wire.options(&client, &start, 2, Some(PASSWORD)).await;
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let finish = finish_request(
        &start,
        &device,
        3,
        credential(&mut authenticator, &registration, &wire.address),
    );
    expire(&wire.f, &start).await;
    assert_eq!(
        wire.begin(&client, &device, user, 4).await["body"]["type"],
        "begin_result"
    );
    assert!(
        !wire
            .f
            .service
            .pending
            .lock()
            .await
            .contains_key(start["body"]["challenge_id"].as_str().unwrap())
    );
    let wire = restart(wire, 153).await;
    assert!(wire.f.service.pending.lock().await.is_empty());
    let rejected = wire.request(&client, &finish).await;
    assert_eq!(
        verified(&rejected, &finish),
        Some(FinishRejectionReason::ClaimExpired)
    );
    no_grant(&wire.f, 1).await;
    let wire = restart(wire, 153).await;
    assert_eq!(
        wire.request(&client, &finish).await,
        rejected,
        "the exact tombstone is durable across another epoch"
    );
    client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_native_expired_unsent_signup_cannot_issue_an_account_or_approval_over_pq() {
    let wire = Wire::new(155).await;
    let device = DeviceIdentity::from_seed([156; 32]).unwrap();
    let client = PqcEndpoint::client(&device).await.unwrap();
    let start = wire
        .request(
            &client,
            &envelope(Request::Begin {
                request_id: [1; 32],
                invitation: wire.f.invite(InviteIntent::Signup, None).await,
                device_public_key: device.public_key(),
                device_label: "Expired signup".into(),
                account_name: Some("expired_native_signup".into()),
            }),
        )
        .await;
    let registration = wire.options(&client, &start, 2, None).await;
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let finish = finish_request(
        &start,
        &device,
        3,
        credential(&mut authenticator, &registration, &wire.address),
    );
    expire(&wire.f, &start).await;
    let rejected = wire.request(&client, &finish).await;
    assert_eq!(
        verified(&rejected, &finish),
        Some(FinishRejectionReason::ClaimExpired)
    );
    assert_eq!(wire.request(&client, &finish).await, rejected);
    no_grant(&wire.f, 1).await;
    assert!(
        wire.f
            .state
            .users
            .get_user_by_name("expired_native_signup")
            .await
            .unwrap()
            .is_none()
    );
    client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_native_expiry_never_reclassifies_a_successful_receipt_over_pq() {
    let wire = Wire::new(157).await;
    let user = account(&wire.f, "successful_expired_claim").await;
    let device = DeviceIdentity::from_seed([158; 32]).unwrap();
    let client = PqcEndpoint::client(&device).await.unwrap();
    let start = wire.begin(&client, &device, user, 1).await;
    let registration = wire.options(&client, &start, 2, Some(PASSWORD)).await;
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let finish = finish_request(
        &start,
        &device,
        3,
        credential(&mut authenticator, &registration, &wire.address),
    );
    let issued = wire.request(&client, &finish).await;
    assert_eq!(issued["body"]["session"]["kind"], "session");
    expire(&wire.f, &start).await;
    assert_eq!(
        wire.request(&client, &finish).await,
        issued,
        "claim expiry cannot replace a successful receipt"
    );
    let session = issued["body"]["session"]["id"].as_str().unwrap();
    wire.f
        .service
        .revoke_session(&wire.f.state, &device.public_key(), session, [4; 32])
        .await
        .unwrap();
    let refused = wire.request(&client, &finish).await;
    assert_eq!(refused["body"]["type"], "error");
    assert_eq!(
        verified(&refused, &finish),
        None,
        "a denied historical grant is not proven unissued"
    );
    let mut another = finish.clone();
    another["body"]["request_id"] = json!(vec![5u8; 32]);
    assert_eq!(
        wire.request(&client, &another).await["body"]["type"],
        "error"
    );
    assert_eq!(wire.stored(&finish).await, issued);
    assert_eq!(counts(&wire.f).await, (1, 1, 1));
    client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_native_expiry_receipt_failure_rolls_back_terminal_claim_retirement() {
    let f = fixture().await;
    let user = account(&f, "expired_receipt_rollback").await;
    let device = DeviceIdentity::from_seed([159; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &device,
        1,
        None,
    )
    .await;
    let registration = options(&f, &device, &start, Some(PASSWORD)).await;
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let finish = finish_request(
        &start,
        &device,
        2,
        credential(&mut authenticator, &registration, &f.service.address),
    );
    expire(&f, &start).await;
    sqlx::query("CREATE TRIGGER FailExpiryReceipt BEFORE INSERT ON BluefinMeshReceipts BEGIN SELECT RAISE(ABORT,'fixture expiry receipt failure'); END").execute(f.db.writer()).await.unwrap();
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), finish.clone())
            .await
            .is_err()
    );
    no_grant(&f, 0).await;
    let (state, terminal): (String, Option<Vec<u8>>) = sqlx::query_as(
        "SELECT State,ClaimExpiredRequestId FROM BluefinMeshInvites WHERE ClaimChallengeId=?",
    )
    .bind(start["body"]["challenge_id"].as_str().unwrap())
    .fetch_one(f.db.pool())
    .await
    .unwrap();
    assert_eq!(state, "claimed");
    assert!(
        terminal.is_none(),
        "the app has no proof until both writes commit"
    );
    sqlx::query("DROP TRIGGER FailExpiryReceipt")
        .execute(f.db.writer())
        .await
        .unwrap();
    let rejected = f
        .service
        .handle(&f.state, &device.public_key(), finish.clone())
        .await
        .unwrap();
    assert_eq!(
        verified(&rejected, &finish),
        Some(FinishRejectionReason::ClaimExpired)
    );
    no_grant(&f, 1).await;
}

#[tokio::test]
async fn mesh_native_expiry_requires_original_pin_generation_authority_and_native_claim() {
    for condition in [
        "pin",
        "generation",
        "authority",
        "legacy",
        "unknown_challenge",
        "signature",
        "live",
    ] {
        let f = fixture().await;
        let user = account(&f, "invalid_expiry_claim").await;
        let device = DeviceIdentity::from_seed([160; 32]).unwrap();
        let start = begin(
            &f,
            f.invite(InviteIntent::Login, Some(user)).await,
            &device,
            1,
            None,
        )
        .await;
        let registration = if condition == "legacy" {
            None
        } else {
            Some(options(&f, &device, &start, Some(PASSWORD)).await)
        };
        let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
        let credential = registration.as_ref().map_or_else(
            || json!({}),
            |options| credential(&mut authenticator, options, &f.service.address),
        );
        let mut finish = finish_request(&start, &device, 2, credential);
        if condition != "live" {
            expire(&f, &start).await;
        }
        let mut address = f.service.address.clone();
        match condition {
            "pin" => address.server_certificate_sha256[0] ^= 1,
            "generation" => {
                sqlx::query("UPDATE BluefinMeshAuthority SET Generation=Generation+1")
                    .execute(f.db.writer())
                    .await
                    .unwrap();
            }
            "authority" => {
                sqlx::query("UPDATE BluefinMeshAuthority SET AuthorityId=?")
                    .bind(vec![161u8; 32])
                    .execute(f.db.writer())
                    .await
                    .unwrap();
            }
            "unknown_challenge" => finish["body"]["challenge_id"] = json!("f".repeat(64)),
            "signature" => {
                finish["body"]["device_signature"] =
                    json!(vec![0u8; bluefin_mesh_connect::protocol::ML_DSA_65_SIGNATURE_BYTES]);
            }
            _ => {}
        }
        let restarted = Service::new_with_native_passkeys(
            f.db.clone(),
            "https://unreachable-nas.example",
            address,
            None,
            Some(&profile()),
        )
        .await
        .unwrap();
        assert!(
            restarted
                .handle(&f.state, &device.public_key(), finish)
                .await
                .is_err(),
            "{condition}"
        );
        no_grant(&f, 0).await;
    }
}

#[tokio::test]
async fn mesh_native_expiry_does_not_guess_missing_durable_challenge_evidence() {
    let f = fixture().await;
    let device = DeviceIdentity::from_seed([162; 32]).unwrap();
    let invite = f.invite(InviteIntent::Signup, None).await;
    let begin = Request::Begin {
        request_id: [1; 32],
        invitation: invite.clone(),
        device_public_key: device.public_key(),
        device_label: "Legacy claim".into(),
        account_name: None,
    };
    let begin_hash = begin.fingerprint().unwrap();
    let challenge = "a".repeat(64);
    let proof = format!(
        "bluefin-mesh-device-v1:{}:{}:{}:{}",
        hex(&f.service.authority),
        hex(&f.service.epoch),
        challenge,
        hex(&begin_hash)
    );
    // This is the exact durable shape retained by an upgraded old claim. The
    // peer can sign its remembered challenge, but the owner cannot prove it.
    sqlx::query("UPDATE BluefinMeshInvites SET State='claimed',ClaimedDevice=?,ClaimRequestId=?,ClaimRequestHash=?,Expires=? WHERE Id=?")
        .bind(device.public_key()).bind(vec![1u8;32]).bind(begin_hash.to_vec()).bind(now()-1).bind(invite.invitation_id.to_vec())
        .execute(f.db.writer()).await.unwrap();
    let finish = envelope(Request::Finish {
        request_id: [2; 32],
        challenge_id: challenge,
        passkey_response: json!({}),
        device_signature: device.sign(proof.as_bytes()).unwrap(),
    });
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), finish)
            .await
            .is_err()
    );
    no_grant(&f, 0).await;
}

#[tokio::test]
async fn mesh_native_expiry_after_writer_wait_commits_rejection_in_the_grant_transaction() {
    use std::future::{Future, poll_fn};
    for memory_deadline in [false, true] {
        let mut f = Fixture::file_backed().await;
        f.service = Service::new_with_native_passkeys(
            f.db.clone(),
            "https://unreachable-nas.example",
            address(),
            None,
            Some(&profile()),
        )
        .await
        .unwrap();
        let user = account(&f, "native_writer_expiry").await;
        let device = DeviceIdentity::from_seed([163; 32]).unwrap();
        let start = begin(
            &f,
            f.invite(InviteIntent::Login, Some(user)).await,
            &device,
            1,
            None,
        )
        .await;
        let registration = options(&f, &device, &start, Some(PASSWORD)).await;
        let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
        let finish = finish_request(
            &start,
            &device,
            2,
            credential(&mut authenticator, &registration, &f.service.address),
        );
        let challenge = start["body"]["challenge_id"].as_str().unwrap();
        let deadline = now() + 1000;
        sqlx::query("UPDATE BluefinMeshInvites SET Expires=? WHERE ClaimChallengeId=?")
            .bind(deadline)
            .bind(challenge)
            .execute(f.db.writer())
            .await
            .unwrap();
        if memory_deadline {
            f.service
                .pending
                .lock()
                .await
                .get_mut(challenge)
                .unwrap()
                .expires = deadline;
        }
        let writer = f.db.writer().begin_with("BEGIN IMMEDIATE").await.unwrap();
        let (reached, prechecked) = tokio::sync::oneshot::channel();
        *f.service.finish_precheck.lock().unwrap() = Some(reached);
        let peer = device.public_key();
        let mut prechecked = Box::pin(prechecked);
        let mut attempt = Box::pin(f.service.handle(&f.state, &peer, finish.clone()));
        poll_fn(|cx| {
            assert!(
                attempt.as_mut().poll(cx).is_pending(),
                "Finish must wait behind the writer"
            );
            prechecked.as_mut().poll(cx)
        })
        .await
        .unwrap();
        // This observer fires after real WebAuthn/account verification. The
        // mutation is blocked only at writer admission, not at its initial read.
        tokio::time::sleep(std::time::Duration::from_millis(
            u64::try_from((deadline - now()).max(0)).unwrap() + 2,
        ))
        .await;
        writer.rollback().await.unwrap();
        let rejected = attempt.await.unwrap();
        assert_eq!(
            verified(&rejected, &finish),
            Some(FinishRejectionReason::ClaimExpired)
        );
        assert_eq!(
            f.service.handle(&f.state, &peer, finish).await.unwrap(),
            rejected
        );
        no_grant(&f, 1).await;
    }
}
