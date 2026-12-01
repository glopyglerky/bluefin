use super::*;

fn account() -> Value {
    json!({"clientPlatform":"android","server":"https://accounts.example","userId":"owner-a","deviceId":"device-a",
        "relayAllowlist":["https://use1-1.relay.n0.iroh.link./"],
        "mesh":{"deviceSeed":"1".repeat(64),"sessionId":"a".repeat(64),"apiOrigin":"https://accounts.example",
            "serverAddress":{"endpoint_id":vec![1u8;32],"server_certificate_sha256":vec![2u8;32],"service":"bluefin/connect/1",
                "relay_urls":["https://use1-1.relay.n0.iroh.link./"],"direct_addresses":[]}}})
}

#[test]
fn tokenless_mesh_resource_owner_is_bound_to_device_account_session_and_pin() {
    let original = account();
    let expected = owner(&original).unwrap();
    assert!(expected.starts_with("mesh\0"));
    for field in ["userId", "deviceId"] {
        let mut changed = original.clone();
        changed[field] = json!("other-owner");
        assert_ne!(owner(&changed).unwrap(), expected);
    }
    for field in ["deviceSeed", "sessionId"] {
        let mut changed = original.clone();
        changed["mesh"][field] = json!("b".repeat(64));
        assert_ne!(owner(&changed).unwrap(), expected);
    }
    let mut changed = original.clone();
    changed["mesh"]["apiOrigin"] = json!("https://other.example");
    assert_ne!(owner(&changed).unwrap(), expected);
    for field in ["endpoint_id", "server_certificate_sha256"] {
        let mut changed = original.clone();
        changed["mesh"]["serverAddress"][field] = json!(vec![3u8; 32]);
        assert_ne!(owner(&changed).unwrap(), expected);
    }
}

#[test]
fn mesh_cleanup_capture_keeps_protected_transport_and_approved_relays_without_a_token() {
    let original = account();
    let receipt =
        json!({"playSessionId":"play-a","playMethod":"Transcode","liveStreamId":"live-a"});
    let captured = cleanup(&original, &receipt).unwrap();
    assert!(captured.get("token").is_none());
    assert_eq!(captured["mesh"], original["mesh"]);
    assert_eq!(captured["relayAllowlist"], original["relayAllowlist"]);
    assert_eq!(owner(&captured).unwrap(), owner(&original).unwrap());
    assert!(captured.get("meshOwner").is_none());
    assert!(
        Api::new(&captured).is_err(),
        "a durable cleanup receipt is not account admission"
    );
    assert!(Api::for_playback_cleanup(&captured)
        .unwrap()
        .auth(true)
        .is_ok());
}
