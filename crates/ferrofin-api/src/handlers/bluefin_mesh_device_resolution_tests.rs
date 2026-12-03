//! Exact resolution never creates a new session and survives issuer replacement.
use super::*;
use bluefin_mesh_connect::protocol::DeviceEnrollResolutionRequest;

fn resolution(request: &Value) -> Value {
    let original: Envelope<Request> = serde_json::from_value(request.clone()).unwrap();
    original.require_version().unwrap();
    serde_json::to_value(Envelope::new(
        DeviceEnrollResolutionRequest::new(original.body).unwrap(),
    ))
    .unwrap()
}
fn rejected(response: &Value, request: &Value, device: &DeviceIdentity) -> bool {
    let response: Envelope<Response> = serde_json::from_value(response.clone()).unwrap();
    response.require_version().unwrap();
    let original: Envelope<Request> = serde_json::from_value(request.clone()).unwrap();
    response
        .body
        .verified_device_enroll_rejection(&original.body, &device.public_key())
        .unwrap()
}
async fn resolve(f: &Fixture, device: &DeviceIdentity, request: &Value) -> Value {
    f.service
        .handle(&f.state, &device.public_key(), resolution(request))
        .await
        .unwrap()
}
async fn stored_enrollment(f: &Fixture, request: &Value) -> Value {
    let original: Envelope<Request> = serde_json::from_value(request.clone()).unwrap();
    let saved: String =
        sqlx::query_scalar("SELECT Response FROM BluefinMeshReceipts WHERE RequestId=?")
            .bind(original.body.request_id().to_vec())
            .fetch_one(f.db.pool())
            .await
            .unwrap();
    serde_json::from_str(&saved).unwrap()
}

#[tokio::test]
async fn mesh_device_resolution_requires_the_actual_capability_and_approval_key_before_allocation()
{
    let f = Fixture::new().await;
    let user = account(&f, "resolve_capability").await;
    let device = DeviceIdentity::from_seed([231; 32]).unwrap();
    let original = connect_device(&f, user).await;
    for field in [
        "id",
        "secret",
        "epoch",
        "authority",
        "generation",
        "hint",
        "expiry",
        "server",
        "certificate",
        "intent",
    ] {
        let mut invented = original.clone();
        match field {
            "id" => invented.invitation_id = [1; 32],
            "secret" => invented.secret[0] ^= 1,
            "epoch" => invented.authority_epoch[0] ^= 1,
            "authority" => invented.authority_id[0] ^= 1,
            "generation" => invented.authority_generation += 1,
            "hint" => invented.account_hint = Some([2; 32]),
            "expiry" => invented.expires_at_unix_ms += 1,
            "server" => invented.endpoint_id[0] ^= 1,
            "certificate" => invented.server_certificate_sha256[0] ^= 1,
            _ => invented.intent = InviteIntent::DeviceApproval,
        }
        assert!(
            f.service
                .handle(
                    &f.state,
                    &device.public_key(),
                    resolution(&enroll(&invented, 232))
                )
                .await
                .is_err(),
            "{field}"
        );
        assert_eq!(counts(&f).await, (0, 0, 0), "{field}");
        assert_eq!(invite_state(&f, &original).await, "issued", "{field}");
    }
    let approval = approved(&f, user, &device).await;
    let other = DeviceIdentity::from_seed([233; 32]).unwrap();
    assert!(
        f.service
            .handle(
                &f.state,
                &other.public_key(),
                resolution(&enroll(&approval, 234))
            )
            .await
            .is_err()
    );
    assert_eq!(invite_state(&f, &approval).await, "issued");
    assert_eq!(counts(&f).await, (0, 0, 0));
}

#[tokio::test]
async fn mesh_device_resolution_spends_one_real_capability_and_bounds_negative_receipts() {
    let f = Fixture::new().await;
    let user = account(&f, "resolve_once").await;
    let device = DeviceIdentity::from_seed([235; 32]).unwrap();
    let invite = connect_device(&f, user).await;
    let original = enroll(&invite, 236);
    let negative = resolve(&f, &device, &original).await;
    assert!(rejected(&negative, &original, &device));
    assert_eq!(stored_enrollment(&f, &original).await, negative);
    assert_eq!(invite_state(&f, &invite).await, "revoked");
    assert_eq!(counts(&f).await, (0, 0, 1));
    assert_eq!(resolve(&f, &device, &original).await, negative);
    assert_eq!(
        f.service
            .handle(&f.state, &device.public_key(), original.clone())
            .await
            .unwrap(),
        negative
    );
    for id in 1..=16 {
        let later = enroll(&invite, id);
        assert!(rejected(
            &resolve(&f, &device, &later).await,
            &later,
            &device
        ));
        assert!(
            f.service
                .handle(&f.state, &device.public_key(), later)
                .await
                .is_err()
        );
    }
    assert_eq!(
        counts(&f).await,
        (0, 0, 1),
        "one capability cannot allocate a receipt for every new request ID"
    );
    assert!(
        sqlx::query("UPDATE BluefinMeshInvites SET State='issued' WHERE Id=?")
            .bind(invite.invitation_id.to_vec())
            .execute(f.db.writer())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn mesh_device_resolution_discards_untouched_expired_revoked_and_other_used_requests() {
    for condition in ["expired", "revoked", "used"] {
        let f = Fixture::new().await;
        let user = account(&f, "resolve_terminal").await;
        let device = DeviceIdentity::from_seed([237; 32]).unwrap();
        let invite = connect_device(&f, user).await;
        let expected = match condition {
            "expired" => {
                sqlx::query("UPDATE BluefinMeshInvites SET Expires=0 WHERE Id=?")
                    .bind(invite.invitation_id.to_vec())
                    .execute(f.db.writer())
                    .await
                    .unwrap();
                (0, 0, 1)
            }
            "revoked" => {
                sqlx::query("UPDATE BluefinMeshInvites SET State='revoked' WHERE Id=?")
                    .bind(invite.invitation_id.to_vec())
                    .execute(f.db.writer())
                    .await
                    .unwrap();
                (0, 0, 0)
            }
            _ => {
                let other = DeviceIdentity::from_seed([238; 32]).unwrap();
                f.service
                    .handle(&f.state, &other.public_key(), enroll(&invite, 239))
                    .await
                    .unwrap();
                (0, 1, 1)
            }
        };
        let untouched = enroll(&invite, 240);
        assert!(
            rejected(&resolve(&f, &device, &untouched).await, &untouched, &device),
            "{condition}"
        );
        assert_eq!(counts(&f).await, expected, "{condition}");
        let replay = f
            .service
            .handle(&f.state, &device.public_key(), untouched.clone())
            .await;
        if condition == "expired" {
            assert!(rejected(&replay.unwrap(), &untouched, &device));
        } else {
            assert!(replay.is_err(), "{condition}");
        }
    }
}

async fn restart_wire(wire: Wire, seed: u8) -> Wire {
    let Wire {
        mut f,
        address,
        stop,
        task,
    } = wire;
    stop.send(true).unwrap();
    task.await.unwrap();
    let endpoint = PqcEndpoint::server(
        &DeviceIdentity::from_seed([seed; 32]).unwrap(),
        address.direct_addresses[0],
        Vec::new(),
        SERVICE,
    )
    .await
    .unwrap();
    let address = endpoint.server_address().unwrap();
    f.service = Service::new(
        f.db.clone(),
        "https://unreachable-nas.example",
        address.clone(),
    )
    .await
    .unwrap();
    f.state = f.state.clone().with_mesh_accounts(f.service.clone());
    let (stop, stopping) = tokio::sync::watch::channel(false);
    let state = f.state.clone();
    let task = tokio::spawn(async move {
        let receipt = crate::mesh_transport::run(
            endpoint,
            state.clone(),
            crate::create_router(state),
            stopping,
        )
        .await
        .unwrap();
        assert!(receipt.endpoint_closed);
    });
    Wire {
        f,
        address,
        stop,
        task,
    }
}

#[tokio::test]
async fn mesh_device_resolution_recovers_a_lost_pq_grant_reply_after_issuer_restart() {
    let wire = Wire::with_native_profile(241, false).await;
    let user = account(&wire.f, "resolve_restart").await;
    let device = DeviceIdentity::from_seed([242; 32]).unwrap();
    let client = PqcEndpoint::client(&device).await.unwrap();
    let invite = connect_device(&wire.f, user).await;
    let request = enroll(&invite, 243);
    let mut lost = client.connect_server(&wire.address).await.unwrap();
    lost.send(&request).await.unwrap();
    wait_for_durable_finish_receipt(&wire, &[243; 32]).await;
    lost.abort();
    let issued = stored_enrollment(&wire.f, &request).await;
    let inactive = wire.f.service.clone();
    let wire = restart_wire(wire, 241).await;
    assert!(
        inactive
            .handle(&wire.f.state, &device.public_key(), resolution(&request))
            .await
            .is_err()
    );
    sqlx::query("UPDATE BluefinMeshInvites SET Expires=0")
        .execute(wire.f.db.writer())
        .await
        .unwrap();
    assert_eq!(wire.request(&client, &resolution(&request)).await, issued);
    assert_eq!(counts(&wire.f).await, (0, 1, 1));
    let session = issued["body"]["session"]["id"].as_str().unwrap();
    mesh_test_bearer(&wire.f, session).await;
    wire.f
        .service
        .authorization(&wire.f.state, &device.public_key(), session, "127.0.0.1")
        .await
        .unwrap();
    wire.f
        .service
        .revoke_session(&wire.f.state, &device.public_key(), session, [244; 32])
        .await
        .unwrap();
    let negative = wire.request(&client, &resolution(&request)).await;
    assert!(rejected(&negative, &request, &device));
    assert_eq!(
        stored_enrollment(&wire.f, &request).await,
        issued,
        "the original grant receipt is not relabeled"
    );
    client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_device_resolution_permanently_retires_expired_or_account_denied_grants() {
    for condition in ["expired", "remote_disabled", "account_disabled"] {
        let f = Fixture::new().await;
        let user = account(&f, "resolve_policy").await;
        let device = DeviceIdentity::from_seed([245; 32]).unwrap();
        let invite = connect_device(&f, user).await;
        let request = enroll(&invite, 246);
        let issued = f
            .service
            .handle(&f.state, &device.public_key(), request.clone())
            .await
            .unwrap();
        let id = issued["body"]["session"]["id"].as_str().unwrap();
        if condition == "expired" {
            sqlx::query("UPDATE BluefinMeshSessions SET Expires=0 WHERE Id=?")
                .bind(id)
                .execute(f.db.writer())
                .await
                .unwrap();
        } else {
            let (kind, value) = if condition == "remote_disabled" {
                (PermissionKind::EnableRemoteAccess, 0)
            } else {
                (PermissionKind::IsDisabled, 1)
            };
            assert_eq!(
                sqlx::query("UPDATE Permissions SET Value=? WHERE UserId=? AND Kind=?")
                    .bind(value)
                    .bind(guid_to_db(user))
                    .bind(i32::from(kind))
                    .execute(f.db.writer())
                    .await
                    .unwrap()
                    .rows_affected(),
                1
            );
        }
        assert!(
            rejected(&resolve(&f, &device, &request).await, &request, &device),
            "{condition}"
        );
        let revoked: i64 = sqlx::query_scalar("SELECT Revoked FROM BluefinMeshSessions WHERE Id=?")
            .bind(id)
            .fetch_one(f.db.pool())
            .await
            .unwrap();
        assert_eq!(revoked, 1, "{condition}");
        assert_eq!(stored_enrollment(&f, &request).await, issued, "{condition}");
        sqlx::query("UPDATE BluefinMeshSessions SET Expires=? WHERE Id=?")
            .bind(now() + SESSION_MS)
            .bind(id)
            .execute(f.db.writer())
            .await
            .unwrap();
        sqlx::query("UPDATE Permissions SET Value=0 WHERE UserId=? AND Kind=?")
            .bind(guid_to_db(user))
            .bind(i32::from(PermissionKind::IsDisabled))
            .execute(f.db.writer())
            .await
            .unwrap();
        sqlx::query("UPDATE Permissions SET Value=1 WHERE UserId=? AND Kind=?")
            .bind(guid_to_db(user))
            .bind(i32::from(PermissionKind::EnableRemoteAccess))
            .execute(f.db.writer())
            .await
            .unwrap();
        assert!(rejected(
            &resolve(&f, &device, &request).await,
            &request,
            &device
        ));
        assert!(
            f.service
                .handle(&f.state, &device.public_key(), request)
                .await
                .is_err()
        );
        assert_eq!(counts(&f).await, (0, 1, 1));
    }
}

#[tokio::test]
async fn mesh_device_resolution_cannot_rebind_a_saved_receipt_and_rolls_back_failed_cancellation() {
    let f = Fixture::new().await;
    let user = account(&f, "resolve_rollback").await;
    let device = DeviceIdentity::from_seed([247; 32]).unwrap();
    let invite = connect_device(&f, user).await;
    let request = enroll(&invite, 248);
    sqlx::query("CREATE TRIGGER FailResolve BEFORE INSERT ON BluefinMeshReceipts BEGIN SELECT RAISE(ABORT,'synthetic resolve failure'); END")
        .execute(f.db.writer()).await.unwrap();
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), resolution(&request))
            .await
            .is_err()
    );
    assert_eq!(counts(&f).await, (0, 0, 0));
    assert_eq!(invite_state(&f, &invite).await, "issued");
    sqlx::query("DROP TRIGGER FailResolve")
        .execute(f.db.writer())
        .await
        .unwrap();
    let negative = resolve(&f, &device, &request).await;
    assert!(rejected(&negative, &request, &device));
    let mut altered = request.clone();
    altered["body"]["device_label"] = json!("Different label");
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), resolution(&altered))
            .await
            .is_err()
    );
    let other = DeviceIdentity::from_seed([249; 32]).unwrap();
    assert!(
        f.service
            .handle(&f.state, &other.public_key(), resolution(&request))
            .await
            .is_err()
    );
    assert_eq!(stored_enrollment(&f, &request).await, negative);
    assert_eq!(counts(&f).await, (0, 0, 1));
}

async fn resolution_writer_race(cancel_first: bool) {
    use std::future::{Future, poll_fn};
    let f = Fixture::file_backed().await;
    let user = account(&f, "resolve_race").await;
    let device = DeviceIdentity::from_seed([250; 32]).unwrap();
    let peer = device.public_key();
    let invite = connect_device(&f, user).await;
    let request = enroll(&invite, 251);
    let tx = f.db.writer().begin_with("BEGIN IMMEDIATE").await.unwrap();
    let mut grant = Box::pin(f.service.handle(&f.state, &peer, request.clone()));
    let mut cancel = Box::pin(f.service.handle(&f.state, &peer, resolution(&request)));
    if cancel_first {
        poll_fn(|cx| {
            assert!(cancel.as_mut().poll(cx).is_pending());
            if f.state.account_gate.try_lock().is_err() {
                std::task::Poll::Ready(())
            } else {
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
        })
        .await;
        poll_fn(|cx| {
            assert!(grant.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
    } else {
        let (reached, observed) = tokio::sync::oneshot::channel();
        *f.service.finish_precheck.lock().unwrap() = Some(reached);
        let mut observed = Box::pin(observed);
        poll_fn(|cx| {
            assert!(grant.as_mut().poll(cx).is_pending());
            observed.as_mut().poll(cx)
        })
        .await
        .unwrap();
        poll_fn(|cx| {
            assert!(cancel.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
    }
    tx.commit().await.unwrap();
    let (grant, cancel) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(grant, cancel)
    })
    .await
    .unwrap();
    let grant = grant.unwrap();
    let cancel = cancel.unwrap();
    assert_eq!(grant, cancel);
    assert_eq!(rejected(&cancel, &request, &device), cancel_first);
    assert_eq!(
        counts(&f).await,
        if cancel_first { (0, 0, 1) } else { (0, 1, 1) }
    );
    assert_eq!(
        invite_state(&f, &invite).await,
        if cancel_first { "revoked" } else { "consumed" }
    );
    assert_eq!(stored_enrollment(&f, &request).await, cancel);
}

#[tokio::test]
async fn mesh_device_resolution_and_mint_serialize_at_the_writer_in_both_orders() {
    resolution_writer_race(true).await;
    resolution_writer_race(false).await;
}
