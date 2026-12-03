//! Exercise the real Unix credential gate and bounded command reader.
use super::*;
use bluefin_mesh_connect::native::DeviceIdentity;
use ferrofin_db::Database;

async fn service() -> Arc<Service> {
    let db = Database::connect_in_memory().await.unwrap();
    db.run_migrations().await.unwrap();
    Service::open(
        db,
        DeviceIdentity::from_seed([93; 32]).unwrap(),
        ([127, 0, 0, 1], 0).into(),
        vec![],
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn local_control_requires_a_private_owned_socket_and_preserves_occupied_paths() {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = root.path().join("device.sock");
    fs::write(&path, b"existing owner data").unwrap();
    assert!(LocalControl::bind(&path, None).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"existing owner data");
    fs::remove_file(&path).unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o770)).unwrap();
    assert!(LocalControl::bind(&path, None).is_err());
    assert!(!path.exists());
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let control = LocalControl::bind(&path, None).unwrap();
    assert_eq!(fs::symlink_metadata(&path).unwrap().mode() & 0o777, 0o600);
    assert_eq!(
        fs::symlink_metadata(&path).unwrap().uid(),
        fs::symlink_metadata(root.path()).unwrap().uid()
    );
    assert!(LocalControl::bind(&path, None).is_err());
    assert!(
        path.exists(),
        "a competing bind must not remove the active socket"
    );
    drop(control);
    assert!(!path.exists());
}

#[tokio::test]
async fn local_commands_check_kernel_peer_uid_and_reject_oversized_input() {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let mut control = LocalControl::bind(&root.path().join("device.sock"), None).unwrap();
    let service = service().await;
    let state = crate::test_support::fake_state();
    let (client, server) = UnixStream::pair().unwrap();
    let actual_uid = server.peer_cred().unwrap().uid();
    // The descriptor supplies the actual kernel credential. An expected owner
    // other than that credential must be rejected before parsing or dispatch.
    control.owner = actual_uid.checked_add(1).unwrap();
    let rejected = control.handle(&service, &state, server).await.unwrap_err();
    assert_eq!(rejected.kind(), ErrorKind::PermissionDenied);
    drop(client);

    control.owner = actual_uid;
    let (mut client, server) = UnixStream::pair().unwrap();
    client
        .write_all(&vec![b' '; MAX_COMMAND_BYTES as usize + 1])
        .await
        .unwrap();
    client.shutdown().await.unwrap();
    let rejected = control.handle(&service, &state, server).await.unwrap_err();
    assert_eq!(rejected.kind(), ErrorKind::PermissionDenied);

    let (mut client, server) = UnixStream::pair().unwrap();
    client.write_all(br#"{"action":"status"}"#).await.unwrap();
    client.shutdown().await.unwrap();
    control.handle(&service, &state, server).await.unwrap();
    let mut reply = Vec::new();
    client.read_to_end(&mut reply).await.unwrap();
    let view: serde_json::Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!(view["state"], "unlinked");
    assert!(view["peers"].as_array().unwrap().is_empty());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM BluefinMeshSessions")
            .fetch_one(service.db.pool())
            .await
            .unwrap(),
        0
    );
}
