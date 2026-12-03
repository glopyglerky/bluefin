#![cfg(all(feature = "mesh-protocols", not(target_arch = "wasm32")))]

use mesh_connect::{
    device_link::Peer,
    discovery::Advertisement,
    native::{
        DeviceIdentity,
        mesh_runtime::{MeshRuntime, PeerRoute},
    },
};
use std::{
    net::UdpSocket,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn pin(identity: &DeviceIdentity) -> PeerRoute {
    PeerRoute {
        peer: Peer {
            endpoint_id: identity.listener_endpoint_id().unwrap(),
            certificate_sha256: identity.certificate_sha256(),
        },
        relay_urls: vec![],
        direct_addresses: vec![],
    }
}

/// This is deliberately a native-host gate. The production discovery codec
/// rejects loopback, and a netlink-restricted container cannot qualify LAN I/O.
#[tokio::test]
#[ignore = "requires real native interface enumeration and LAN addresses"]
async fn paired_device_recovers_after_port_change_without_implicit_sharing() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let owner = DeviceIdentity::generate().unwrap();
        let remote = DeviceIdentity::generate().unwrap();
        let first = MeshRuntime::start(&owner, "0.0.0.0:0".parse().unwrap(), vec![])
            .await
            .unwrap();
        let second = MeshRuntime::start(&remote, "0.0.0.0:0".parse().unwrap(), vec![])
            .await
            .unwrap();
        first.set_peers(vec![pin(&remote)]).await.unwrap();
        second.set_peers(vec![pin(&owner)]).await.unwrap();

        let advertisement = second.device_announcement().unwrap();
        let verified = first.probe_discovered_peer(&advertisement).await.unwrap();
        assert_eq!(verified.peer, pin(&remote).peer);
        assert!(!verified.direct_addresses.is_empty());
        assert!(
            first.status().await.unwrap().peers[0]
                .route
                .direct_addresses
                .is_empty(),
            "probing must not mutate protected route intent"
        );
        first.set_peers(vec![verified.clone()]).await.unwrap();

        let mut forged = second.status().await.unwrap().gossip_address;
        forged.server_certificate_sha256 = [9; 32];
        assert!(
            first
                .probe_discovered_peer(&Advertisement::new("Wrong pin", &forged).unwrap())
                .await
                .is_err()
        );
        let mut forged = second.status().await.unwrap().gossip_address;
        let unused = UdpSocket::bind("0.0.0.0:0").unwrap();
        let unreachable_port = unused.local_addr().unwrap().port();
        for route in &mut forged.direct_addresses {
            route.set_port(unreachable_port);
        }
        assert!(
            first
                .probe_discovered_peer(&Advertisement::new("Unverified route", &forged).unwrap())
                .await
                .is_err(),
            "a cached old route cannot authenticate a different advertised IP path"
        );

        let old_port = advertisement.direct_addresses()[0].port();
        second.shutdown().await;
        let occupied = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Ok(socket) = UdpSocket::bind(("0.0.0.0", old_port)) {
                    break socket;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("retired endpoint must release its UDP port");
        let restarted = MeshRuntime::start(&remote, "0.0.0.0:0".parse().unwrap(), vec![])
            .await
            .unwrap();
        restarted.set_peers(vec![pin(&owner)]).await.unwrap();
        let current = restarted.device_announcement().unwrap();
        assert!(
            current
                .direct_addresses()
                .iter()
                .all(|route| route.port() != old_port)
        );
        let recovered = first.probe_discovered_peer(&current).await.unwrap();
        assert_eq!(recovered.peer, verified.peer);
        assert_ne!(recovered.direct_addresses, verified.direct_addresses);
        first.set_peers(vec![recovered]).await.unwrap();
        for node in [&first, &restarted] {
            let status = node.status().await.unwrap();
            assert!(status.topics.is_empty() && status.grants.is_empty());
            assert_eq!(status.owned_blobs, 0);
        }

        // Only a separate explicit grant enables bytes after route recovery.
        let hash = restarted
            .import_owned(b"route recovered".to_vec())
            .await
            .unwrap();
        let expires = (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis()
            + 60_000) as u64;
        let share = restarted
            .grant(owner.listener_endpoint_id().unwrap(), hash, expires, 1024)
            .await
            .unwrap();
        assert_eq!(
            first.fetch_range(&share, 0).await.unwrap(),
            b"route recovered"
        );
        first
            .revoke_peer(remote.listener_endpoint_id().unwrap())
            .await
            .unwrap();
        assert!(first.probe_discovered_peer(&current).await.is_err());
        assert!(first.status().await.unwrap().peers.is_empty());
        first.shutdown().await;
        restarted.shutdown().await;
        drop(occupied);
    })
    .await
    .expect("native LAN route recovery must be bounded");
}
