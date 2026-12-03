//! First passkeys use the existing account owner and the real HTTP bridge.
use super::*;
use std::time::Duration;

const PASSWORD: &str = "Existing account test password only";

struct Http {
    base: String,
    client: reqwest::Client,
    task: tokio::task::JoinHandle<()>,
}
impl Http {
    async fn new(f: &Fixture) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router =
            web::routes().with_state(f.state.clone().with_mesh_accounts(f.service.clone()));
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            base,
            client: reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap(),
            task,
        }
    }
    async fn post(&self, operation: &str, body: Value, origin: &str) -> (u16, Value) {
        let response = self
            .client
            .post(format!(
                "{}/Bluefin/Accounts/Mesh/Passkey/{operation}",
                self.base
            ))
            .header("origin", origin)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let bytes = response.bytes().await.unwrap();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
        };
        (status, value)
    }
    async fn options(&self, start: &Value, password: Option<&str>) -> (u16, Value) {
        let mut body = browser_proof(start);
        if let Some(password) = password {
            body["password"] = json!(password);
        }
        self.post("Options", body, "https://accounts.example").await
    }
    async fn verify(&self, start: &Value, credential: Value) -> u16 {
        let mut body = browser_proof(start);
        body["credential"] = credential;
        self.post("Verify", body, "https://accounts.example")
            .await
            .0
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        self.task.abort();
    }
}
fn browser_proof(start: &Value) -> Value {
    let url = Url::parse(
        start["body"]["passkey_options"]["browserUrl"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let (challenge, secret) = url.fragment().unwrap().split_once('.').unwrap();
    json!({"challenge":challenge,"secret":secret})
}
async fn password_account(f: &Fixture, name: &str, password: &str) -> Uuid {
    let account = f
        .state
        .users
        .create_signup_user(name, password)
        .await
        .unwrap();
    Uuid::parse_str(&account.id).unwrap()
}
async fn counts(f: &Fixture) -> (i64, i64, i64) {
    (
        sqlx::query_scalar("SELECT COUNT(*) FROM BluefinPasskeys")
            .fetch_one(f.db.pool())
            .await
            .unwrap(),
        sqlx::query_scalar("SELECT COUNT(*) FROM BluefinMeshSessions")
            .fetch_one(f.db.pool())
            .await
            .unwrap(),
        sqlx::query_scalar("SELECT COUNT(*) FROM BluefinMeshReceipts")
            .fetch_one(f.db.pool())
            .await
            .unwrap(),
    )
}
fn registration_options(
    authenticator: &mut WebauthnAuthenticator<SoftPasskey>,
    options: &Value,
) -> Value {
    let options = serde_json::from_value(json!({"publicKey":options["publicKey"]})).unwrap();
    serde_json::to_value(
        authenticator
            .do_registration(Url::parse("https://accounts.example").unwrap(), options)
            .unwrap(),
    )
    .unwrap()
}
fn assertion_options(
    authenticator: &mut WebauthnAuthenticator<SoftPasskey>,
    options: &Value,
) -> Value {
    let options = serde_json::from_value(json!({"publicKey":options["publicKey"]})).unwrap();
    serde_json::to_value(
        authenticator
            .do_authentication(Url::parse("https://accounts.example").unwrap(), options)
            .unwrap(),
    )
    .unwrap()
}
async fn enrolled(f: &Fixture, http: &Http, start: &Value) {
    let (status, options) = http.options(start, Some(PASSWORD)).await;
    assert_eq!(status, 200, "{options}");
    assert_eq!(options["kind"], "registration");
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    assert_eq!(
        http.verify(start, registration_options(&mut authenticator, &options))
            .await,
        204
    );
    assert_eq!(counts(f).await, (0, 0, 0));
}
async fn concurrent_key(f: &Fixture, user: Uuid) -> WebauthnAuthenticator<SoftPasskey> {
    let account = f.state.users.get_user_by_id(user).await.unwrap().unwrap();
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let (options, private) = f
        .service
        .ceremony_owner(false)
        .unwrap()
        .start_passkey_registration(user, &account.username, &account.username, None)
        .unwrap();
    let proof = authenticator
        .do_registration(Url::parse("https://accounts.example").unwrap(), options)
        .unwrap();
    let key = f
        .service
        .ceremony_owner(false)
        .unwrap()
        .finish_passkey_registration(&proof, &private)
        .unwrap();
    sqlx::query("INSERT INTO BluefinPasskeys(CredentialId,UserId,Credential) VALUES(?,?,?)")
        .bind(key.cred_id().as_ref())
        .bind(guid_to_db(user))
        .bind(serde_json::to_string(&key).unwrap())
        .execute(f.db.writer())
        .await
        .unwrap();
    authenticator
}

#[tokio::test]
async fn mesh_first_passkey_http_connects_the_existing_account_and_retries_once() {
    let f = Fixture::new().await;
    let user = password_account(&f, "existing-viewer", PASSWORD).await;
    let device = DeviceIdentity::from_seed([91; 32]).unwrap();
    let invite = f.invite(InviteIntent::Login, Some(user)).await;
    let start = begin(&f, invite.clone(), &device, 1, None).await;
    assert_eq!(
        start["body"]["passkey_options"]["kind"],
        "account_verification"
    );
    assert!(start["body"]["passkey_options"]["publicKey"].is_null());
    let http = Http::new(&f).await;
    let (status, options) = http.options(&start, None).await;
    assert_eq!(status, 200);
    assert_eq!(options["kind"], "account_verification");
    assert_eq!(options["username"], "existing-viewer");
    assert_eq!(counts(&f).await, (0, 0, 0));
    enrolled(&f, &http, &start).await;
    // The original Begin result is unchanged even after browser verification.
    assert_eq!(begin(&f, invite, &device, 1, None).await, start);
    let request = finish_request(&start, &device, 2, json!({"browser":true}));
    let completed = f
        .service
        .handle(&f.state, &device.public_key(), request.clone())
        .await
        .unwrap();
    assert_eq!(completed["body"]["session"]["kind"], "session");
    assert_eq!(
        completed["body"]["session"]["userId"],
        user.simple().to_string()
    );
    assert_eq!(completed["body"]["session"]["username"], "existing-viewer");
    assert_eq!(counts(&f).await, (1, 1, 1));
    assert_eq!(
        f.service
            .handle(&f.state, &device.public_key(), request.clone())
            .await
            .unwrap(),
        completed
    );
    let other = DeviceIdentity::from_seed([92; 32]).unwrap();
    assert!(
        f.service
            .handle(&f.state, &other.public_key(), request)
            .await
            .is_err()
    );
    assert_eq!(counts(&f).await, (1, 1, 1));
}

#[tokio::test]
async fn mesh_first_passkey_refuses_missing_blank_wrong_and_other_account_passwords() {
    let f = Fixture::new().await;
    let user = password_account(&f, "existing-viewer", PASSWORD).await;
    password_account(&f, "other-viewer", "Other account password only").await;
    let device = DeviceIdentity::from_seed([93; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &device,
        1,
        None,
    )
    .await;
    let http = Http::new(&f).await;
    let (_, options) = http.options(&start, None).await;
    assert_eq!(options["kind"], "account_verification");
    assert!(options["publicKey"].is_null());
    assert_eq!(http.verify(&start, json!({})).await, 401);
    assert!(
        f.service
            .handle(
                &f.state,
                &device.public_key(),
                finish_request(&start, &device, 2, json!({}))
            )
            .await
            .is_err()
    );
    for password in ["", "wrong password", "Other account password only"] {
        assert_eq!(http.options(&start, Some(password)).await.0, 401);
    }
    assert_eq!(
        f.state
            .users
            .get_user_by_id(user)
            .await
            .unwrap()
            .unwrap()
            .invalid_login_attempt_count,
        2
    );
    assert_eq!(counts(&f).await, (0, 0, 0));
    // Failed or forged attempts do not strand the original account ceremony.
    enrolled(&f, &http, &start).await;
    let result = f
        .service
        .handle(
            &f.state,
            &device.public_key(),
            finish_request(&start, &device, 3, json!({"browser":true})),
        )
        .await
        .unwrap();
    assert_eq!(
        result["body"]["session"]["userId"],
        user.simple().to_string()
    );
}

#[tokio::test]
async fn mesh_first_passkey_checks_origin_secret_and_expiry_before_password_authentication() {
    let f = Fixture::new().await;
    let user = password_account(&f, "existing-viewer", PASSWORD).await;
    let device = DeviceIdentity::from_seed([94; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &device,
        1,
        None,
    )
    .await;
    let http = Http::new(&f).await;
    let mut body = browser_proof(&start);
    body["password"] = json!("incorrect");
    assert_eq!(
        http.post("Options", body.clone(), "https://other.example")
            .await
            .0,
        401
    );
    let mut wrong_secret = body.clone();
    wrong_secret["secret"] = json!("0".repeat(64));
    assert_eq!(
        http.post("Options", wrong_secret, "https://accounts.example")
            .await
            .0,
        401
    );
    let mut wrong_account = body.clone();
    wrong_account["username"] = json!("other-viewer");
    assert_eq!(
        http.post("Options", wrong_account, "https://accounts.example")
            .await
            .0,
        422
    );
    let challenge = body["challenge"].as_str().unwrap();
    f.service
        .pending
        .lock()
        .await
        .get_mut(challenge)
        .unwrap()
        .expires = now() - 1;
    assert_eq!(
        http.post("Options", body, "https://accounts.example")
            .await
            .0,
        401
    );
    assert_eq!(
        f.state
            .users
            .get_user_by_id(user)
            .await
            .unwrap()
            .unwrap()
            .invalid_login_attempt_count,
        0
    );
    assert_eq!(counts(&f).await, (0, 0, 0));
}

#[tokio::test]
async fn mesh_first_passkey_transaction_abort_retains_the_original_browser_proof() {
    let f = Fixture::new().await;
    let user = password_account(&f, "existing-viewer", PASSWORD).await;
    let device = DeviceIdentity::from_seed([95; 32]).unwrap();
    let invite = f.invite(InviteIntent::Login, Some(user)).await;
    let start = begin(&f, invite.clone(), &device, 1, None).await;
    let http = Http::new(&f).await;
    enrolled(&f, &http, &start).await;
    let request = finish_request(&start, &device, 2, json!({"browser":true}));
    sqlx::query("CREATE TRIGGER FailFirstPasskeyReceipt BEFORE INSERT ON BluefinMeshReceipts BEGIN SELECT RAISE(ABORT,'fixture receipt failure'); END")
        .execute(f.db.writer()).await.unwrap();
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), request.clone())
            .await
            .is_err()
    );
    sqlx::query("DROP TRIGGER FailFirstPasskeyReceipt")
        .execute(f.db.writer())
        .await
        .unwrap();
    assert_eq!(counts(&f).await, (0, 0, 0));
    assert_eq!(
        f.service
            .invite_row(&invite)
            .await
            .unwrap()
            .get::<String, _>("State"),
        "claimed"
    );
    assert_eq!(
        http.options(&start, None).await,
        (200, json!({"kind":"verified"}))
    );
    assert!(
        f.service
            .handle(
                &f.state,
                &device.public_key(),
                finish_request(&start, &device, 3, json!({"browser":true}))
            )
            .await
            .is_err()
    );
    let completed = f
        .service
        .handle(&f.state, &device.public_key(), request.clone())
        .await
        .unwrap();
    assert_eq!(
        f.service
            .handle(&f.state, &device.public_key(), request)
            .await
            .unwrap(),
        completed
    );
    assert_eq!(counts(&f).await, (1, 1, 1));
}

#[tokio::test]
async fn mesh_first_passkey_rechecks_password_and_account_identity_before_commit() {
    for query in [
        "UPDATE Users SET Password=? WHERE Id=?",
        "UPDATE Users SET AuthenticationProviderId=? WHERE Id=?",
        "UPDATE Users SET Username=? WHERE Id=?",
    ] {
        let f = Fixture::new().await;
        let user = password_account(&f, "existing-viewer", PASSWORD).await;
        let device = DeviceIdentity::from_seed([96; 32]).unwrap();
        let start = begin(
            &f,
            f.invite(InviteIntent::Login, Some(user)).await,
            &device,
            1,
            None,
        )
        .await;
        let http = Http::new(&f).await;
        enrolled(&f, &http, &start).await;
        sqlx::query(query)
            .bind("changed after account proof")
            .bind(guid_to_db(user))
            .execute(f.db.writer())
            .await
            .unwrap();
        assert!(
            f.service
                .handle(
                    &f.state,
                    &device.public_key(),
                    finish_request(&start, &device, 2, json!({"browser":true}))
                )
                .await
                .is_err()
        );
        assert_eq!(counts(&f).await, (0, 0, 0));
        let (status, options) = http.options(&start, None).await;
        assert_eq!(status, 200);
        assert_eq!(options["kind"], "account_verification");
        assert!(options["publicKey"].is_null());
    }
}

#[tokio::test]
async fn mesh_first_passkey_rechecks_revocation_and_deadline_after_browser_approval() {
    for change in ["revoke", "expire", "epoch"] {
        let f = Fixture::new().await;
        let user = password_account(&f, "existing-viewer", PASSWORD).await;
        let device = DeviceIdentity::from_seed([97; 32]).unwrap();
        let invite = f.invite(InviteIntent::Login, Some(user)).await;
        let start = begin(&f, invite.clone(), &device, 1, None).await;
        let http = Http::new(&f).await;
        enrolled(&f, &http, &start).await;
        match change {
            "revoke" => {
                sqlx::query("UPDATE BluefinMeshInvites SET State='revoked'")
                    .execute(f.db.writer())
                    .await
                    .unwrap();
            }
            "expire" => {
                sqlx::query("UPDATE BluefinMeshInvites SET Expires=?")
                    .bind(now() - 1)
                    .execute(f.db.writer())
                    .await
                    .unwrap();
            }
            "epoch" => {
                sqlx::query("UPDATE BluefinMeshAuthority SET LiveEpoch=?")
                    .bind(vec![3u8; 32])
                    .execute(f.db.writer())
                    .await
                    .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            f.service
                .handle(
                    &f.state,
                    &device.public_key(),
                    finish_request(&start, &device, 2, json!({"browser":true}))
                )
                .await
                .is_err()
        );
        assert_eq!(counts(&f).await, (0, 0, 0));
    }
}

#[tokio::test]
async fn mesh_first_passkey_rechecks_account_policy_after_waiting_for_the_writer() {
    use ferrofin_db::enums::PermissionKind;
    let f = Fixture::file_backed().await;
    let user = password_account(&f, "existing-viewer", PASSWORD).await;
    let device = DeviceIdentity::from_seed([98; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &device,
        1,
        None,
    )
    .await;
    let http = Http::new(&f).await;
    enrolled(&f, &http, &start).await;
    let mut tx = f.db.writer().begin_with("BEGIN IMMEDIATE").await.unwrap();
    let (reached, waiting) = tokio::sync::oneshot::channel();
    *f.service.finish_precheck.lock().unwrap() = Some(reached);
    let request = finish_request(&start, &device, 2, json!({"browser":true}));
    let service = f.service.clone();
    let state = f.state.clone();
    let peer = device.public_key();
    let finish = tokio::spawn(async move { service.handle(&state, &peer, request).await });
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
    sqlx::query("UPDATE Permissions SET Value=0 WHERE UserId=? AND Kind=?")
        .bind(guid_to_db(user))
        .bind(i32::from(PermissionKind::EnableRemoteAccess))
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(5), finish)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    assert_eq!(counts(&f).await, (0, 0, 0));
}

#[tokio::test]
async fn mesh_first_passkey_concurrent_setup_switches_to_the_existing_passkey() {
    for after_verification in [false, true] {
        let f = Fixture::new().await;
        let user = password_account(&f, "existing-viewer", PASSWORD).await;
        let device = DeviceIdentity::from_seed([99; 32]).unwrap();
        let invite = f.invite(InviteIntent::Login, Some(user)).await;
        let start = begin(&f, invite.clone(), &device, 1, None).await;
        let http = Http::new(&f).await;
        if after_verification {
            enrolled(&f, &http, &start).await;
        }
        let mut authenticator = concurrent_key(&f, user).await;
        if after_verification {
            assert!(
                f.service
                    .handle(
                        &f.state,
                        &device.public_key(),
                        finish_request(&start, &device, 2, json!({"browser":true}))
                    )
                    .await
                    .is_err()
            );
        }
        let (status, options) = http.options(&start, None).await;
        assert_eq!(status, 200);
        assert_eq!(options["kind"], "assertion");
        assert_eq!(
            http.verify(&start, assertion_options(&mut authenticator, &options))
                .await,
            204
        );
        let completed = f
            .service
            .handle(
                &f.state,
                &device.public_key(),
                finish_request(&start, &device, 3, json!({"browser":true})),
            )
            .await
            .unwrap();
        assert_eq!(
            completed["body"]["session"]["userId"],
            user.simple().to_string()
        );
        assert_eq!(counts(&f).await, (1, 1, 1));
    }
}

#[tokio::test]
async fn mesh_first_passkey_relay_admission_is_not_an_account_grant() {
    let f = relay_fixture().await;
    let user = password_account(&f, "existing-viewer", PASSWORD).await;
    let store = relay_store();
    let invite = f.invite(InviteIntent::Login, Some(user)).await;
    f.service
        .admit_relay_bootstrap(&f.state, &store, &invite, [8; 32])
        .await
        .unwrap();
    assert!(
        store
            .lock()
            .await
            .allows(&[8; 32], std::time::Instant::now())
    );
    assert_eq!(counts(&f).await, (0, 0, 0));
    assert_eq!(
        f.service
            .invite_row(&invite)
            .await
            .unwrap()
            .get::<String, _>("State"),
        "issued"
    );
}

#[tokio::test]
async fn mesh_first_passkey_lost_verify_reply_resumes_without_disclosing_or_repeating_proof() {
    let f = Fixture::new().await;
    let user = password_account(&f, "existing-viewer", PASSWORD).await;
    let device = DeviceIdentity::from_seed([100; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &device,
        1,
        None,
    )
    .await;
    let http = Http::new(&f).await;
    enrolled(&f, &http, &start).await;
    drop(http);
    // A new browser after a lost Verify reply receives only completion status.
    let resumed = Http::new(&f).await;
    assert_eq!(
        resumed.options(&start, None).await,
        (200, json!({"kind":"verified"}))
    );
    assert_eq!(
        resumed.options(&start, Some("not reauthenticated")).await,
        (200, json!({"kind":"verified"}))
    );
    assert_eq!(
        f.state
            .users
            .get_user_by_id(user)
            .await
            .unwrap()
            .unwrap()
            .invalid_login_attempt_count,
        0
    );
    assert_eq!(counts(&f).await, (0, 0, 0));
    assert_eq!(resumed.verify(&start, json!({})).await, 401);
    let mut proof = browser_proof(&start);
    assert_eq!(
        resumed
            .post("Options", proof.clone(), "https://unrelated.example")
            .await
            .0,
        401
    );
    proof["secret"] = json!("0".repeat(64));
    assert_eq!(
        resumed
            .post("Options", proof, "https://accounts.example")
            .await
            .0,
        401
    );
    let request = finish_request(&start, &device, 2, json!({"browser":true}));
    let completed = f
        .service
        .handle(&f.state, &device.public_key(), request.clone())
        .await
        .unwrap();
    assert_eq!(
        f.service
            .handle(&f.state, &device.public_key(), request)
            .await
            .unwrap(),
        completed
    );
    assert_eq!(counts(&f).await, (1, 1, 1));
    assert_eq!(resumed.options(&start, None).await.0, 401);
}

#[tokio::test]
async fn mesh_first_passkey_verified_status_requires_current_policy_and_live_claim() {
    for change in ["disabled", "remote", "claim", "retired", "expire", "epoch"] {
        let f = Fixture::new().await;
        let user = password_account(&f, "existing-viewer", PASSWORD).await;
        let device = DeviceIdentity::from_seed([101; 32]).unwrap();
        let start = begin(
            &f,
            f.invite(InviteIntent::Login, Some(user)).await,
            &device,
            1,
            None,
        )
        .await;
        let http = Http::new(&f).await;
        enrolled(&f, &http, &start).await;
        match change {
            "disabled" | "remote" => {
                let account = f.state.users.get_user_by_id(user).await.unwrap().unwrap();
                let mut policy = f
                    .state
                    .users
                    .get_user_dto(&account, None)
                    .await
                    .unwrap()
                    .policy
                    .unwrap();
                if change == "disabled" {
                    policy.is_disabled = true;
                } else {
                    policy.enable_remote_access = false;
                }
                f.state.users.update_policy(user, &policy).await.unwrap();
            }
            "claim" => {
                let error = sqlx::query("UPDATE BluefinMeshInvites SET ClaimedDevice=?")
                    .bind(vec![0u8; 1952])
                    .execute(f.db.writer())
                    .await
                    .expect_err("the durable claim cannot be reassigned");
                assert_eq!(
                    error.as_database_error().unwrap().message(),
                    "mesh claim evidence is immutable"
                );
                // A stale in-memory device must still be rejected against the
                // original durable claim, whose evidence remains immutable.
                let proof = browser_proof(&start);
                let challenge = proof["challenge"].as_str().unwrap();
                f.service
                    .pending
                    .lock()
                    .await
                    .get_mut(challenge)
                    .unwrap()
                    .peer
                    .fill(0);
            }
            "retired" => {
                // Retire the claim without rewriting its immutable identity evidence.
                let proof = browser_proof(&start);
                let challenge = proof["challenge"].as_str().unwrap();
                let changed = sqlx::query(
                    "UPDATE BluefinMeshInvites SET State='revoked' WHERE ClaimChallengeId=? AND State='claimed'",
                )
                .bind(challenge)
                .execute(f.db.writer())
                .await
                .unwrap();
                assert_eq!(changed.rows_affected(), 1);
            }
            "expire" => {
                let proof = browser_proof(&start);
                let challenge = proof["challenge"].as_str().unwrap();
                f.service
                    .pending
                    .lock()
                    .await
                    .get_mut(challenge)
                    .unwrap()
                    .expires = now() - 1;
            }
            "epoch" => {
                sqlx::query("UPDATE BluefinMeshAuthority SET LiveEpoch=?")
                    .bind(vec![3u8; 32])
                    .execute(f.db.writer())
                    .await
                    .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(!(200..300).contains(&http.options(&start, None).await.0));
        assert_eq!(counts(&f).await, (0, 0, 0));
    }
}
