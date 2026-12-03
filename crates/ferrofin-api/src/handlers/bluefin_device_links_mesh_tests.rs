use super::*;
use base64_022::{Engine as _, engine::general_purpose::STANDARD};
use bluefin_mesh_connect::{
    device_link_journal::hex,
    native::mesh_gossip::{Change, Event},
};
use std::collections::BTreeSet;

async fn instance() -> Arc<Service> {
    let db = Database::connect_in_memory().await.unwrap();
    db.run_migrations().await.unwrap();
    Service::open(
        db,
        DeviceIdentity::generate().unwrap(),
        ([127, 0, 0, 1], 0).into(),
        vec![],
    )
    .await
    .unwrap()
}

async fn command(service: &Arc<Service>, command: Command) -> Snapshot {
    let mut owner = service.owner.lock().await;
    service.execute(&mut owner, command).await.unwrap();
    service.publish(&owner).unwrap()
}

async fn protocol(service: &Arc<Service>, command: ProtocolCommand) -> ProtocolView {
    command_snapshot(service, command).await.protocols
}

async fn command_snapshot(service: &Arc<Service>, command: ProtocolCommand) -> Snapshot {
    self::command(service, Command::Protocols { command }).await
}

async fn poll(service: &Arc<Service>) -> ProtocolView {
    let mut owner = service.owner.lock().await;
    service.poll_protocols(&mut owner).await;
    service.publish(&owner).unwrap().protocols
}

async fn wait_for(service: &Arc<Service>, ready: impl Fn(&ProtocolView) -> bool) -> ProtocolView {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let view = poll(service).await;
            if ready(&view) {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap()
}

#[test]
fn installation_commands_reject_credentials_duplicates_and_unrelated_fields() {
    for action in ["status", "close", "resume", "clearExpired", "cancelPending"] {
        assert!(
            serde_json::from_str::<Command>(&format!(
                r#"{{"action":"{action}","deviceSeed":"secret"}}"#
            ))
            .is_err()
        );
    }
    for source in [
        r#"{"action":"status","action":"close"}"#,
        r#"{"action":"protocols","command":{"action":"pause","deviceSeed":"secret"}}"#,
        r#"{"action":"protocols","command":{"action":"pause","action":"resume"}}"#,
        r#"{"action":"protocols","command":{"action":"import","label":"a","label":"b","data":"AQ=="}}"#,
        r#"{"action":"protocols","command":{"action":"refresh"},"account":"admin"}"#,
    ] {
        assert!(serde_json::from_str::<Command>(source).is_err(), "{source}");
    }
    assert!(
        serde_json::from_str::<Command>(r#"{"action":"protocols","command":{"action":"refresh"}}"#)
            .is_ok()
    );
}

#[tokio::test]
async fn nas_owner_controls_three_instances_with_targeted_grants_and_durable_scopes() {
    let a = instance().await;
    let b = instance().await;
    let c = instance().await;
    let nodes = [&a, &b, &c];
    for node in nodes {
        wait_for(node, |view| view.running).await;
    }
    // Fixture: these exact pins were durably confirmed. The separate installed
    // enrollment test exercises the actual three-instance confirmation flow.
    for node in nodes {
        let mut owner = node.owner.lock().await;
        let mut next = owner.profile.clone();
        for other in nodes
            .into_iter()
            .filter(|other| other.endpoint != node.endpoint)
        {
            let address = other
                .current_view()
                .unwrap()
                .protocols
                .status
                .unwrap()
                .gossip_address;
            let pin = Peer {
                endpoint_id: address.endpoint_id,
                certificate_sha256: address.server_certificate_sha256,
            };
            next.remember(pin).unwrap();
            next.remember_route(pin, address.relay_urls, address.direct_addresses)
                .unwrap();
        }
        node.save(&mut owner, next).await.unwrap();
        node.poll_protocols(&mut owner).await;
        node.publish(&owner).unwrap();
    }
    let scope = protocol(
        &a,
        ProtocolCommand::GroupCreate {
            label: "Selected household".into(),
            peers: vec![hex(&b.endpoint), hex(&c.endpoint)],
        },
    )
    .await
    .groups
    .remove(0);
    for node in [&b, &c] {
        protocol(
            node,
            ProtocolCommand::GroupJoin {
                label: "Selected household".into(),
                code: scope.code.clone(),
                peers: vec![hex(&a.endpoint)],
            },
        )
        .await;
    }
    let mut neighbors = BTreeSet::new();
    for node in nodes {
        for event in node.current_view().unwrap().protocols.events {
            if let Event::NeighborUp { peer, .. } = event.event {
                neighbors.insert((node.endpoint, peer));
            }
        }
    }
    tokio::time::timeout(Duration::from_secs(10), async {
        while neighbors.len() < 4 {
            for node in nodes {
                for event in poll(node).await.events {
                    if let Event::NeighborUp { peer, .. } = event.event {
                        neighbors.insert((node.endpoint, peer));
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    protocol(
        &a,
        ProtocolCommand::Notify {
            topic: scope.topic.clone(),
            change: Change::Catalog,
        },
    )
    .await;
    let mut noticed = BTreeSet::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        while noticed.len() < 2 {
            for node in [&b,&c] {
                if poll(node).await.events.iter().any(|event| matches!(event.event, Event::Notice {notice,..} if notice.change == Change::Catalog)) {
                    noticed.insert(node.endpoint);
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    let bytes = vec![0x6d; 32 * 1024];
    let imported = protocol(
        &a,
        ProtocolCommand::Import {
            label: "Owned sample".into(),
            data: STANDARD.encode(&bytes),
        },
    )
    .await;
    let hash = imported.imports[0].hash.clone();
    for recipient in [&b, &c] {
        protocol(
            &a,
            ProtocolCommand::Share {
                hash: hash.clone(),
                peer: hex(&recipient.endpoint),
            },
        )
        .await;
    }
    let shares = a.current_view().unwrap().protocols.shares;
    let b_share = shares
        .iter()
        .find(|share| share.peer == hex(&b.endpoint))
        .unwrap();
    let c_share = shares
        .iter()
        .find(|share| share.peer == hex(&c.endpoint))
        .unwrap();
    for (recipient, share) in [(&b, b_share), (&c, c_share)] {
        protocol(
            recipient,
            ProtocolCommand::Receive {
                code: share.code.clone(),
            },
        )
        .await;
    }
    for recipient in [&b, &c] {
        let received = wait_for(recipient, |view| !view.receiving)
            .await
            .received
            .unwrap();
        assert_eq!(STANDARD.decode(received.data).unwrap(), bytes);
    }
    protocol(
        &a,
        ProtocolCommand::Revoke {
            grant: b_share.grant.clone(),
        },
    )
    .await;
    for recipient in [&b, &c] {
        protocol(recipient, ProtocolCommand::ClearReceived).await;
        // Revocation cannot erase bytes already delivered. Retire the
        // transient recipient cache so this asserts a fresh source request.
        protocol(recipient, ProtocolCommand::Pause).await;
        protocol(recipient, ProtocolCommand::Resume).await;
        wait_for(recipient, |view| view.running).await;
    }
    protocol(
        &b,
        ProtocolCommand::Receive {
            code: b_share.code.clone(),
        },
    )
    .await;
    let denied = wait_for(&b, |view| !view.receiving).await;
    assert!(denied.received.is_none());
    assert!(!denied.error.is_empty());
    protocol(
        &c,
        ProtocolCommand::Receive {
            code: c_share.code.clone(),
        },
    )
    .await;
    assert_eq!(
        wait_for(&c, |view| !view.receiving)
            .await
            .received
            .unwrap()
            .bytes,
        bytes.len()
    );
    let remaining = command(
        &a,
        Command::Remove {
            endpoint: b.endpoint,
        },
    )
    .await;
    assert_eq!(remaining.peers.len(), 1);
    assert_eq!(remaining.peers[0].endpoint_id, c.endpoint);
    assert_eq!(remaining.protocols.groups[0].peers, vec![hex(&c.endpoint)]);
    assert_eq!(remaining.protocols.shares.len(), 1);
    protocol(&a, ProtocolCommand::Pause).await;
    for node in nodes {
        node.owner.lock().await.protocols.shutdown().await;
    }
    let restarted = Service::open(a.db.clone(), a.identity.clone(), a.bind, vec![])
        .await
        .unwrap();
    let mut owner = restarted.owner.lock().await;
    restarted.poll_protocols(&mut owner).await;
    assert!(owner.profile.mesh_paused);
    assert_eq!(owner.profile.notification_groups[0].peers, vec![c.endpoint]);
    assert_eq!(owner.profile.peer_routes.len(), 1);
    assert_eq!(owner.profile.peer_routes[0].peer.endpoint_id, c.endpoint);
    assert!(
        owner.protocols.snapshot().shares.is_empty(),
        "transient grants are not silently recreated"
    );
}

#[tokio::test]
async fn offline_pairing_attempt_does_not_hold_protocol_controls() {
    let installed = instance().await;
    let issuer = DeviceIdentity::generate().unwrap();
    let host =
        DeviceLinkHost::issue_with_lifetime(&issuer, ([127, 0, 0, 1], 0).into(), vec![], 300)
            .await
            .unwrap();
    let code = host.invitation().to_code().unwrap();
    host.retire().await;
    command(&installed, Command::Claim { code }).await;
    {
        let mut owner = installed.owner.lock().await;
        installed.advance(&mut owner).await.unwrap();
        assert!(owner.attempt.is_some());
    }
    let paused = tokio::time::timeout(
        Duration::from_millis(500),
        operate(
            installed.clone(),
            Command::Protocols {
                command: ProtocolCommand::Pause,
            },
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(paused.protocols.paused);
    assert_eq!(paused.pending_phase, Some(Phase::Preparing));
    assert!(paused.can_cancel_pending);
    command(&installed, Command::CancelPending).await;
    let owner = installed.owner.lock().await;
    assert!(owner.profile.pending.is_none());
    assert!(owner.attempt.is_none());
}
