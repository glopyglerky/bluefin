//! App-only admission checks remain beside the FFI envelope.
use serde_json::json;
use std::sync::atomic::Ordering;

#[test]
fn lifecycle_controls_bypass_busy_ffi_admission_without_admitting_remote_work() {
    let _ffi = crate::tests::FFI_TEST_LOCK.lock().unwrap();
    crate::mesh_connection::close_resources().unwrap();
    // Exhaust ordinary FFI admission without involving a socket or credential.
    struct RestoreAdmission(usize);
    impl Drop for RestoreAdmission {
        fn drop(&mut self) {
            crate::ACTIVE.store(self.0, Ordering::SeqCst);
        }
    }
    let _restore = RestoreAdmission(crate::ACTIVE.swap(4, Ordering::SeqCst));
    let changed = crate::envelope(br#"{"operation":"meshNetworkChanged"}"#);
    assert_eq!(changed["ok"], true);
    assert_eq!(changed["value"]["notified"], 0);
    let suspended = crate::envelope(br#"{"operation":"meshSuspendResources"}"#);
    assert_eq!(suspended["ok"], true);
    let closed = crate::envelope(br#"{"operation":"meshCloseResources"}"#);
    assert_eq!(closed["ok"], true);
    let mut owner = json!({"operation":"meshSessionAdmit", "relayAllowlist":[],
        "mesh":{"deviceSeed":"b".repeat(64), "sessionId":"c".repeat(64),
            "apiOrigin":"https://accounts.example", "serverAddress":{
                "endpoint_id":vec![1u8;32], "server_certificate_sha256":vec![2u8;32],
                "service":"bluefin/connect/1", "relay_urls":[],
                "direct_addresses":["127.0.0.1:1"]}}});
    let admitted = crate::envelope(&serde_json::to_vec(&owner).unwrap());
    assert_eq!(
        admitted["ok"], true,
        "local owner admission must not wait behind remote capacity"
    );
    assert_eq!(admitted["value"]["owner"].as_str().unwrap().len(), 64);
    owner["operation"] = json!("meshSessionOwner");
    assert_eq!(
        crate::envelope(&serde_json::to_vec(&owner).unwrap())["value"],
        admitted["value"]
    );
    assert_eq!(
        crate::envelope(br#"{"operation":"meshCloseResources"}"#)["ok"],
        true
    );
    assert_eq!(
        crate::envelope(&serde_json::to_vec(&owner).unwrap())["ok"],
        false
    );
    for operation in [
        "meshWarmConnection",
        "meshRevoke",
        "meshBegin",
        "meshDeviceEnroll",
        "meshDeviceEnrollResolve",
        "meshApprovalReturnPrepare",
        "meshApprovalReturnListen",
        "meshApprovalReturnDeliver",
        "meshApprovalReturnPersisted",
    ] {
        let request = serde_json::to_vec(&json!({"operation":operation})).unwrap();
        assert_eq!(
            crate::envelope(&request)["error"],
            "Client busy",
            "local lifecycle exemption must not grant remote request admission"
        );
    }
    let cancellation = crate::envelope(br#"{"operation":"meshApprovalReturnCancel"}"#);
    assert_eq!(
        cancellation["ok"], false,
        "Invalid cleanup still fails validation"
    );
    assert_ne!(
        cancellation["error"], "Client busy",
        "Local cancellation cannot wait behind remote admission"
    );
    super::close_resources().unwrap();
}

#[test]
fn apple_media_fetch_uses_shared_pq_proxy_and_owned_tunnel_cleanup() {
    let _ffi = crate::tests::FFI_TEST_LOCK.lock().unwrap();
    crate::mesh_connection::close_resources().unwrap();
    use bluefin_mesh_connect::native::{DeviceIdentity, PqcEndpoint};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let runtime = super::runtime().unwrap();
    runtime.block_on(async {
        let endpoint = PqcEndpoint::server(
            &DeviceIdentity::from_seed([91; 32]).unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            "bluefin/connect/1",
        )
        .await
        .unwrap();
        let address = endpoint.server_address().unwrap();
        let accepting = endpoint.clone();
        let (delivered, delivery) = tokio::sync::oneshot::channel();
        let incoming = tokio::spawn(async move {
            let pending = accepting.incoming().await.unwrap();
            let mut channel = pending.authenticate().await.unwrap();
            let request: serde_json::Value = channel.receive().await.unwrap();
            assert_eq!(request["body"]["type"], "media");
            assert_eq!(request["body"]["session_id"], "6".repeat(64));
            assert_eq!(request["body"]["binding"], json!(channel.binding()));
            assert_eq!(request["body"]["request"]["path"], "/Items/apple/Download");
            channel
                .send(&json!({"version":1,"body":{"type":"response_head",
                "status":200,"headers":[["content-type","application/octet-stream"]]}}))
                .await
                .unwrap();
            channel
                .send(&json!({"version":1,"body":{"type":"response_chunk",
                "bytes":b"shared-pq-media".to_vec()}}))
                .await
                .unwrap();
            channel
                .send(&json!({"version":1,"body":{"type":"response_end"}}))
                .await
                .unwrap();
            let _ = delivery.await;
            channel.close().await;
        });
        let mut fields = json!({
            "deviceId":"apple-adapter-fixture", "userId":"fixture-user", "relayAllowlist":[],
            "mesh":{
                "deviceSeed":super::hex(&[92;32]), "serverAddress":address,
                "sessionId":"6".repeat(64), "apiOrigin":"https://accounts.example"
            }
        });
        let (url, tunnel) = tokio::task::spawn_blocking(move || {
            fields["operation"] = json!("meshSessionAdmit");
            fields["meshOwner"] = crate::call(&fields).unwrap()["owner"].clone();
            let api = crate::Api::new(&fields).unwrap();
            api.media_fetch(api.url(&["Items", "apple", "Download"]).unwrap())
                .unwrap()
        })
        .await
        .unwrap();
        assert!(tunnel.is_some());
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        let port = url.port().unwrap();
        let mut local = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        local
            .write_all(
                format!(
                    "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n",
                    url.path()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut bytes = Vec::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            local.read_to_end(&mut bytes),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(bytes.starts_with(b"HTTP/1.1 200"));
        assert!(bytes.ends_with(b"shared-pq-media"));
        tokio::task::spawn_blocking(move || drop(tunnel))
            .await
            .unwrap();
        assert!(tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_err());
        let _ = delivered.send(());
        incoming.await.unwrap();
        endpoint.close().await;
    });
    crate::mesh_connection::close_resources().unwrap();
}

#[test]
fn captured_apple_api_and_deferred_ffi_mutations_stay_retired_after_local_signout() {
    use bluefin_mesh_connect::native::{DeviceIdentity, PqcEndpoint};
    use std::sync::{Arc, Mutex};
    let _ffi = crate::tests::FFI_TEST_LOCK.lock().unwrap();
    let runtime = super::runtime().unwrap();
    crate::mesh_connection::close_resources().unwrap();
    let endpoint = runtime
        .block_on(PqcEndpoint::server(
            &DeviceIdentity::from_seed([93; 32]).unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            "bluefin/connect/1",
        ))
        .unwrap();
    let observed = Arc::new(Mutex::new(Vec::new()));
    let accepting = endpoint.clone();
    let evidence = observed.clone();
    let incoming = runtime.spawn(async move {
        while let Ok(pending) = accepting.incoming().await {
            let evidence = evidence.clone();
            tokio::spawn(async move {
                let mut channel = pending.authenticate().await.unwrap();
                while let Ok(request) = channel.receive::<serde_json::Value>().await {
                    assert_eq!(request["version"], 1);
                    assert_eq!(request["body"]["type"], "control");
                    assert_eq!(request["body"]["session_id"], "7".repeat(64));
                    assert_eq!(request["body"]["binding"], json!(channel.binding()));
                    evidence
                        .lock()
                        .unwrap()
                        .push(request["body"]["request"].clone());
                    channel
                        .send(&json!({"version":1,"body":{"type":"response_head",
                        "status":200,"headers":[["content-type","application/json"]]}}))
                        .await
                        .unwrap();
                    channel
                        .send(&json!({"version":1,"body":{"type":"response_chunk",
                        "bytes":serde_json::to_vec(&json!({"Items":[],"ok":true})).unwrap()}}))
                        .await
                        .unwrap();
                    channel
                        .send(&json!({"version":1,"body":{"type":"response_end"}}))
                        .await
                        .unwrap();
                }
            });
        }
    });
    let mut fields = json!({"operation":"meshSessionAdmit", "relayAllowlist":[],
        "server":"https://accounts.example", "userId":"fixture-user", "deviceId":"fixture-device",
        "mesh":{"deviceSeed":super::hex(&[94;32]), "sessionId":"7".repeat(64),
            "apiOrigin":"https://accounts.example", "serverAddress":endpoint.server_address().unwrap()}});
    let admission = crate::envelope(&serde_json::to_vec(&fields).unwrap());
    assert_eq!(admission["ok"], true);
    fields["operation"] = json!("meshSessionOwner");
    let captured = crate::envelope(&serde_json::to_vec(&fields).unwrap());
    assert_eq!(captured["value"], admission["value"]);
    fields["meshOwner"] = captured["value"]["owner"].clone();
    fields["operation"] = json!("favorite");
    fields["favorite"] = json!(true);
    fields["itemId"] = json!("fixture-item");
    let deferred = serde_json::to_vec(&fields).unwrap();
    let api = crate::Api::new(&fields).unwrap();
    assert_eq!(
        api.get(&["Items"], vec![("limit", "1".into())]).unwrap()["ok"],
        true
    );
    assert_eq!(observed.lock().unwrap().len(), 1);

    // This is the same local operation used by LibraryStore retirement. The
    // credential bytes and already-created Api both predate this close.
    let retired = crate::envelope(br#"{"operation":"meshLocalSignOut","server":"https://accounts.example","userId":"fixture-user"}"#);
    assert_eq!(retired["ok"], true);
    let stale = crate::envelope(&deferred);
    assert_eq!(stale["ok"], false);
    assert!(stale["error"]
        .as_str()
        .unwrap()
        .contains("closed app session"));
    assert!(crate::Api::new(&fields).is_err());
    assert!(api
        .get(&["Items"], vec![])
        .unwrap_err()
        .contains("closed app session"));
    assert!(api
        .request(
            crate::Method::POST,
            &["Users", "fixture-user", "FavoriteItems", "fixture-item"],
            vec![],
            None,
            true
        )
        .is_err());
    let preferences = api.url(&["sports", "api", "v1", "preferences"]).unwrap();
    assert!(api
        .mesh
        .as_ref()
        .unwrap()
        .request_with_headers(
            "sportsPreferences",
            "GET",
            &preferences,
            None,
            vec![("If-None-Match".into(), "fixture-etag".into())]
        )
        .is_err());
    assert!(api
        .media_fetch(api.url(&["Items", "fixture-item", "Download"]).unwrap())
        .is_err());
    for operation in [
        "meshSessionOwner",
        "meshSessionAdmit",
        "meshWarmConnection",
        "meshImage",
    ] {
        let mut stale = fields.clone();
        stale["operation"] = json!(operation);
        stale["resource"] = json!("https://accounts.example/Items/fixture-item/Images/Primary");
        assert_eq!(
            crate::envelope(&serde_json::to_vec(&stale).unwrap())["ok"],
            false,
            "{operation}"
        );
    }
    assert_eq!(
        observed.lock().unwrap().len(),
        1,
        "retired work cannot reopen a control, artwork, health or media channel"
    );
    assert_eq!(observed.lock().unwrap()[0]["method"], "GET");
    assert_eq!(observed.lock().unwrap()[0]["path"], "/Items?limit=1");
    incoming.abort();
    runtime.block_on(endpoint.close());
    crate::mesh_connection::close_resources().unwrap();
}

#[test]
fn device_enrollment_rejection_requires_the_exact_saved_operation_and_key() {
    use bluefin_mesh_connect::native::DeviceIdentity;
    use bluefin_mesh_connect::protocol::Request;
    use bluefin_mesh_connect::{ConnectInvite, InviteIntent};
    use sha2::{Digest, Sha256};
    let _ffi = crate::tests::FFI_TEST_LOCK.lock().unwrap();
    let device = DeviceIdentity::from_seed([73; 32]).unwrap();
    let invitation = ConnectInvite {
        authority_id: [1; 32],
        authority_generation: 1,
        authority_epoch: [2; 32],
        endpoint_id: [3; 32],
        server_certificate_sha256: [4; 32],
        invitation_id: [5; 32],
        secret: [6; 32],
        expires_at_unix_ms: 1,
        service: "bluefin/connect/1".into(),
        intent: InviteIntent::DeviceConnect,
        account_hint: Some([7; 32]),
        relay_urls: vec![],
        direct_addresses: vec!["127.0.0.1:1".parse().unwrap()],
    };
    let request = Request::DeviceEnroll {
        request_id: [8; 32],
        invitation: invitation.clone(),
        device_label: "Bluefin test device".into(),
    };
    let fingerprint: [u8; 32] = Sha256::digest(device.public_key()).into();
    let rejection = json!({"kind":"device_enroll_rejected",
        "requestId":super::hex(&request.request_id()),
        "requestHash":super::hex(&request.fingerprint().unwrap()),
        "invitationId":super::hex(&invitation.invitation_id),
        "deviceFingerprint":super::hex(&fingerprint)});
    let input = json!({"operation":"meshDeviceEnrollRejectionValidate",
        "deviceSeed":super::hex(&[73;32]), "code":invitation.to_code().unwrap(),
        "requestId":super::hex(&request.request_id()), "deviceLabel":"Bluefin test device",
        "rejection":rejection});
    let output = crate::envelope(&serde_json::to_vec(&input).unwrap());
    assert_eq!(output["ok"], true);
    assert_eq!(output["value"], rejection);
    for field in [
        "requestId",
        "requestHash",
        "invitationId",
        "deviceFingerprint",
    ] {
        let mut changed = input.clone();
        changed["rejection"][field] = json!("9".repeat(64));
        assert_eq!(
            crate::envelope(&serde_json::to_vec(&changed).unwrap())["ok"],
            false,
            "{field}"
        );
    }
    for (field, value) in [
        ("deviceSeed", json!(super::hex(&[74; 32]))),
        ("requestId", json!("9".repeat(64))),
        ("deviceLabel", json!("A different device")),
    ] {
        let mut changed = input.clone();
        changed[field] = value;
        assert_eq!(
            crate::envelope(&serde_json::to_vec(&changed).unwrap())["ok"],
            false,
            "{field}"
        );
    }
    let mut other_invitation = invitation;
    other_invitation.secret = [9; 32];
    let mut changed = input.clone();
    changed["code"] = json!(other_invitation.to_code().unwrap());
    assert_eq!(
        crate::envelope(&serde_json::to_vec(&changed).unwrap())["ok"],
        false
    );
    for invalid in [json!({"kind":"unavailable"}), json!({"kind":"used"}), {
        let mut extra = rejection.clone();
        extra["session"] = json!({"kind":"session"});
        extra
    }] {
        let mut changed = input.clone();
        changed["rejection"] = invalid;
        assert_eq!(
            crate::envelope(&serde_json::to_vec(&changed).unwrap())["ok"],
            false
        );
    }
}
