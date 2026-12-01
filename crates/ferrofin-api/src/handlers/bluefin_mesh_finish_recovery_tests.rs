//! Exact negative receipts use the same production PQ router and account owner.
use super::*;
use bluefin_mesh_connect::protocol::FinishRejectionReason;

struct Wire {
    f: Fixture,
    address: ServerAddress,
    stop: tokio::sync::watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}
impl Wire {
    async fn new(seed: u8) -> Self {
        Self::with_native_profile(seed, true).await
    }
    async fn with_native_profile(seed: u8, native: bool) -> Self {
        let mut f = fixture().await;
        let server = PqcEndpoint::server(
            &DeviceIdentity::from_seed([seed; 32]).unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            SERVICE,
        )
        .await
        .unwrap();
        let address = server.server_address().unwrap();
        let native_profile = profile();
        f.service = Service::new_with_native_passkeys(
            f.db.clone(),
            "https://unreachable-nas.example",
            address.clone(),
            None,
            native.then_some(&native_profile),
        )
        .await
        .unwrap();
        f.state = f.state.clone().with_mesh_accounts(f.service.clone());
        let (stop, stopping) = tokio::sync::watch::channel(false);
        let state = f.state.clone();
        let task = tokio::spawn(async move {
            let receipt = crate::mesh_transport::run(
                server,
                state.clone(),
                crate::create_router(state),
                stopping,
            )
            .await
            .unwrap();
            assert!(receipt.endpoint_closed);
        });
        Self {
            f,
            address,
            stop,
            task,
        }
    }
    async fn request(&self, client: &PqcEndpoint, request: &Value) -> Value {
        let mut connection = client.connect_server(&self.address).await.unwrap();
        connection.send(request).await.unwrap();
        let response = connection.receive::<Value>().await.unwrap();
        connection.close().await;
        response
    }
    async fn begin(
        &self,
        client: &PqcEndpoint,
        device: &DeviceIdentity,
        user: Uuid,
        id: u8,
    ) -> Value {
        let invitation = self.f.invite(InviteIntent::Login, Some(user)).await;
        self.request(
            client,
            &envelope(Request::Begin {
                request_id: [id; 32],
                invitation,
                device_public_key: device.public_key(),
                device_label: "Native rejection recovery".into(),
                account_name: None,
            }),
        )
        .await
    }
    async fn options(
        &self,
        client: &PqcEndpoint,
        start: &Value,
        id: u8,
        password: Option<&str>,
    ) -> Value {
        let response = self
            .request(client, &options_request(start, id, password))
            .await;
        assert_eq!(response["body"]["type"], "passkey_options_result");
        response["body"]["passkey_options"].clone()
    }
    async fn stored(&self, request: &Value) -> Value {
        let request: Envelope<Request> = serde_json::from_value(request.clone()).unwrap();
        let response: String =
            sqlx::query_scalar("SELECT Response FROM BluefinMeshReceipts WHERE RequestId=?")
                .bind(request.body.request_id().to_vec())
                .fetch_one(self.f.db.pool())
                .await
                .unwrap();
        serde_json::from_str(&response).unwrap()
    }
    async fn stop(self) {
        self.stop.send(true).unwrap();
        self.task.await.unwrap();
    }
}
fn verified(response: &Value, request: &Value) -> Option<FinishRejectionReason> {
    let response: Envelope<Response> = serde_json::from_value(response.clone()).unwrap();
    response.require_version().unwrap();
    let request: Envelope<Request> = serde_json::from_value(request.clone()).unwrap();
    response
        .body
        .verified_finish_rejection(&request.body)
        .unwrap()
}
async fn remote_access(f: &Fixture, user: Uuid, allowed: bool) {
    let account = f.state.users.get_user_by_id(user).await.unwrap().unwrap();
    let mut policy = f
        .state
        .users
        .get_user_dto(&account, None)
        .await
        .unwrap()
        .policy
        .unwrap();
    policy.enable_remote_access = allowed;
    f.state.users.update_policy(user, &policy).await.unwrap();
}

async fn simulate_committed_attempt_before_memory_reset(
    wire: &Wire,
    start: &Value,
    finish: &Value,
) {
    let request: Envelope<Request> = serde_json::from_value(finish.clone()).unwrap();
    {
        // Model cancellation after COMMIT, before the in-memory attempt reset.
        let mut pending = wire.f.service.pending.lock().await;
        pending
            .get_mut(start["body"]["challenge_id"].as_str().unwrap())
            .unwrap()
            .finish_attempt = Some((
            request.body.request_id(),
            request.body.fingerprint().unwrap(),
        ));
    }
}

#[tokio::test]
async fn mesh_native_rejected_finish_survives_lost_pq_reply_and_restarts_password_verification() {
    const CHANGED: &str = "Changed native account password for recovery";
    let wire = Wire::new(130).await;
    let user = account(&wire.f, "changed_native").await;
    let device = DeviceIdentity::from_seed([131; 32]).unwrap();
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
    wire.f
        .state
        .users
        .change_password(user, CHANGED)
        .await
        .unwrap();
    let mut lost = client.connect_server(&wire.address).await.unwrap();
    lost.send(&finish).await.unwrap();
    let id: Vec<u8> = vec![3; 32];
    wait_for_durable_finish_receipt(&wire, &id).await;
    // The app never reads this reply even though the owner has committed it.
    lost.abort();
    let stored = wire.stored(&finish).await;
    assert_eq!(
        verified(&stored, &finish),
        Some(FinishRejectionReason::AccountChanged)
    );
    assert_eq!(counts(&wire.f).await, (0, 0, 1));
    simulate_committed_attempt_before_memory_reset(&wire, &start, &finish).await;
    assert_eq!(wire.request(&client, &finish).await, stored);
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
    assert_rejected_finish_cannot_change_owner_or_request(&wire, &client, &finish).await;
    let prompt = wire.options(&client, &start, 4, None).await;
    assert_eq!(prompt["kind"], "account_verification");
    assert_eq!(
        wire.request(&client, &options_request(&start, 5, Some(PASSWORD)))
            .await["body"]["type"],
        "error"
    );
    let fresh = wire.options(&client, &start, 6, Some(CHANGED)).await;
    assert_eq!(fresh["kind"], "registration");
    assert_ne!(
        fresh["publicKey"]["challenge"],
        registration["publicKey"]["challenge"]
    );
    let retry = finish_request(
        &start,
        &device,
        7,
        credential(&mut authenticator, &fresh, &wire.address),
    );
    sqlx::query("CREATE TRIGGER FailNewNativeGrant BEFORE INSERT ON BluefinMeshReceipts BEGIN SELECT RAISE(ABORT,'fixture new grant failure'); END")
        .execute(wire.f.db.writer()).await.unwrap();
    assert_eq!(wire.request(&client, &retry).await["body"]["type"], "error");
    let newer: Envelope<Request> = serde_json::from_value(retry.clone()).unwrap();
    assert_eq!(wire.request(&client, &finish).await, stored);
    assert_eq!(
        wire.f
            .service
            .pending
            .lock()
            .await
            .get(start["body"]["challenge_id"].as_str().unwrap())
            .unwrap()
            .finish_attempt,
        Some((newer.body.request_id(), newer.body.fingerprint().unwrap())),
        "an old negative receipt cannot reset a newer uncertain Finish"
    );
    sqlx::query("DROP TRIGGER FailNewNativeGrant")
        .execute(wire.f.db.writer())
        .await
        .unwrap();
    assert_eq!(
        wire.request(&client, &retry).await["body"]["session"]["kind"],
        "session"
    );
    assert_eq!(
        wire.request(&client, &finish).await,
        stored,
        "an old negative outcome never becomes a grant or resets the completed attempt"
    );
    assert_eq!(counts(&wire.f).await, (1, 1, 2));
    client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_native_concurrent_enrollment_rejection_continues_with_the_registered_key_over_pq() {
    let wire = Wire::new(133).await;
    let user = account(&wire.f, "concurrent_native").await;
    let first = DeviceIdentity::from_seed([134; 32]).unwrap();
    let first_client = PqcEndpoint::client(&first).await.unwrap();
    let second = DeviceIdentity::from_seed([135; 32]).unwrap();
    let second_client = PqcEndpoint::client(&second).await.unwrap();
    let first_start = wire.begin(&first_client, &first, user, 1).await;
    let first_options = wire
        .options(&first_client, &first_start, 2, Some(PASSWORD))
        .await;
    let second_start = wire.begin(&second_client, &second, user, 3).await;
    let second_options = wire
        .options(&second_client, &second_start, 4, Some(PASSWORD))
        .await;
    let mut first_authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let mut second_authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let first_finish = finish_request(
        &first_start,
        &first,
        5,
        credential(&mut first_authenticator, &first_options, &wire.address),
    );
    let second_finish = finish_request(
        &second_start,
        &second,
        6,
        credential(&mut second_authenticator, &second_options, &wire.address),
    );
    assert_eq!(
        wire.request(&second_client, &second_finish).await["body"]["session"]["kind"],
        "session"
    );
    let rejected = wire.request(&first_client, &first_finish).await;
    assert_eq!(
        verified(&rejected, &first_finish),
        Some(FinishRejectionReason::CredentialChanged)
    );
    assert_eq!(wire.request(&first_client, &first_finish).await, rejected);
    assert_eq!(
        counts(&wire.f).await,
        (1, 1, 2),
        "the original invitation issued no grant; the competing invitation owns its session"
    );
    let assertion = wire.options(&first_client, &first_start, 7, None).await;
    assert_eq!(assertion["kind"], "assertion");
    let retry = finish_request(
        &first_start,
        &first,
        8,
        credential(&mut second_authenticator, &assertion, &wire.address),
    );
    assert_eq!(
        wire.request(&first_client, &retry).await["body"]["session"]["kind"],
        "session"
    );
    assert_eq!(counts(&wire.f).await, (1, 2, 3));
    first_client.close().await;
    second_client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_native_rejection_receipt_rolls_back_before_any_client_can_reset() {
    let f = fixture().await;
    let user = account(&f, "rollback_negative").await;
    let device = DeviceIdentity::from_seed([136; 32]).unwrap();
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
    f.state
        .users
        .change_password(user, "Changed rollback account password")
        .await
        .unwrap();
    sqlx::query("CREATE TRIGGER FailNativeRejection BEFORE INSERT ON BluefinMeshReceipts BEGIN SELECT RAISE(ABORT,'fixture rejection failure'); END")
        .execute(f.db.writer()).await.unwrap();
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), finish.clone())
            .await
            .is_err()
    );
    assert_eq!(counts(&f).await, (0, 0, 0));
    {
        let pending = f.service.pending.lock().await;
        let pending = pending
            .get(start["body"]["challenge_id"].as_str().unwrap())
            .unwrap();
        assert!(matches!(pending.ceremony, Ceremony::EnrollLogin { .. }));
        assert!(pending.finish_attempt.is_some());
    }
    sqlx::query("DROP TRIGGER FailNativeRejection")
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
        Some(FinishRejectionReason::AccountChanged)
    );
    assert_eq!(counts(&f).await, (0, 0, 1));
    let restarted = Service::new_with_native_passkeys(
        f.db.clone(),
        "https://unreachable-nas.example",
        f.service.address.clone(),
        None,
        Some(&profile()),
    )
    .await
    .unwrap();
    assert_eq!(
        restarted
            .handle(&f.state, &device.public_key(), finish)
            .await
            .unwrap(),
        rejected,
        "a committed no-grant receipt survives pending-map and issuer-epoch replacement"
    );
}

#[tokio::test]
async fn mesh_native_account_unavailable_rejection_is_terminal_and_durable_over_pq() {
    let wire = Wire::new(137).await;
    let user = account(&wire.f, "disabled_native").await;
    let device = DeviceIdentity::from_seed([138; 32]).unwrap();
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
    remote_access(&wire.f, user, false).await;
    let rejected = wire.request(&client, &finish).await;
    assert_eq!(
        verified(&rejected, &finish),
        Some(FinishRejectionReason::AccountUnavailable)
    );
    assert_eq!(counts(&wire.f).await, (0, 0, 1));
    remote_access(&wire.f, user, true).await;
    assert_eq!(
        wire.request(&client, &finish).await,
        rejected,
        "a restored permission cannot revive a terminal rejected request"
    );
    client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_native_success_receipt_is_never_reclassified_after_revocation_expiry_or_policy_denial()
 {
    for (seed, condition) in [(139, "revoked"), (141, "expired"), (143, "forbidden")] {
        let wire = Wire::new(seed).await;
        let user = account(&wire.f, "issued_native").await;
        let device = DeviceIdentity::from_seed([seed + 1; 32]).unwrap();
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
        let session = issued["body"]["session"]["id"].as_str().unwrap();
        match condition {
            "revoked" => {
                wire.f
                    .service
                    .revoke_session(&wire.f.state, &device.public_key(), session, [4; 32])
                    .await
                    .unwrap();
            }
            "expired" => {
                sqlx::query("UPDATE BluefinMeshSessions SET Expires=0 WHERE Id=?")
                    .bind(session)
                    .execute(wire.f.db.writer())
                    .await
                    .unwrap();
            }
            _ => remote_access(&wire.f, user, false).await,
        }
        let refused = wire.request(&client, &finish).await;
        assert_eq!(refused["body"]["type"], "error", "{condition}");
        assert_eq!(
            verified(&refused, &finish),
            None,
            "denial is not proof that this request never issued a session"
        );
        assert_eq!(wire.stored(&finish).await, issued);
        assert_eq!(counts(&wire.f).await, (1, 1, 1));
        client.close().await;
        wire.stop().await;
    }
}

#[path = "bluefin_mesh_expired_finish_tests.rs"]
mod expired_tests;

#[tokio::test]
async fn mesh_device_approval_binds_the_grant_to_one_key_over_pq() {
    let wire = Wire::new(157).await;
    let user = account(&wire.f, "device_approval").await;
    let approved = DeviceIdentity::from_seed([158; 32]).unwrap();
    let other = DeviceIdentity::from_seed([159; 32]).unwrap();
    let approved_client = PqcEndpoint::client(&approved).await.unwrap();
    let other_client = PqcEndpoint::client(&other).await.unwrap();
    let issued = wire
        .f
        .service
        .issue_with_presentation(
            &wire.f.state,
            InviteIntent::DeviceApproval,
            Some(user),
            300,
            InvitePresentation {
                include_images: false,
                device_fingerprint: Some(digest(&approved.public_key())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let invitation = ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap();
    let redemption = |id: u8| {
        envelope(Request::DeviceEnroll {
            request_id: [id; 32],
            invitation: invitation.clone(),
            device_label: "Fixture Apple TV".into(),
        })
    };
    let request = redemption(160);
    assert_eq!(
        wire.request(&other_client, &request).await["body"]["code"],
        "used"
    );
    let first = wire.request(&approved_client, &request).await;
    assert_eq!(first["body"]["type"], "finish_result");
    assert_eq!(
        first["body"]["session"]["userId"],
        user.simple().to_string()
    );
    let session = first["body"]["session"]["id"].as_str().unwrap();
    assert_eq!(wire.request(&approved_client, &request).await, first);
    assert_eq!(
        wire.request(&approved_client, &redemption(161)).await["body"]["code"],
        "used"
    );
    assert_eq!(
        wire.request(&other_client, &request).await["body"]["code"],
        "denied"
    );
    let grants: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM BluefinMeshSessions")
        .fetch_one(wire.f.db.pool())
        .await
        .unwrap();
    assert_eq!(grants, 1);
    assert!(
        wire.f
            .service
            .authorization(&wire.f.state, &other.public_key(), session, "127.0.0.1")
            .await
            .is_err()
    );
    wire.f
        .service
        .revoke_session(&wire.f.state, &approved.public_key(), session, [162; 32])
        .await
        .unwrap();
    assert_eq!(
        wire.request(&approved_client, &request).await["body"]["code"],
        "used"
    );
    approved_client.close().await;
    other_client.close().await;
    wire.stop.send(true).unwrap();
    wire.task.await.unwrap();
}

#[path = "bluefin_mesh_device_approval_tests.rs"]
mod device_approval_tests;

async fn wait_for_durable_finish_receipt(wire: &Wire, id: &[u8]) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let stored: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM BluefinMeshReceipts WHERE RequestId=?)",
            )
            .bind(id)
            .fetch_one(wire.f.db.pool())
            .await
            .unwrap();
            if stored {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

async fn assert_rejected_finish_cannot_change_owner_or_request(
    wire: &Wire,
    client: &PqcEndpoint,
    finish: &Value,
) {
    for field in ["request_id", "challenge_id", "passkey_response"] {
        let mut wrong = finish.clone();
        wrong["body"][field] = match field {
            "request_id" => json!(vec![9u8; 32]),
            "challenge_id" => json!("9".repeat(64)),
            _ => json!({"different":"credential"}),
        };
        assert_eq!(wire.request(client, &wrong).await["body"]["type"], "error");
    }
    let other = DeviceIdentity::from_seed([132; 32]).unwrap();
    let thief = PqcEndpoint::client(&other).await.unwrap();
    assert_eq!(wire.request(&thief, finish).await["body"]["type"], "error");
    thief.close().await;
}
