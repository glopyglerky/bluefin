//! Approved devices retain the same owner, atomic grant ledger and revocation path.
use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{Request as HttpRequest, StatusCode},
};
use bluefin_mesh_connect::DeviceApprovalRequest;
use ferrofin_traits::{
    net::{AuthService, RequestContext},
    options::AuthorizationInfo,
};
use tower::ServiceExt;

async fn approved(f: &Fixture, user: Uuid, device: &DeviceIdentity) -> ConnectInvite {
    let issued = f
        .service
        .issue_with_presentation(
            &f.state,
            InviteIntent::DeviceApproval,
            Some(user),
            300,
            InvitePresentation {
                include_images: false,
                device_fingerprint: Some(digest(&device.public_key())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(issued["intent"], "device_approval");
    ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap()
}
fn enroll(invitation: &ConnectInvite, id: u8) -> Value {
    envelope(Request::DeviceEnroll {
        request_id: [id; 32],
        invitation: invitation.clone(),
        device_label: "Fixture TV".into(),
    })
}
async fn invite_state(f: &Fixture, invitation: &ConnectInvite) -> String {
    sqlx::query_scalar("SELECT State FROM BluefinMeshInvites WHERE Id=?")
        .bind(invitation.invitation_id.to_vec())
        .fetch_one(f.db.pool())
        .await
        .unwrap()
}
async fn auth(f: &Fixture, user: Uuid, admin: bool) -> AuthorizationInfo {
    let user = f.state.users.get_user_by_id(user).await.unwrap().unwrap();
    let mut policy = f
        .state
        .users
        .get_user_dto(&user, None)
        .await
        .unwrap()
        .policy
        .unwrap();
    policy.is_administrator = admin;
    AuthorizationInfo {
        is_authenticated: true,
        user: Some(Arc::new(user)),
        user_policy: Some(Arc::new(policy)),
        ..Default::default()
    }
}
struct AccountAuth(AuthorizationInfo);
#[async_trait]
impl AuthService for AccountAuth {
    async fn authenticate(&self, _: &RequestContext) -> Result<AuthorizationInfo, ServiceError> {
        Ok(self.0.clone())
    }
}
fn router(f: &Fixture, authorization: Option<AuthorizationInfo>) -> axum::Router {
    let mut inner = (*f.state).clone();
    if let Some(authorization) = authorization {
        inner.auth_service = Arc::new(AccountAuth(authorization));
    }
    routes().with_state(AppState::from_inner(inner).with_mesh_accounts(f.service.clone()))
}
async fn post_json(router: axum::Router, route: &str, value: Value) -> (StatusCode, Value) {
    let response = router
        .oneshot(
            HttpRequest::builder()
                .method("POST")
                .uri(route)
                .header("content-type", "application/json")
                .body(Body::from(value.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1_048_576).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

#[tokio::test]
async fn mesh_device_approval_binds_one_key_over_pq_without_native_passkey_configuration() {
    let wire = Wire::with_native_profile(157, false).await;
    assert!(wire.f.service.native_passkeys.is_none());
    let user = account(&wire.f, "approved_device").await;
    let device = DeviceIdentity::from_seed([158; 32]).unwrap();
    let other = DeviceIdentity::from_seed([159; 32]).unwrap();
    let client = PqcEndpoint::client(&device).await.unwrap();
    let other_client = PqcEndpoint::client(&other).await.unwrap();
    let invitation = approved(&wire.f, user, &device).await;
    let request = enroll(&invitation, 160);
    assert_eq!(
        wire.request(&other_client, &request).await["body"]["code"],
        "used"
    );
    let first = wire.request(&client, &request).await;
    assert_eq!(first["body"]["type"], "finish_result");
    assert_eq!(
        first["body"]["session"]["userId"],
        user.simple().to_string()
    );
    let session = first["body"]["session"]["id"].as_str().unwrap();
    assert_eq!(wire.request(&client, &request).await, first);
    assert_eq!(
        wire.request(&client, &enroll(&invitation, 161)).await["body"]["code"],
        "used"
    );
    assert_eq!(
        wire.request(&other_client, &request).await["body"]["code"],
        "denied"
    );
    assert_eq!(
        counts(&wire.f).await,
        (0, 1, 1),
        "approval creates a device session, not a WebAuthn passkey"
    );
    assert!(
        wire.f
            .service
            .authorization(&wire.f.state, &other.public_key(), session, "127.0.0.1")
            .await
            .is_err()
    );
    wire.f
        .service
        .revoke_session(&wire.f.state, &device.public_key(), session, [162; 32])
        .await
        .unwrap();
    assert_eq!(
        wire.request(&client, &request).await["body"]["code"],
        "used"
    );
    client.close().await;
    other_client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_device_request_preview_never_grants_and_issue_is_bound_to_the_request_deadline() {
    let f = Fixture::new().await;
    let user = account(&f, "preview_owner").await;
    let device = DeviceIdentity::from_seed([163; 32]).unwrap();
    let request = DeviceApprovalRequest::new(
        digest(&device.public_key()),
        "Living Room TV".into(),
        u64::try_from(now()).unwrap(),
    )
    .unwrap();
    let code = request.to_code().unwrap();
    let router = router(&f, Some(auth(&f, user, false).await));
    let (status, preview) = post_json(
        router.clone(),
        "/Bluefin/Accounts/Mesh/DeviceRequest/Preview",
        json!({"code":code}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["deviceLabel"], "Living Room TV");
    assert_eq!(preview["intent"], "device_request");
    assert_eq!(counts(&f).await, (0, 0, 0));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM BluefinMeshInvites")
            .fetch_one(f.db.pool())
            .await
            .unwrap(),
        0
    );
    let (status, issued) = post_json(router, "/Bluefin/Accounts/Mesh/Invite", json!({
        "intent":"device_approval", "deviceRequest":code, "lifetimeSeconds":300, "includeImages":false
    })).await;
    assert_eq!(status, StatusCode::OK, "{issued}");
    let invitation = ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap();
    assert_eq!(invitation.intent, InviteIntent::DeviceApproval);
    assert!(invitation.expires_at_unix_ms <= request.expires_at_unix_ms);
    let fingerprint: Vec<u8> =
        sqlx::query_scalar("SELECT DeviceApprovalFingerprint FROM BluefinMeshInvites")
            .fetch_one(f.db.pool())
            .await
            .unwrap();
    assert_eq!(fingerprint, digest(&device.public_key()));
    assert_eq!(
        counts(&f).await,
        (0, 0, 0),
        "issuing still waits for possession of the bound PQ key"
    );
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), enroll(&invitation, 164))
            .await
            .is_ok()
    );
    assert_eq!(counts(&f).await, (0, 1, 1));
}

#[tokio::test]
async fn mesh_device_request_clock_skew_never_extends_the_server_timed_grant() {
    let f = Fixture::new().await;
    let user = account(&f, "skewed_request").await;
    let request = DeviceApprovalRequest::new(
        [31; 32],
        "Phone".into(),
        u64::try_from(now()).unwrap() + 30_000,
    )
    .unwrap();
    let (status, issued) = post_json(router(&f, Some(auth(&f, user, false).await)),
        "/Bluefin/Accounts/Mesh/Invite", json!({"intent":"device_approval",
            "deviceRequest":request.to_code().unwrap(),"lifetimeSeconds":300,"includeImages":false})).await;
    assert_eq!(status, StatusCode::OK, "{issued}");
    let invitation = ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap();
    assert!(invitation.expires_at_unix_ms <= u64::try_from(now()).unwrap() + 300_000);
    assert!(invitation.expires_at_unix_ms <= request.expires_at_unix_ms);
    assert_eq!(counts(&f).await, (0, 0, 0));
}

#[tokio::test]
async fn mesh_device_approval_requires_an_authenticated_own_account_even_for_admin_or_api_keys() {
    let f = Fixture::new().await;
    let user = account(&f, "approval_owner").await;
    let other = account(&f, "another_owner").await;
    let body = json!({"intent":"device_approval","deviceFingerprint":"01".repeat(32),"lifetimeSeconds":300,"includeImages":false});
    for route in [
        "/Bluefin/Accounts/Mesh/Invite",
        "/Bluefin/Accounts/Mesh/DeviceRequest/Preview",
        "/Bluefin/Accounts/Mesh/DeviceRequest/Image",
    ] {
        assert_eq!(
            post_json(router(&f, None), route, body.clone()).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    for admin in [false, true] {
        let mut cross = body.clone();
        cross["accountId"] = json!(other);
        assert_eq!(
            post_json(
                router(&f, Some(auth(&f, user, admin).await)),
                "/Bluefin/Accounts/Mesh/Invite",
                cross
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
    }
    for with_user in [false, true] {
        let mut key = if with_user {
            auth(&f, user, true).await
        } else {
            AuthorizationInfo {
                is_authenticated: true,
                ..Default::default()
            }
        };
        key.is_api_key = true;
        assert_eq!(
            post_json(
                router(&f, Some(key)),
                "/Bluefin/Accounts/Mesh/Invite",
                body.clone()
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(counts(&f).await, (0, 0, 0));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM BluefinMeshInvites")
            .fetch_one(f.db.pool())
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        post_json(
            router(&f, Some(auth(&f, user, false).await)),
            "/Bluefin/Accounts/Mesh/Invite",
            body
        )
        .await
        .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn mesh_device_approval_rejects_malformed_ambiguous_and_expired_issuance_inputs() {
    let f = Fixture::new().await;
    let user = account(&f, "bad_approval").await;
    let request =
        DeviceApprovalRequest::new([1; 32], "Phone".into(), u64::try_from(now()).unwrap()).unwrap();
    let code = request.to_code().unwrap();
    let mut expired = request.clone();
    let lifetime_ms = request.expires_at_unix_ms - request.issued_at_unix_ms;
    expired.issued_at_unix_ms -= lifetime_ms + 1;
    expired.expires_at_unix_ms -= lifetime_ms + 1;
    let values = [
        json!({"intent":"device_approval","lifetimeSeconds":300}),
        json!({"intent":"device_approval","deviceFingerprint":"ab","lifetimeSeconds":300}),
        json!({"intent":"device_approval","deviceFingerprint":"AA".repeat(32),"lifetimeSeconds":300}),
        json!({"intent":"device_approval","deviceRequest":code,"deviceFingerprint":"01".repeat(32),"lifetimeSeconds":300}),
        json!({"intent":"device_approval","deviceRequest":expired.to_code().unwrap(),"lifetimeSeconds":300}),
        json!({"intent":"device_approval","deviceRequest":code,"lifetimeSeconds":bluefin_mesh_connect::MAX_CONNECT_WINDOW_SECONDS + 1}),
        json!({"intent":"device_approval","deviceRequest":code,"lifetimeSeconds":29}),
        json!({"intent":"login","deviceRequest":code,"lifetimeSeconds":300}),
        json!({"intent":"login","deviceFingerprint":"01".repeat(32),"lifetimeSeconds":300}),
    ];
    for (index, value) in values.into_iter().enumerate() {
        let result = post_json(
            router(&f, Some(auth(&f, user, false).await)),
            "/Bluefin/Accounts/Mesh/Invite",
            value,
        )
        .await;
        assert!(
            result.0.is_client_error(),
            "invalid approval case {index}: {}",
            result.0
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM BluefinMeshInvites")
            .fetch_one(f.db.pool())
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn mesh_device_approval_rolls_back_consumption_when_session_or_receipt_insert_fails() {
    for statement in [
        "CREATE TRIGGER RefuseApproval BEFORE INSERT ON BluefinMeshSessions BEGIN SELECT RAISE(ABORT,'synthetic approval commit failure'); END",
        "CREATE TRIGGER RefuseApproval BEFORE INSERT ON BluefinMeshReceipts BEGIN SELECT RAISE(ABORT,'synthetic approval commit failure'); END",
    ] {
        let f = Fixture::new().await;
        let user = account(&f, "atomic_approval").await;
        let device = DeviceIdentity::from_seed([165; 32]).unwrap();
        let invitation = approved(&f, user, &device).await;
        let request = enroll(&invitation, 166);
        sqlx::query(statement).execute(f.db.writer()).await.unwrap();
        assert!(
            f.service
                .handle(&f.state, &device.public_key(), request.clone())
                .await
                .is_err()
        );
        assert_eq!(counts(&f).await, (0, 0, 0));
        assert_eq!(invite_state(&f, &invitation).await, "issued");
        sqlx::query("DROP TRIGGER RefuseApproval")
            .execute(f.db.writer())
            .await
            .unwrap();
        let result = f
            .service
            .handle(&f.state, &device.public_key(), request.clone())
            .await
            .unwrap();
        assert_eq!(
            f.service
                .handle(&f.state, &device.public_key(), request)
                .await
                .unwrap(),
            result
        );
        assert_eq!(counts(&f).await, (0, 1, 1));
    }
}

#[tokio::test]
async fn mesh_device_approval_rechecks_expiry_identity_epoch_and_policy_after_writer_wait() {
    writer_wait_device_enrollment(InviteIntent::DeviceApproval).await;
}
#[tokio::test]
async fn mesh_device_connect_rechecks_expiry_fingerprint_epoch_and_policy_after_writer_wait() {
    writer_wait_device_enrollment(InviteIntent::DeviceConnect).await;
}
async fn writer_wait_device_enrollment(intent: InviteIntent) {
    use ferrofin_db::enums::PermissionKind;
    for condition in [
        "expired",
        "remote_disabled",
        "account_disabled",
        "different_key",
        "old_epoch",
        "revoked",
    ] {
        let f = Fixture::file_backed().await;
        let user = account(&f, "approval_writer").await;
        let device = DeviceIdentity::from_seed([167; 32]).unwrap();
        let invitation = if intent == InviteIntent::DeviceApproval {
            approved(&f, user, &device).await
        } else {
            connect_device(&f, user).await
        };
        let mut tx = f.db.writer().begin_with("BEGIN IMMEDIATE").await.unwrap();
        let (reached, waiting) = tokio::sync::oneshot::channel();
        *f.service.finish_precheck.lock().unwrap() = Some(reached);
        let service = f.service.clone();
        let state = f.state.clone();
        let peer = device.public_key();
        let request = enroll(&invitation, 168);
        let finish = tokio::spawn(async move { service.handle(&state, &peer, request).await });
        tokio::time::timeout(std::time::Duration::from_secs(5), waiting)
            .await
            .unwrap()
            .unwrap();
        assert!(
            !finish.is_finished(),
            "the grant must be waiting at the held writer"
        );
        match condition {
            "expired" => {
                sqlx::query("UPDATE BluefinMeshInvites SET Expires=0")
                    .execute(&mut *tx)
                    .await
                    .unwrap();
            }
            "remote_disabled" | "account_disabled" => {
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
                        .execute(&mut *tx)
                        .await
                        .unwrap()
                        .rows_affected(),
                    1
                );
            }
            "different_key" => {
                sqlx::query("UPDATE BluefinMeshInvites SET DeviceApprovalFingerprint=zeroblob(32)")
                    .execute(&mut *tx)
                    .await
                    .unwrap();
            }
            "old_epoch" => {
                sqlx::query("UPDATE BluefinMeshAuthority SET LiveEpoch=zeroblob(32)")
                    .execute(&mut *tx)
                    .await
                    .unwrap();
            }
            _ => {
                sqlx::query("UPDATE BluefinMeshInvites SET State='revoked'")
                    .execute(&mut *tx)
                    .await
                    .unwrap();
            }
        }
        tx.commit().await.unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(5), finish)
                .await
                .unwrap()
                .unwrap()
                .is_err(),
            "{condition}"
        );
        assert_eq!(counts(&f).await, (0, 0, 0), "{condition}");
    }
}

#[tokio::test]
async fn mesh_device_approval_concurrent_attempts_issue_exactly_one_session() {
    let f = Fixture::new().await;
    let user = account(&f, "concurrent_approval").await;
    let device = DeviceIdentity::from_seed([169; 32]).unwrap();
    let invitation = approved(&f, user, &device).await;
    let peer = device.public_key();
    let (first, second) = tokio::join!(
        f.service.handle(&f.state, &peer, enroll(&invitation, 170)),
        f.service.handle(&f.state, &peer, enroll(&invitation, 171))
    );
    assert_ne!(first.is_ok(), second.is_ok());
    assert_eq!(counts(&f).await, (0, 1, 1));
    assert_eq!(invite_state(&f, &invitation).await, "consumed");
}

#[tokio::test]
async fn mesh_device_approval_receipt_replay_requires_the_exact_request_and_current_account() {
    let f = Fixture::new().await;
    let user = account(&f, "approval_replay").await;
    let device = DeviceIdentity::from_seed([172; 32]).unwrap();
    let invitation = approved(&f, user, &device).await;
    let request = enroll(&invitation, 173);
    let first = f
        .service
        .handle(&f.state, &device.public_key(), request.clone())
        .await
        .unwrap();
    sqlx::query("UPDATE BluefinMeshInvites SET Expires=0")
        .execute(f.db.writer())
        .await
        .unwrap();
    assert_eq!(
        f.service
            .handle(&f.state, &device.public_key(), request.clone())
            .await
            .unwrap(),
        first
    );
    let mut changed = request.clone();
    changed["body"]["device_label"] = json!("Different device name");
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), changed)
            .await
            .is_err()
    );
    remote_access(&f, user, false).await;
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), request)
            .await
            .is_err()
    );
    assert_eq!(counts(&f).await, (0, 1, 1));
}

async fn connect_device(f: &Fixture, user: Uuid) -> ConnectInvite {
    let issued = f
        .service
        .issue_with_presentation(
            &f.state,
            InviteIntent::DeviceConnect,
            Some(user),
            300,
            InvitePresentation {
                include_images: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(issued["intent"], "device_connect");
    ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn mesh_device_connect_enrolls_a_builtin_key_and_replays_only_that_key_over_pq() {
    let wire = Wire::with_native_profile(181, false).await;
    assert!(wire.f.service.native_passkeys.is_none());
    let user = account(&wire.f, "device_connect_owner").await;
    let device = DeviceIdentity::from_seed([182; 32]).unwrap();
    let other = DeviceIdentity::from_seed([183; 32]).unwrap();
    let client = PqcEndpoint::client(&device).await.unwrap();
    let other_client = PqcEndpoint::client(&other).await.unwrap();
    let invitation = connect_device(&wire.f, user).await;
    let request = enroll(&invitation, 184);
    let first = wire.request(&client, &request).await;
    assert_eq!(first["body"]["type"], "finish_result");
    assert_eq!(
        first["body"]["session"]["userId"],
        user.simple().to_string()
    );
    assert_eq!(wire.request(&client, &request).await, first);
    assert_eq!(
        wire.request(&other_client, &request).await["body"]["code"],
        "denied"
    );
    assert_eq!(
        wire.request(&other_client, &enroll(&invitation, 185)).await["body"]["code"],
        "used"
    );
    assert_eq!(counts(&wire.f).await, (0, 1, 1));
    assert_eq!(invite_state(&wire.f, &invitation).await, "consumed");
    let session = first["body"]["session"]["id"].as_str().unwrap();
    assert!(
        wire.f
            .service
            .authorization(&wire.f.state, &other.public_key(), session, "127.0.0.1")
            .await
            .is_err()
    );
    wire.f
        .service
        .revoke_session(&wire.f.state, &device.public_key(), session, [186; 32])
        .await
        .unwrap();
    assert_eq!(
        wire.request(&client, &request).await["body"]["code"],
        "used"
    );
    client.close().await;
    other_client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_device_connect_is_explicit_own_account_authority_with_a_five_minute_limit() {
    let f = Fixture::new().await;
    let user = account(&f, "connect_issuer").await;
    let other = account(&f, "connect_other").await;
    let base = json!({"intent":"device_connect","lifetimeSeconds":7200,"includeImages":false});
    assert_eq!(
        post_json(
            router(&f, None),
            "/Bluefin/Accounts/Mesh/Invite",
            base.clone()
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    for admin in [false, true] {
        let mut cross = base.clone();
        cross["accountId"] = json!(other);
        assert_eq!(
            post_json(
                router(&f, Some(auth(&f, user, admin).await)),
                "/Bluefin/Accounts/Mesh/Invite",
                cross
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
    }
    let mut key = auth(&f, user, true).await;
    key.is_api_key = true;
    assert_eq!(
        post_json(
            router(&f, Some(key)),
            "/Bluefin/Accounts/Mesh/Invite",
            base.clone()
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    for field in [
        json!({"lifetimeSeconds":7201}),
        json!({"lifetimeSeconds":29}),
        json!({"deviceFingerprint":"01".repeat(32)}),
        json!({"deviceRequest":DeviceApprovalRequest::new([1;32],"TV".into(),u64::try_from(now()).unwrap()).unwrap().to_code().unwrap()}),
    ] {
        let mut invalid = base.clone();
        for (key, value) in field.as_object().unwrap() {
            invalid[key] = value.clone();
        }
        assert!(
            post_json(
                router(&f, Some(auth(&f, user, false).await)),
                "/Bluefin/Accounts/Mesh/Invite",
                invalid
            )
            .await
            .0
            .is_client_error()
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM BluefinMeshInvites")
            .fetch_one(f.db.pool())
            .await
            .unwrap(),
        0
    );
    let (status, issued) = post_json(
        router(&f, Some(auth(&f, user, false).await)),
        "/Bluefin/Accounts/Mesh/Invite",
        base,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{issued}");
    let invite = ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap();
    assert_eq!(invite.intent, InviteIntent::DeviceConnect);
    let remaining = invite.expires_at_unix_ms - u64::try_from(now()).unwrap();
    assert!((7_190_000..=7_200_000).contains(&remaining));
    assert_eq!(counts(&f).await, (0, 0, 0));
}

#[tokio::test]
async fn mesh_device_connect_never_reinterprets_a_legacy_login_or_approval_capsule() {
    let f = Fixture::new().await;
    let user = account(&f, "connect_type_fence").await;
    let device = DeviceIdentity::from_seed([187; 32]).unwrap();
    let legacy = f
        .service
        .issue(&f.state, InviteIntent::Login, Some(user), 300)
        .await
        .unwrap();
    let legacy = ConnectInvite::parse(legacy["code"].as_str().unwrap()).unwrap();
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), enroll(&legacy, 188))
            .await
            .is_err()
    );
    let mut rewritten = legacy.clone();
    rewritten.intent = InviteIntent::DeviceConnect;
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), enroll(&rewritten, 189))
            .await
            .is_err()
    );
    assert_eq!(invite_state(&f, &legacy).await, "issued");
    let mut approval = approved(&f, user, &device).await;
    approval.intent = InviteIntent::DeviceConnect;
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), enroll(&approval, 190))
            .await
            .is_err()
    );
    assert_eq!(counts(&f).await, (0, 0, 0));
}

#[tokio::test]
async fn mesh_device_connect_rolls_back_the_grant_if_either_durable_insert_fails() {
    for statement in [
        "CREATE TRIGGER RefuseConnect BEFORE INSERT ON BluefinMeshSessions BEGIN SELECT RAISE(ABORT,'synthetic connect failure'); END",
        "CREATE TRIGGER RefuseConnect BEFORE INSERT ON BluefinMeshReceipts BEGIN SELECT RAISE(ABORT,'synthetic connect failure'); END",
    ] {
        let f = Fixture::new().await;
        let user = account(&f, "connect_atomic").await;
        let device = DeviceIdentity::from_seed([191; 32]).unwrap();
        let invite = connect_device(&f, user).await;
        let request = enroll(&invite, 192);
        sqlx::query(statement).execute(f.db.writer()).await.unwrap();
        assert!(
            f.service
                .handle(&f.state, &device.public_key(), request.clone())
                .await
                .is_err()
        );
        assert_eq!(counts(&f).await, (0, 0, 0));
        assert_eq!(invite_state(&f, &invite).await, "issued");
        sqlx::query("DROP TRIGGER RefuseConnect")
            .execute(f.db.writer())
            .await
            .unwrap();
        let first = f
            .service
            .handle(&f.state, &device.public_key(), request.clone())
            .await
            .unwrap();
        assert_eq!(
            f.service
                .handle(&f.state, &device.public_key(), request)
                .await
                .unwrap(),
            first
        );
        assert_eq!(counts(&f).await, (0, 1, 1));
    }
}

#[tokio::test]
async fn mesh_device_connect_concurrent_keys_cannot_share_one_owner_capability() {
    let f = Fixture::new().await;
    let user = account(&f, "connect_competing").await;
    let first = DeviceIdentity::from_seed([193; 32]).unwrap().public_key();
    let second = DeviceIdentity::from_seed([194; 32]).unwrap().public_key();
    let invitation = connect_device(&f, user).await;
    let (one, two) = tokio::join!(
        f.service.handle(&f.state, &first, enroll(&invitation, 195)),
        f.service
            .handle(&f.state, &second, enroll(&invitation, 196)),
    );
    assert_ne!(one.is_ok(), two.is_ok());
    assert_eq!(counts(&f).await, (0, 1, 1));
}

#[tokio::test]
async fn mesh_automatic_approval_return_saves_then_enrolls_the_same_key_over_real_pq() {
    use bluefin_mesh_connect::native::approval_return::{ApprovalReturnHost, ReceiveState};
    let wire = Wire::with_native_profile(221, false).await;
    let user = account(&wire.f, "automatic_return_owner").await;
    let receiver = DeviceIdentity::from_seed([222; 32]).unwrap();
    let host = ApprovalReturnHost::prepare(
        &receiver,
        "Living Room TV".into(),
        [223; 32],
        ([127, 0, 0, 1], 0).into(),
        Vec::new(),
    )
    .await
    .unwrap();
    let request = host.request().to_code().unwrap();
    let app = router(&wire.f, Some(auth(&wire.f, user, false).await));
    let (status, preview) = post_json(
        app.clone(),
        "/Bluefin/Accounts/Mesh/DeviceRequest/Preview",
        json!({"code":request}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["automaticReturn"], true);
    assert_eq!(preview["service"], "bluefin/device-approval-request/2");
    let (status, issued) = post_json(app.clone(),"/Bluefin/Accounts/Mesh/Invite",
        json!({"intent":"device_approval","deviceRequest":request,"lifetimeSeconds":300,"includeImages":false})).await;
    assert_eq!(status, StatusCode::OK, "{issued}");
    let approval = ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap();
    let payload =
        json!({"deviceRequest":request,"code":issued["code"],"deliveryId":"e0".repeat(32)});
    let (status, pending) = post_json(
        app.clone(),
        "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver",
        payload.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pending}");
    assert_eq!(pending["state"], "pending");
    assert_eq!(pending["requestHash"], preview["requestHash"]);
    assert_eq!(pending["approvalHash"], issued["approvalHash"]);
    assert_eq!(pending["deliveryId"], payload["deliveryId"]);
    assert_eq!(counts(&wire.f).await, (0, 0, 0));
    let saved = host.status().unwrap().delivery.unwrap();
    assert_eq!(saved.code, issued["code"].as_str().unwrap());
    // This is the receiver's durable-journal boundary, never a render acknowledgement.
    host.mark_persisted(&saved).unwrap();
    let (status, confirmed) = post_json(
        app.clone(),
        "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver",
        payload.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{confirmed}");
    assert_eq!(confirmed["state"], "acknowledged");
    assert_eq!(host.status().unwrap().state, ReceiveState::Acknowledged);
    let client = PqcEndpoint::client(&receiver).await.unwrap();
    let enrolled = wire.request(&client, &enroll(&approval, 224)).await;
    assert_eq!(enrolled["body"]["type"], "finish_result");
    assert_eq!(counts(&wire.f).await, (0, 1, 1));
    assert_eq!(
        post_json(
            app.clone(),
            "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver",
            payload.clone()
        )
        .await
        .1["state"],
        "acknowledged"
    );
    wire.f
        .service
        .revoke_session(
            &wire.f.state,
            &receiver.public_key(),
            enrolled["body"]["session"]["id"].as_str().unwrap(),
            [225; 32],
        )
        .await
        .unwrap();
    assert_eq!(
        post_json(app, "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver", payload)
            .await
            .0,
        StatusCode::GONE
    );
    client.close().await;
    host.retire().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_automatic_return_rejects_unrelated_account_request_intent_and_api_keys() {
    use bluefin_mesh_connect::native::approval_return::{ApprovalReturnHost, ReceiveState};
    let f = Fixture::new().await;
    let user = account(&f, "return_owner").await;
    let other = account(&f, "return_other").await;
    let receiver = DeviceIdentity::from_seed([226; 32]).unwrap();
    let host = ApprovalReturnHost::prepare(
        &receiver,
        "TV".into(),
        [227; 32],
        ([127, 0, 0, 1], 0).into(),
        Vec::new(),
    )
    .await
    .unwrap();
    let request = host.request().to_code().unwrap();
    let approval = approved(&f, user, &receiver).await;
    let payload = json!({"deviceRequest":request,"code":approval.to_code().unwrap(),"deliveryId":"e4".repeat(32)});
    assert_eq!(
        post_json(
            router(&f, None),
            "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver",
            payload.clone()
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let mut key = auth(&f, user, true).await;
    key.is_api_key = true;
    assert_eq!(
        post_json(
            router(&f, Some(key)),
            "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver",
            payload.clone()
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        post_json(
            router(&f, Some(auth(&f, other, true).await)),
            "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver",
            payload.clone()
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let app = router(&f, Some(auth(&f, user, false).await));
    let mut wrong_request = host.request().clone();
    wrong_request.recipient_fingerprint = [228; 32];
    for bad in [
        json!({"deviceRequest":wrong_request.to_code().unwrap()}),
        json!({"code":connect_device(&f,user).await.to_code().unwrap()}),
        json!({"deliveryId":"00".repeat(32)}),
    ] {
        let mut changed = payload.clone();
        for (key, value) in bad.as_object().unwrap() {
            changed[key] = value.clone();
        }
        assert_eq!(
            post_json(
                app.clone(),
                "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver",
                changed
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(host.status().unwrap().state, ReceiveState::Waiting);
    assert_eq!(counts(&f).await, (0, 0, 0));
    host.retire().await;
}

#[tokio::test]
async fn mesh_automatic_approval_grants_the_key_and_may_return_through_its_second_live_request() {
    use bluefin_mesh_connect::native::approval_return::{ApprovalReturnHost, ReceiveState};
    let f = Fixture::new().await;
    let user = account(&f, "second_request_owner").await;
    let receiver = DeviceIdentity::from_seed([229; 32]).unwrap();
    let first = ApprovalReturnHost::prepare(
        &receiver,
        "TV".into(),
        [1; 32],
        ([127, 0, 0, 1], 0).into(),
        Vec::new(),
    )
    .await
    .unwrap();
    let second = ApprovalReturnHost::prepare(
        &receiver,
        "TV restored request".into(),
        [2; 32],
        ([127, 0, 0, 1], 0).into(),
        Vec::new(),
    )
    .await
    .unwrap();
    assert_ne!(
        first.request().request_hash().unwrap(),
        second.request().request_hash().unwrap()
    );
    let app = router(&f, Some(auth(&f, user, false).await));
    let (status, issued) = post_json(
        app.clone(),
        "/Bluefin/Accounts/Mesh/Invite",
        json!({"intent":"device_approval","deviceRequest":first.request().to_code().unwrap(),
            "lifetimeSeconds":300,"includeImages":false}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{issued}");
    // The stored grant is scoped to this key and owner account. The original
    // request hash is a delivery binding, not an extra grant restriction.
    let payload = json!({"deviceRequest":second.request().to_code().unwrap(),
        "code":issued["code"],"deliveryId":"e6".repeat(32)});
    let (status, receipt) = post_json(
        app.clone(),
        "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver",
        payload.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    assert_eq!(receipt["state"], "pending");
    assert_eq!(first.status().unwrap().state, ReceiveState::Waiting);
    assert_eq!(second.status().unwrap().state, ReceiveState::Received);
    second
        .mark_persisted(&second.status().unwrap().delivery.unwrap())
        .unwrap();
    let (status, acknowledged) =
        post_json(app, "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver", payload).await;
    assert_eq!(status, StatusCode::OK, "{acknowledged}");
    assert_eq!(acknowledged["state"], "acknowledged");
    let invite = ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap();
    f.service
        .handle(&f.state, &receiver.public_key(), enroll(&invite, 230))
        .await
        .unwrap();
    assert_eq!(counts(&f).await, (0, 1, 1));
    first.retire().await;
    second.retire().await;
}

#[path = "bluefin_mesh_device_resolution_tests.rs"]
mod device_resolution_tests;

#[path = "bluefin_mesh_startup_tests.rs"]
mod startup_tests;
