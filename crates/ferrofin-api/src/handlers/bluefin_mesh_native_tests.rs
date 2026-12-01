//! Native ceremonies exercise the existing account owner and actual PQ transport.
use super::*;
use bluefin_mesh_connect::{native::PqcEndpoint, protocol::PasskeyOptionsRequest};

const NATIVE_ORIGIN: &str = "https://login.bluefin.example";
const PASSWORD: &str = "Native connection account test password";
const ANDROID_ORIGIN: &str = "android:apk-key-hash:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
const OTHER_ANDROID_ORIGIN: &str =
    "android:apk-key-hash:AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI";
fn profile() -> NativePasskeyConfig {
    NativePasskeyConfig {
        rp_id: "login.bluefin.example".into(),
        origin: NATIVE_ORIGIN.into(),
        android_origins: vec![],
    }
}
async fn fixture() -> Fixture {
    let mut f = Fixture::new().await;
    f.service = Service::new_with_native_passkeys(
        f.db.clone(),
        "https://unreachable-nas.example",
        address(),
        None,
        Some(&profile()),
    )
    .await
    .unwrap();
    f
}
async fn account(f: &Fixture, username: &str) -> Uuid {
    Uuid::parse_str(
        &f.state
            .users
            .create_signup_user(username, PASSWORD)
            .await
            .unwrap()
            .id,
    )
    .unwrap()
}
fn options_request(start: &Value, id: u8, password: Option<&str>) -> Value {
    serde_json::to_value(Envelope::new(PasskeyOptionsRequest::new(
        [id; 32],
        start["body"]["challenge_id"].as_str().unwrap().to_owned(),
        password,
    )))
    .unwrap()
}
async fn options(
    f: &Fixture,
    device: &DeviceIdentity,
    start: &Value,
    password: Option<&str>,
) -> Value {
    f.service
        .handle(
            &f.state,
            &device.public_key(),
            options_request(start, 11, password),
        )
        .await
        .unwrap()["body"]["passkey_options"]
        .clone()
}
fn credential(
    authenticator: &mut WebauthnAuthenticator<SoftPasskey>,
    options: &Value,
    server: &ServerAddress,
) -> Value {
    use base64_022::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let origin = Url::parse(NATIVE_ORIGIN).unwrap();
    let mut input = json!({"publicKey":options["publicKey"]});
    if options["kind"] == "registration" {
        // SoftPasskey models signatures and UV but not a discoverable store.
        // Native request assertions below separately require residentKey.
        input["publicKey"]["authenticatorSelection"]["requireResidentKey"] = json!(false);
        input["publicKey"]["authenticatorSelection"]["residentKey"] = json!("discouraged");
        serde_json::to_value(
            authenticator
                .do_registration(origin, serde_json::from_value(input).unwrap())
                .unwrap(),
        )
        .unwrap()
    } else {
        let mut response = serde_json::to_value(
            authenticator
                .do_authentication(origin, serde_json::from_value(input).unwrap())
                .unwrap(),
        )
        .unwrap();
        // Model the platform's stored credential user ID, which is not part of
        // the WebAuthn signature and must be checked before leaving the app.
        response["response"]["userHandle"] = json!(
            URL_SAFE_NO_PAD.encode(
                server
                    .native_passkey_user_handle(options["accountBindingId"].as_str().unwrap())
                    .unwrap()
            )
        );
        response
    }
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

#[test]
fn mesh_native_profile_rejects_untrusted_or_noncanonical_origins() {
    let valid = profile();
    valid.validate().unwrap();
    let punycode = NativePasskeyConfig {
        rp_id: "login.xn--p1ai".into(),
        origin: "https://login.xn--p1ai".into(),
        android_origins: vec![],
    };
    punycode.validate().unwrap();
    let mut android = valid.clone();
    android.android_origins = vec![ANDROID_ORIGIN.into()];
    android.validate().unwrap();
    for origin in [
        "http://login.bluefin.example",
        "https://login.bluefin.example/",
        "https://other.example",
        "https://login.bluefin.example:443",
        "https://login.bluefin.example?x=1",
    ] {
        let mut invalid = valid.clone();
        invalid.origin = origin.into();
        assert!(invalid.validate().is_err(), "{origin}");
    }
    for origin in [
        "android:apk-key-hash:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "https://attacker.example",
        "android:apk-key-hash:*",
        "android:apk-key-hash:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        "android:apk-key-hash:short",
    ] {
        let mut invalid = valid.clone();
        invalid.android_origins = vec![origin.into()];
        assert!(invalid.validate().is_err(), "{origin}");
    }
    for rp in [
        "localhost",
        "127.0.0.1",
        "login.bluefin.123",
        "Login.bluefin.example",
        "login_bluefin.example",
        "*.bluefin.example",
        "login.bluefin.example.",
        "-login.bluefin.example",
        "login-.bluefin.example",
        "login..example",
    ] {
        let invalid = NativePasskeyConfig {
            rp_id: rp.into(),
            origin: format!("https://{rp}"),
            android_origins: vec![],
        };
        assert!(invalid.validate().is_err(), "{rp}");
    }
    let too_long_label = format!("{}.example", "a".repeat(64));
    assert!(
        NativePasskeyConfig {
            origin: format!("https://{too_long_label}"),
            rp_id: too_long_label,
            android_origins: vec![]
        }
        .validate()
        .is_err()
    );
    let mut duplicate = android.clone();
    duplicate.android_origins.extend(android.android_origins);
    assert!(duplicate.validate().is_err());
    let request = PasskeyOptionsRequest::new([1; 32], "a".repeat(64), Some("ephemeral"));
    request.validate().unwrap();
    let wire = serde_json::to_value(Envelope::new(request)).unwrap();
    assert_eq!(wire["body"]["type"], "passkey_options");
    assert!(
        serde_json::from_value::<Envelope<Request>>(wire).is_err(),
        "password requests never enter receipted Begin/Finish parsing"
    );
}

#[test]
fn mesh_native_android_origin_is_verified_by_the_credential_signature_and_allowlist() {
    use webauthn_authenticator_rs::AuthenticatorBackend;
    let mut config = profile();
    config.android_origins = vec![ANDROID_ORIGIN.into()];
    let profile = native::Profile::new(&config).unwrap();
    let mut authenticator = SoftPasskey::new(true);
    let (creation, registration) = profile
        .webauthn
        .start_passkey_registration(Uuid::new_v4(), "viewer", "Viewer", None)
        .unwrap();
    // The backend models Credential Manager's native clientDataJSON. It signs
    // the actual opaque app origin; no browser-origin validation is bypassed
    // by production code and no signed field is rewritten after signing.
    let registered = AuthenticatorBackend::perform_register(
        &mut authenticator,
        Url::parse(ANDROID_ORIGIN).unwrap(),
        creation.public_key,
        60_000,
    )
    .unwrap();
    let key = profile
        .webauthn
        .finish_passkey_registration(&registered, &registration)
        .unwrap();
    for (origin, accepted) in [
        (ANDROID_ORIGIN, true),
        (NATIVE_ORIGIN, true),
        (OTHER_ANDROID_ORIGIN, false),
        ("android:apk-key-hash:unapproved", false),
        ("https://attacker.example", false),
    ] {
        let (request, authentication) = profile
            .webauthn
            .start_passkey_authentication(std::slice::from_ref(&key))
            .unwrap();
        let signed = AuthenticatorBackend::perform_auth(
            &mut authenticator,
            Url::parse(origin).unwrap(),
            request.public_key,
            60_000,
        )
        .unwrap();
        assert_eq!(
            profile
                .webauthn
                .finish_passkey_authentication(&signed, &authentication)
                .is_ok(),
            accepted,
            "{origin}"
        );
    }
}

#[tokio::test]
async fn mesh_native_user_handle_is_stable_per_nas_and_account() {
    let f = fixture().await;
    let mut other = fixture().await;
    let mut other_address = address();
    other_address.endpoint_id = [12; 32];
    other.service = Service::new_with_native_passkeys(
        other.db.clone(),
        "https://unreachable-nas.example",
        other_address,
        None,
        Some(&profile()),
    )
    .await
    .unwrap();
    let user = Uuid::new_v4();
    let binding = user.simple().to_string();
    let handle = f.service.native_user_handle(&binding).unwrap();
    assert_ne!(handle, user);
    assert_ne!(handle, other.service.native_user_handle(&binding).unwrap());
    assert_ne!(
        handle,
        f.service
            .native_user_handle(&Uuid::new_v4().simple().to_string())
            .unwrap()
    );
    let restarted = Service::new_with_native_passkeys(
        f.db.clone(),
        "https://changed-routing.example",
        address(),
        None,
        Some(&profile()),
    )
    .await
    .unwrap();
    assert_eq!(handle, restarted.native_user_handle(&binding).unwrap());
}

#[tokio::test]
async fn mesh_native_options_bind_peer_account_password_and_disable_browser_capability() {
    let f = fixture().await;
    let user = account(&f, "nativeviewer").await;
    let device = DeviceIdentity::from_seed([101; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &device,
        1,
        None,
    )
    .await;
    let request = options_request(&start, 2, None);
    let other = DeviceIdentity::from_seed([102; 32]).unwrap();
    assert!(
        f.service
            .handle(&f.state, &other.public_key(), request.clone())
            .await
            .is_err()
    );
    let initial = options(&f, &device, &start, None).await;
    assert_eq!(initial["kind"], "account_verification");
    assert_eq!(initial["username"], "nativeviewer");
    assert_eq!(initial["rpId"], "login.bluefin.example");
    assert_eq!(initial["accountBindingId"], user.simple().to_string());
    assert!(initial["publicKey"].is_null());
    assert!(initial.get("browserUrl").is_none());
    let mut another_account = request;
    another_account["body"]["account_id"] = json!(Uuid::new_v4());
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), another_account)
            .await
            .is_err()
    );
    assert!(
        f.service
            .handle(
                &f.state,
                &device.public_key(),
                options_request(&start, 3, Some("wrong password"))
            )
            .await
            .is_err()
    );
    assert!(
        f.service
            .handle(
                &f.state,
                &device.public_key(),
                options_request(&start, 4, Some(&"x".repeat(513)))
            )
            .await
            .is_err()
    );
    assert_eq!(counts(&f).await, (0, 0, 0));
    let prepared = options(&f, &device, &start, Some(PASSWORD)).await;
    assert_eq!(prepared["kind"], "registration");
    assert_eq!(prepared["publicKey"]["rp"]["id"], "login.bluefin.example");
    assert_eq!(
        prepared["publicKey"]["authenticatorSelection"]["userVerification"],
        "required"
    );
    assert_eq!(
        prepared["publicKey"]["authenticatorSelection"]["residentKey"],
        "required"
    );
    assert_eq!(
        prepared["publicKey"]["authenticatorSelection"]["requireResidentKey"],
        true
    );
    assert_eq!(prepared["accountBindingId"], user.simple().to_string());
    assert!(
        prepared["publicKey"]["pubKeyCredParams"]
            .as_array()
            .unwrap()
            .iter()
            .any(|alg| alg["alg"] == -7)
    );
    assert_eq!(
        options(&f, &device, &start, None).await,
        prepared,
        "a lost Options reply resumes the same ceremony"
    );
    assert_eq!(counts(&f).await, (0, 0, 0));

    assert_native_claim_rejects_browser_downgrade(&f, &start).await;
    assert!(!serde_json::to_string(&prepared).unwrap().contains(PASSWORD));
}

#[tokio::test]
async fn mesh_native_credentials_keep_legacy_web_rp_separate_and_authenticate_natively() {
    let mut f = Fixture::new().await;
    f.service = Service::new_with_native_passkeys(
        f.db.clone(),
        "https://accounts.example",
        address(),
        None,
        Some(&profile()),
    )
    .await
    .unwrap();
    let (user, mut web_authenticator) = f.login_account().await;
    let device = DeviceIdentity::from_seed([103; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &device,
        1,
        None,
    )
    .await;
    assert_eq!(start["body"]["passkey_options"]["kind"], "assertion");
    assert_eq!(
        options(&f, &device, &start, None).await["kind"],
        "account_verification",
        "legacy web credentials must not be offered at the distribution RP"
    );
    let native = options(&f, &device, &start, Some("A long test password only")).await;
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let finish = finish_request(
        &start,
        &device,
        2,
        credential(&mut authenticator, &native, &f.service.address),
    );
    let completed = f
        .service
        .handle(&f.state, &device.public_key(), finish.clone())
        .await
        .unwrap();
    assert_eq!(
        completed["body"]["session"]["userId"],
        user.simple().to_string()
    );
    assert_eq!(f.service.credentials(user).await.unwrap().len(), 1);
    assert_eq!(
        f.service.credentials_for(user, true).await.unwrap().len(),
        1
    );
    assert_eq!(
        f.service
            .handle(&f.state, &device.public_key(), finish)
            .await
            .unwrap(),
        completed
    );

    let next = DeviceIdentity::from_seed([104; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &next,
        3,
        None,
    )
    .await;
    let native = options(&f, &next, &start, None).await;
    assert_eq!(native["kind"], "assertion");
    assert_eq!(native["publicKey"]["userVerification"], "required");
    let finish = finish_request(
        &start,
        &next,
        4,
        credential(&mut authenticator, &native, &f.service.address),
    );
    f.service
        .handle(&f.state, &next.public_key(), finish)
        .await
        .unwrap();

    let web_device = DeviceIdentity::from_seed([105; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &web_device,
        5,
        None,
    )
    .await;
    let finish = finish_request(
        &start,
        &web_device,
        6,
        assertion(&mut web_authenticator, &start),
    );
    f.service
        .handle(&f.state, &web_device.public_key(), finish)
        .await
        .unwrap();
    assert_eq!(counts(&f).await, (2, 3, 3));
}

#[tokio::test]
async fn mesh_native_registration_and_receipt_roll_back_together_for_exact_retry() {
    let f = fixture().await;
    let user = account(&f, "rollbackviewer").await;
    let device = DeviceIdentity::from_seed([106; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &device,
        1,
        None,
    )
    .await;
    let options = options(&f, &device, &start, Some(PASSWORD)).await;
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let finish = finish_request(
        &start,
        &device,
        2,
        credential(&mut authenticator, &options, &f.service.address),
    );
    sqlx::query("CREATE TRIGGER refuse_native_session BEFORE INSERT ON BluefinMeshSessions BEGIN SELECT RAISE(ABORT,'synthetic interrupted native commit'); END").execute(f.db.writer()).await.unwrap();
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), finish.clone())
            .await
            .is_err()
    );
    assert_eq!(counts(&f).await, (0, 0, 0));
    sqlx::query("DROP TRIGGER refuse_native_session")
        .execute(f.db.writer())
        .await
        .unwrap();
    let response = f
        .service
        .handle(&f.state, &device.public_key(), finish.clone())
        .await
        .unwrap();
    assert_eq!(counts(&f).await, (1, 1, 1));
    assert_eq!(
        f.service
            .handle(&f.state, &device.public_key(), finish)
            .await
            .unwrap(),
        response
    );
}

#[tokio::test]
async fn mesh_native_signup_keeps_its_rp_through_account_owner_approval() {
    let f = fixture().await;
    let device = DeviceIdentity::from_seed([107; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Signup, None).await,
        &device,
        1,
        Some("native_signup"),
    )
    .await;
    let options = options(&f, &device, &start, None).await;
    assert_eq!(options["kind"], "registration");
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let finish = finish_request(
        &start,
        &device,
        2,
        credential(&mut authenticator, &options, &f.service.address),
    );
    let response = f
        .service
        .handle(&f.state, &device.public_key(), finish)
        .await
        .unwrap();
    let handle = response["body"]["session"]["handle"].as_str().unwrap();
    let account = f.state.users.approve_mesh_signup(handle).await.unwrap();
    let user = Uuid::parse_str(&account.id).unwrap();
    assert_eq!(
        f.service.credentials_for(user, true).await.unwrap().len(),
        1
    );
    assert_eq!(f.service.credentials(user).await.unwrap().len(), 0);
    let next = DeviceIdentity::from_seed([118; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &next,
        3,
        None,
    )
    .await;
    let assertion = options_request(&start, 4, None);
    let assertion = f
        .service
        .handle(&f.state, &next.public_key(), assertion)
        .await
        .unwrap()["body"]["passkey_options"]
        .clone();
    assert_eq!(assertion["kind"], "assertion");
    assert_eq!(
        assertion["accountBindingId"], options["accountBindingId"],
        "approval keeps the preallocated signup binding"
    );
    let finish = finish_request(
        &start,
        &next,
        5,
        credential(&mut authenticator, &assertion, &f.service.address),
    );
    assert!(
        f.service
            .handle(&f.state, &next.public_key(), finish)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn mesh_native_passkey_flow_runs_entirely_over_real_pq_without_nas_https() {
    let mut f = fixture().await;
    let server = PqcEndpoint::server(
        &DeviceIdentity::from_seed([108; 32]).unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        vec![],
        SERVICE,
    )
    .await
    .unwrap();
    let address = server.server_address().unwrap();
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
    let user = account(&f, "wireviewer").await;
    let invite = f.invite(InviteIntent::Login, Some(user)).await;
    let (stop, stopping) = tokio::sync::watch::channel(false);
    let task = tokio::spawn(crate::mesh_transport::run(
        server,
        f.state.clone(),
        crate::create_router(f.state.clone()),
        stopping,
    ));
    let device = DeviceIdentity::from_seed([109; 32]).unwrap();
    let client = PqcEndpoint::client(&device).await.unwrap();
    let mut connection = client.connect(&invite).await.unwrap();
    let beginning = envelope(Request::Begin {
        request_id: [1; 32],
        invitation: invite,
        device_public_key: device.public_key(),
        device_label: "Native PQ client".into(),
        account_name: None,
    });
    connection.send(&beginning).await.unwrap();
    let start: Value = connection.receive().await.unwrap();
    connection
        .send(&options_request(&start, 2, None))
        .await
        .unwrap();
    let prompt: Value = connection.receive().await.unwrap();
    assert_eq!(
        prompt["body"]["passkey_options"]["kind"],
        "account_verification"
    );
    connection
        .send(&options_request(&start, 3, Some(PASSWORD)))
        .await
        .unwrap();
    let prepared: Value = connection.receive().await.unwrap();
    let options = &prepared["body"]["passkey_options"];
    assert_eq!(options["kind"], "registration");
    assert_eq!(options["origin"], NATIVE_ORIGIN);
    assert!(options.get("browserUrl").is_none());
    connection.send(&beginning).await.unwrap();
    assert_eq!(
        connection.receive::<Value>().await.unwrap(),
        start,
        "Begin remains immutable after native selection"
    );
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let finish = finish_request(
        &start,
        &device,
        4,
        credential(&mut authenticator, options, &f.service.address),
    );
    connection.send(&finish).await.unwrap();
    let result: Value = connection.receive().await.unwrap();
    assert_eq!(result["body"]["session"]["kind"], "session");
    assert_eq!(
        result["body"]["session"]["userId"],
        user.simple().to_string()
    );
    connection.close().await;
    // A new connection proves the same device again and recovers exact receipt.
    let mut resumed = client.connect_server(&address).await.unwrap();
    resumed.send(&finish).await.unwrap();
    assert_eq!(resumed.receive::<Value>().await.unwrap(), result);
    let thief_device = DeviceIdentity::from_seed([110; 32]).unwrap();
    let thief = PqcEndpoint::client(&thief_device).await.unwrap();
    let mut copied = thief.connect_server(&address).await.unwrap();
    copied.send(&finish).await.unwrap();
    assert_eq!(
        copied.receive::<Value>().await.unwrap()["body"]["code"],
        "denied"
    );
    assert_eq!(counts(&f).await, (1, 1, 1));
    copied.close().await;
    resumed.close().await;
    client.close().await;
    thief.close().await;
    stop.send(true).unwrap();
    let receipt = task.await.unwrap().unwrap();
    assert!(receipt.endpoint_closed);
    assert!(receipt.joined_connections >= 3);
}

#[tokio::test]
async fn mesh_native_assertions_require_the_stored_nas_scoped_user_handle() {
    let f = fixture().await;
    let user = account(&f, "scopedviewer").await;
    let first = DeviceIdentity::from_seed([119; 32]).unwrap();
    let start = begin(
        &f,
        f.invite(InviteIntent::Login, Some(user)).await,
        &first,
        1,
        None,
    )
    .await;
    let registration = options(&f, &first, &start, Some(PASSWORD)).await;
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let finish = finish_request(
        &start,
        &first,
        2,
        credential(&mut authenticator, &registration, &f.service.address),
    );
    f.service
        .handle(&f.state, &first.public_key(), finish)
        .await
        .unwrap();
    for (seed, supplied) in [(120, None), (121, Some("other-nas-user-handle"))] {
        let device = DeviceIdentity::from_seed([seed; 32]).unwrap();
        let start = begin(
            &f,
            f.invite(InviteIntent::Login, Some(user)).await,
            &device,
            seed,
            None,
        )
        .await;
        let assertion = options(&f, &device, &start, None).await;
        let mut response = credential(&mut authenticator, &assertion, &f.service.address);
        response["response"]["userHandle"] = json!(supplied);
        let finish = finish_request(&start, &device, seed + 10, response);
        assert!(
            f.service
                .handle(&f.state, &device.public_key(), finish)
                .await
                .is_err()
        );
    }
    assert_eq!(
        counts(&f).await,
        (1, 1, 1),
        "a valid RP signature does not bypass the NAS/account scope"
    );
    let mut rotated = address();
    rotated.server_certificate_sha256 = [14; 32];
    let rotated = Service::new_with_native_passkeys(
        f.db.clone(),
        "https://unreachable-nas.example",
        rotated,
        None,
        Some(&profile()),
    )
    .await
    .unwrap();
    assert!(
        rotated
            .credentials_for(user, true)
            .await
            .unwrap()
            .is_empty(),
        "a new NAS pin cannot offer a prior handle"
    );
    assert_eq!(
        counts(&f).await,
        (1, 1, 1),
        "old scoped keys remain intact after an identity change"
    );
}

#[path = "bluefin_mesh_finish_recovery_tests.rs"]
mod rejection_tests;

async fn assert_native_claim_rejects_browser_downgrade(f: &Fixture, start: &Value) {
    // The old capability cannot downgrade this same claim back to a web RP.
    let page = Url::parse(
        start["body"]["passkey_options"]["browserUrl"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let (challenge, secret) = page.fragment().unwrap().split_once('.').unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/Bluefin/Accounts/Mesh/Passkey/Options",
        listener.local_addr().unwrap()
    );
    let router = web::routes().with_state(f.state.clone().with_mesh_accounts(f.service.clone()));
    let http = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(url)
        .header("origin", "https://unreachable-nas.example")
        .json(&json!({"challenge":challenge,"secret":secret,"password":PASSWORD}))
        .send()
        .await
        .unwrap();
    assert!(!response.status().is_success());
    http.abort();
}
