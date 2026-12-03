//! Real installed-process peer enrollment, with library authority kept separate.
use super::*;
use bluefin_mesh_connect::{
    device_link::{ClaimAction, ClaimState, Peer, SERVICE},
    native::device_link::claim,
};

pub(super) async fn pair_receiver(
    invitation: &ConnectInvite,
    device: &DeviceIdentity,
    request: [u8; 16],
) {
    let exchange = |action| {
        claim(
            invitation,
            device,
            RelayPolicy::direct_only(),
            request,
            action,
        )
    };
    let (prepared, peer) = exchange(ClaimAction::Prepare).await.unwrap();
    assert_eq!(prepared, ClaimState::Prepared);
    assert_eq!(peer.endpoint_id, invitation.endpoint_id);
    assert_eq!(
        peer.certificate_sha256,
        invitation.server_certificate_sha256
    );
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let (state, returned) = exchange(ClaimAction::Confirm).await.unwrap();
            assert_eq!(returned, peer);
            if state == ClaimState::Confirmed {
                break;
            }
            assert_eq!(state, ClaimState::Pending);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the installed issuer must persist the peer before confirming");
    let (acknowledged, returned) = exchange(ClaimAction::Acknowledge).await.unwrap();
    assert_eq!(acknowledged, ClaimState::Confirmed);
    assert_eq!(returned, peer);
}

async fn installed_peers(client: &Client, base: &str, admin: &str, count: usize) -> Vec<Peer> {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let view = expect_http(
                client,
                base,
                "GET",
                "/Bluefin/Connect/Devices",
                admin,
                Value::Null,
                200,
            )
            .await;
            let peers: Vec<Peer> = serde_json::from_value(view["peers"].clone()).unwrap();
            if view["state"] == "linked" && peers.len() == count {
                return peers;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the installed peer owner must settle its acknowledged link")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an admitted Forge job with an exact candidate executable and SHA-256"]
async fn actual_binary_standalone_pairing_preserves_library_identity_and_requires_admin() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let client = process_client();
    let mut process = Process::start(root, &[]).await;
    let base = process.base.clone();
    for (method, path, body) in [
        ("GET", "/Bluefin/Connect/Devices", Value::Null),
        (
            "POST",
            "/Bluefin/Connect/Devices",
            json!({"action":"issue"}),
        ),
        ("GET", "/Bluefin/Connect/Devices/Code.png", Value::Null),
    ] {
        expect_http(&client, &base, method, path, "", body, 401).await;
    }
    let authentication = authenticate_admin(&client, &base).await;
    let admin = authentication["AccessToken"].as_str().unwrap();
    let user = authentication["User"]["Id"].as_str().unwrap();
    let context = HttpContext {
        root,
        client: &client,
        base: &base,
        admin,
    };
    let original_key = std::fs::read(root.join("identity/key")).unwrap();
    let original_hash = Sha256::digest(&original_key);
    let library_before = issue(&client, &base, admin, "login", Some(user)).await;
    assert_eq!(library_before.service, "bluefin/connect/1");
    let root_identity = DeviceIdentity::from_seed(original_key.try_into().unwrap()).unwrap();
    let peer_identity = root_identity.standalone_peer_identity().unwrap();
    assert_ne!(
        root_identity.listener_endpoint_id().unwrap(),
        peer_identity.listener_endpoint_id().unwrap()
    );
    assert_ne!(
        root_identity.certificate_sha256(),
        peer_identity.certificate_sha256()
    );

    let mut expected = Vec::new();
    for (seed, request) in [(81, [81; 16]), (82, [82; 16])] {
        let receiver = DeviceIdentity::from_seed([seed; 32]).unwrap();
        let view = expect_http(
            &client,
            &base,
            "POST",
            "/Bluefin/Connect/Devices",
            admin,
            json!({"action":"issue","lifetimeSeconds":300}),
            200,
        )
        .await;
        let invitation = ConnectInvite::parse(view["code"].as_str().unwrap()).unwrap();
        assert_eq!(invitation.service, SERVICE);
        assert!(invitation.account_hint.is_none());
        assert_eq!(invitation.authority_id, invitation.endpoint_id);
        assert_eq!(
            invitation.endpoint_id,
            peer_identity.listener_endpoint_id().unwrap()
        );
        assert_eq!(
            invitation.server_certificate_sha256,
            peer_identity.certificate_sha256()
        );
        pair_receiver(&invitation, &receiver, request).await;
        expected.push(Peer {
            endpoint_id: receiver.listener_endpoint_id().unwrap(),
            certificate_sha256: receiver.certificate_sha256(),
        });
        assert_eq!(
            installed_peers(&client, &base, admin, expected.len()).await,
            expected
        );
    }

    // Trust between installations is not a library/account grant.
    let mut db = read_database(root).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM BluefinMeshSessions")
            .fetch_one(&mut db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM BluefinDeviceLinkState")
            .fetch_one(&mut db)
            .await
            .unwrap(),
        1
    );
    db.close().await.unwrap();

    restart_process(&context, &mut process).await;
    assert_eq!(
        installed_peers(&client, &base, admin, expected.len()).await,
        expected
    );
    let library_after = issue(&client, &base, admin, "login", Some(user)).await;
    assert_eq!(library_after.endpoint_id, library_before.endpoint_id);
    assert_eq!(
        library_after.server_certificate_sha256,
        library_before.server_certificate_sha256
    );
    assert_eq!(library_after.authority_id, library_before.authority_id);
    assert_eq!(
        library_after.authority_generation,
        library_before.authority_generation
    );
    assert_eq!(
        Sha256::digest(std::fs::read(root.join("identity/key")).unwrap()),
        original_hash
    );
    expect_http(
        &client,
        &base,
        "POST",
        "/Bluefin/Connect/Devices",
        admin,
        json!({"action":"remove","endpoint":expected[0].endpoint_id}),
        200,
    )
    .await;
    assert_eq!(
        installed_peers(&client, &base, admin, 1).await,
        expected[1..]
    );
    process.stop_after_lifetimes(&client, admin, 2).await;
    eprintln!(
        "actual-binary standalone Connect passed: admin controls enforced; two native PQ peers; \
         durable restart; separate derived peer identity; existing library identity/authority \
         preserved; peer links did not create any library account grant"
    );
}
