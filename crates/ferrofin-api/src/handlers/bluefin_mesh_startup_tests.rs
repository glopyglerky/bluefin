//! Startup without an external RP still uses the same pinned account transport.
use super::*;
use bluefin_mesh_connect::protocol::DeviceEnrollResolutionRequest;

async fn builtin_wire(seed: u8) -> Wire {
    let mut f = Fixture::new().await;
    let endpoint = PqcEndpoint::server(
        &DeviceIdentity::from_seed([seed; 32]).unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        Vec::new(),
        SERVICE,
    )
    .await
    .unwrap();
    let address = endpoint.server_address().unwrap();
    f.service = Service::new_for_builtin_keys(f.db.clone(), None, address.clone(), None, None)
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

async fn key_presentation(f: &Fixture, user: Uuid) -> Value {
    f.service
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
        .unwrap()
}

fn resolution_request(request: &Value) -> Value {
    let original: Envelope<Request> = serde_json::from_value(request.clone()).unwrap();
    serde_json::to_value(Envelope::new(
        DeviceEnrollResolutionRequest::new(original.body).unwrap(),
    ))
    .unwrap()
}

#[tokio::test]
async fn mesh_builtin_startup_enrolls_and_resolves_over_pq_without_any_external_origin() {
    let wire = builtin_wire(111).await;
    assert!(wire.f.service.webauthn.is_none());
    assert!(wire.f.service.native_passkeys.is_none());
    assert!(wire.f.service.browser_page.is_none());
    let user = account(&wire.f, "no_rp_owner").await;
    let issued = key_presentation(&wire.f, user).await;
    let code = issued["code"].as_str().unwrap();
    let native = format!("bluefin://connect/{code}");
    assert_eq!(issued["nativeLink"], native);
    assert_eq!(issued["link"], native);
    assert!(issued.get("webLink").is_none());
    let invitation = ConnectInvite::parse(code).unwrap();
    let device = DeviceIdentity::from_seed([112; 32]).unwrap();
    let client = PqcEndpoint::client(&device).await.unwrap();
    let request = enroll(&invitation, 113);
    let granted = wire.request(&client, &request).await;
    assert_eq!(granted["body"]["type"], "finish_result");
    assert_eq!(
        granted["body"]["session"]["userId"],
        user.simple().to_string()
    );
    assert_eq!(
        granted["body"]["session"]["apiOrigin"],
        wire.f.service.origin
    );
    assert!(wire.f.service.origin.ends_with(".mesh.bluefin.invalid"));
    assert_eq!(
        granted["body"]["session"]["server"],
        serde_json::to_value(&wire.address).unwrap()
    );
    assert_eq!(wire.request(&client, &request).await, granted);
    assert_eq!(
        wire.request(&client, &resolution_request(&request)).await,
        granted
    );
    assert_eq!(counts(&wire.f).await, (0, 1, 1));
    let session = granted["body"]["session"]["id"].as_str().unwrap();
    mesh_test_bearer(&wire.f, session).await;
    wire.f
        .service
        .authorization(&wire.f.state, &device.public_key(), session, "127.0.0.1")
        .await
        .unwrap();
    wire.f
        .service
        .revoke_session(&wire.f.state, &device.public_key(), session, [114; 32])
        .await
        .unwrap();
    let resolved: Envelope<Response> =
        serde_json::from_value(wire.request(&client, &resolution_request(&request)).await).unwrap();
    let original: Envelope<Request> = serde_json::from_value(request).unwrap();
    assert!(
        resolved
            .body
            .verified_device_enroll_rejection(&original.body, &device.public_key())
            .unwrap()
    );
    client.close().await;
    wire.stop().await;
}

#[tokio::test]
async fn mesh_builtin_startup_ignores_ineligible_legacy_urls_and_native_profiles() {
    let mut f = Fixture::new().await;
    let user = account(&f, "invalid_legacy_config").await;
    let mut invalid_native = profile();
    invalid_native.origin = "http://login.bluefin.example".into();
    let device = DeviceIdentity::from_seed([115; 32]).unwrap();
    for published in [
        "not a URL",
        "http://nas.example",
        "https://127.0.0.1",
        "https://user:secret@nas.example",
    ] {
        f.service = Service::new_for_builtin_keys(
            f.db.clone(),
            Some(published),
            address(),
            None,
            Some(&invalid_native),
        )
        .await
        .unwrap();
        assert!(f.service.webauthn.is_none(), "{published}");
        assert!(f.service.native_passkeys.is_none());
        assert!(f.service.web_launch.is_none());
        let issued = key_presentation(&f, user).await;
        assert!(issued.get("webLink").is_none());
        let invitation = ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap();
        let request = envelope(Request::DeviceEnroll {
            request_id: invitation.invitation_id,
            invitation,
            device_label: "Built-in key".into(),
        });
        let granted = f
            .service
            .handle(&f.state, &device.public_key(), request)
            .await
            .unwrap();
        assert_eq!(granted["body"]["type"], "finish_result");
        assert_eq!(
            granted["body"]["session"]["authentication"],
            "mldsa65-device"
        );
    }
}

#[tokio::test]
async fn mesh_builtin_unavailable_legacy_ceremonies_do_not_claim_or_consume_a_grant() {
    let mut f = Fixture::new().await;
    f.service = Service::new_for_builtin_keys(f.db.clone(), None, address(), None, None)
        .await
        .unwrap();
    let user = account(&f, "legacy_unavailable_owner").await;
    let invitation = connect_device(&f, user).await;
    for intent in [InviteIntent::Login, InviteIntent::Signup] {
        let result = f.service.issue(&f.state, intent, Some(user), 300).await;
        assert!(matches!(result, Err(ApiError::ServiceUnavailable(_))));
    }
    let device = DeviceIdentity::from_seed([116; 32]).unwrap();
    let peer = device.public_key();
    let result = f
        .service
        .begin(
            &f.state,
            DeviceRequest {
                peer: &peer,
                request_id: [117; 32],
                request_hash: [118; 32],
            },
            invitation.clone(),
            "Legacy request".into(),
            None,
        )
        .await;
    assert!(matches!(result, Err(ApiError::ServiceUnavailable(_))));
    assert!(f.service.pending.lock().await.is_empty());
    assert_eq!(invite_state(&f, &invitation).await, "issued");
    assert_eq!(counts(&f).await, (0, 0, 0));
    let response = router(&f, None)
        .oneshot(
            HttpRequest::builder()
                .uri("/Bluefin/Accounts/Mesh/Passkey")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let granted = f
        .service
        .handle(&f.state, &peer, enroll(&invitation, 119))
        .await
        .unwrap();
    assert_eq!(granted["body"]["type"], "finish_result");
    assert_eq!(invite_state(&f, &invitation).await, "consumed");
}

#[tokio::test]
async fn mesh_builtin_startup_preserves_configured_legacy_finish_replay_and_revocation() {
    let mut f = Fixture::new().await;
    f.service = Service::new_for_builtin_keys(
        f.db.clone(),
        Some("https://accounts.example"),
        address(),
        None,
        None,
    )
    .await
    .unwrap();
    let (user, mut authenticator) = f.login_account().await;
    let invitation = f.invite(InviteIntent::Login, Some(user)).await;
    let device = DeviceIdentity::from_seed([120; 32]).unwrap();
    let start = begin(&f, invitation, &device, 121, None).await;
    let request = finish_request(&start, &device, 122, assertion(&mut authenticator, &start));
    let granted = f
        .service
        .handle(&f.state, &device.public_key(), request.clone())
        .await
        .unwrap();
    assert_eq!(granted["body"]["type"], "finish_result");
    f.service = Service::new_for_builtin_keys(
        f.db.clone(),
        Some("https://accounts.example"),
        address(),
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        f.service
            .handle(&f.state, &device.public_key(), request.clone())
            .await
            .unwrap(),
        granted
    );
    let session = granted["body"]["session"]["id"].as_str().unwrap();
    mesh_test_bearer(&f, session).await;
    f.service
        .authorization(&f.state, &device.public_key(), session, "127.0.0.1")
        .await
        .unwrap();
    f.service
        .revoke_session(&f.state, &device.public_key(), session, [123; 32])
        .await
        .unwrap();
    assert!(
        f.service
            .handle(&f.state, &device.public_key(), request)
            .await
            .is_err()
    );
    assert_eq!(counts(&f).await, (1, 1, 1));
}

#[test]
fn mesh_builtin_internal_origin_tracks_server_pins_without_advertising_a_web_launch() {
    let original = address();
    let first = configuration::Configuration::builtin(None, &original, None, None).unwrap();
    let mut routed = original.clone();
    routed.direct_addresses = vec!["127.0.0.1:49216".parse().unwrap()];
    routed.relay_urls = vec!["https://relay.example/".into()];
    let moved = configuration::Configuration::builtin(None, &routed, None, None).unwrap();
    assert_eq!(first.origin, moved.origin);
    let mut other = original.clone();
    other.server_certificate_sha256[0] ^= 1;
    let changed = configuration::Configuration::builtin(None, &other, None, None).unwrap();
    assert_ne!(first.origin, changed.origin);
    let identity = original.identity();
    assert_eq!(
        first.origin,
        format!(
            "https://{}.{}.mesh.bluefin.invalid",
            &identity[..32],
            &identity[32..],
        )
    );
    assert!(first.web_launch.is_none());
    assert!(first.browser_page.is_none());
    assert!(first.webauthn.is_none());
}

#[tokio::test]
async fn mesh_builtin_explicit_web_launch_is_separate_and_invalid_launch_keeps_live_owner() {
    let mut f = Fixture::new().await;
    f.service = Service::new_for_builtin_keys(
        f.db.clone(),
        None,
        address(),
        Some("https://apps.example/bluefin/"),
        None,
    )
    .await
    .unwrap();
    let user = account(&f, "separate_web_launch").await;
    let issued = key_presentation(&f, user).await;
    let invitation = ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap();
    let expected = WebLaunchBase::parse("https://apps.example/bluefin/")
        .unwrap()
        .invitation_url(&invitation)
        .unwrap();
    assert_eq!(issued["webLink"], expected);
    assert_eq!(issued["link"], expected);
    assert_eq!(
        issued["nativeLink"],
        format!("bluefin://connect/{}", issued["code"].as_str().unwrap())
    );
    assert!(f.service.webauthn.is_none());
    assert!(f.service.origin.ends_with(".mesh.bluefin.invalid"));
    assert!(
        Service::new_for_builtin_keys(
            f.db.clone(),
            None,
            address(),
            Some("http://apps.example/bluefin/"),
            None,
        )
        .await
        .is_err()
    );
    assert_eq!(invite_state(&f, &invitation).await, "issued");
    let device = DeviceIdentity::from_seed([124; 32]).unwrap();
    let granted = f
        .service
        .handle(&f.state, &device.public_key(), enroll(&invitation, 125))
        .await
        .unwrap();
    assert_eq!(granted["body"]["type"], "finish_result");
}

#[tokio::test]
async fn mesh_builtin_startup_retains_an_eligible_legacy_profile_without_a_published_url() {
    let f = Fixture::new().await;
    let service =
        Service::new_for_builtin_keys(f.db.clone(), None, address(), None, Some(&profile()))
            .await
            .unwrap();
    assert!(service.native_passkeys.is_some());
    assert!(service.webauthn.is_some());
    assert_eq!(service.origin, NATIVE_ORIGIN);
    assert!(service.web_launch.is_some());
    assert!(service.ceremony_owner(true).is_ok());
    assert!(service.ceremony_owner(false).is_ok());
}
