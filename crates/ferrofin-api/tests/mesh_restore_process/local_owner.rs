//! Native installation-owner authorization, exercised through the real process.
use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

async fn local_bytes(root: &Path, request: Value) -> Vec<u8> {
    tokio::time::timeout(Duration::from_secs(30), async {
        let mut stream = UnixStream::connect(root.join("local-owner/device.sock"))
            .await
            .unwrap();
        stream
            .write_all(&serde_json::to_vec(&request).unwrap())
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
        let mut response = Vec::new();
        stream
            .take(65_537)
            .read_to_end(&mut response)
            .await
            .unwrap();
        assert!(response.len() <= 65_536);
        response
    })
    .await
    .expect("local owner command must complete within its bound")
}

async fn local(root: &Path, request: Value) -> Value {
    serde_json::from_slice(&local_bytes(root, request).await).unwrap()
}

async fn counts(root: &Path) -> (i64, i64, i64) {
    let mut db = read_database(root).await;
    let result = sqlx::query_as(
        "SELECT (SELECT count(*) FROM Users),          (SELECT count(*) FROM BluefinMeshSessions),          (SELECT count(*) FROM BluefinMeshInvites)",
    ).fetch_one(&mut db).await.unwrap();
    db.close().await.unwrap();
    result
}

async fn share_denied(root: &Path, endpoint: [u8; 32]) {
    let response = local(root, json!({"action":"shareLibrary","endpoint":endpoint})).await;
    assert!(response["error"].is_string());
    assert!(response.get("code").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an admitted Forge job with an exact candidate executable and SHA-256"]
async fn actual_binary_local_owner_shares_only_selected_existing_library_with_linked_peer() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let client = process_client();
    let first = Process::start_with_local_owner(root, None).await;
    let authentication = authenticate_admin(&client, &first.base).await;
    let admin = authentication["AccessToken"].as_str().unwrap();
    let user = authentication["User"]["Id"].as_str().unwrap().to_owned();
    let selected = uuid::Uuid::parse_str(&user).unwrap();
    let initial = counts(root).await;
    assert_eq!(initial.1, 0);
    let socket = root.join("local-owner/device.sock");
    assert_eq!(
        std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(socket.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );

    // The authenticated local control performs a real PQ peer exchange.
    // Merely completing peer trust must not create a library invitation/session.
    let device = DeviceIdentity::from_seed([96; 32]).unwrap();
    let endpoint_id = device.listener_endpoint_id().unwrap();
    let issued = local(root, json!({"action":"issue","lifetimeSeconds":300})).await;
    let peer_invite = ConnectInvite::parse(issued["code"].as_str().unwrap()).unwrap();
    standalone_peer::pair_receiver(&peer_invite, &device, [96; 16]).await;
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let view = local(root, json!({"action":"status"})).await;
            if view["state"] == "linked" && view["peers"].as_array().unwrap().len() == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    share_denied(root, endpoint_id).await; // no selected account
    assert_eq!(counts(root).await, initial);
    first.stop_after_lifetimes(&client, admin, 1).await;

    // A syntactically valid but nonexistent configured account has no authority.
    let invalid = Process::start_with_local_owner(root, Some(uuid::Uuid::nil())).await;
    let authentication = authenticate_admin(&client, &invalid.base).await;
    let admin = authentication["AccessToken"].as_str().unwrap();
    share_denied(root, endpoint_id).await;
    assert_eq!(counts(root).await, initial);
    invalid.stop_after_lifetimes(&client, admin, 1).await;

    let mut process = Process::start_with_local_owner(root, Some(selected)).await;
    let base = process.base.clone();
    let authentication = authenticate_admin(&client, &base).await;
    let admin = authentication["AccessToken"].as_str().unwrap();
    let context = HttpContext {
        root,
        client: &client,
        base: &base,
        admin,
    };
    share_denied(root, [97; 32]).await; // no durable linked peer
    assert!(
        local_bytes(
            root,
            json!({
                "action":"shareLibrary","endpoint":endpoint_id,"accountId":uuid::Uuid::new_v4()
            })
        )
        .await
        .is_empty(),
        "the caller cannot select a different account"
    );
    assert_eq!(counts(root).await, initial);

    let account = expect_http(
        &client,
        &base,
        "GET",
        &format!("/Users/{user}"),
        admin,
        Value::Null,
        200,
    )
    .await;
    let original_policy = account["Policy"].clone();
    let mut disabled = original_policy.clone();
    disabled["EnableRemoteAccess"] = json!(false);
    expect_http(
        &client,
        &base,
        "POST",
        &format!("/Users/{user}/Policy"),
        admin,
        disabled,
        204,
    )
    .await;
    share_denied(root, endpoint_id).await;
    assert_eq!(counts(root).await, initial);
    expect_http(
        &client,
        &base,
        "POST",
        &format!("/Users/{user}/Policy"),
        admin,
        original_policy,
        204,
    )
    .await;

    let shared = local(
        root,
        json!({"action":"shareLibrary","endpoint":endpoint_id}),
    )
    .await;
    let invite = ConnectInvite::parse(shared["code"].as_str().unwrap()).unwrap();
    assert_eq!(invite.intent, InviteIntent::DeviceConnect);
    assert_eq!(invite.service, "bluefin/connect/1");
    assert!(invite.account_hint.is_some());
    assert_eq!(
        counts(root).await,
        (initial.0, 0, initial.2 + 1),
        "explicit issuance creates only a capability, not a principal or session"
    );

    // The ordinary single-use code is delivered only to this intended fixture
    // peer; it is not claimed to be cryptographically bound to the /2 endpoint.
    let endpoint = PqcEndpoint::client(&device).await.unwrap();
    let address = invite.server_address();
    let enroll = device_enroll(&invite, 96, "Local-owner receiver");
    let receipt = rpc(&endpoint, &address, &enroll).await;
    assert_eq!(receipt["body"]["type"], "finish_result");
    assert_eq!(receipt["body"]["session"]["kind"], "session");
    let session = receipt["body"]["session"]["id"].as_str().unwrap();
    assert_eq!(me(&endpoint, &address, session).await["Id"], user);
    assert_eq!(rpc(&endpoint, &address, &enroll).await, receipt);
    assert_rejected(
        &rpc(
            &endpoint,
            &address,
            &device_enroll(&invite, 97, "Changed request"),
        )
        .await,
    );
    assert_eq!(counts(root).await.0, initial.0);

    local(root, json!({"action":"remove","endpoint":endpoint_id})).await;
    share_denied(root, endpoint_id).await;
    restart_process(&context, &mut process).await;
    assert_eq!(me(&endpoint, &address, session).await["Id"], user);
    endpoint.close().await;
    process.stop_after_lifetimes(&client, admin, 2).await;
    eprintln!(
        "actual-binary local owner passed: private Unix control; no selected/invalid/remote-disabled account and unknown/removed peer rejected; no synthesized principal/session; explicit one-use native library enrollment; exact retry; restart"
    );
}
