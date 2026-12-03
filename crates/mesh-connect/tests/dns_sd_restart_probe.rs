#![cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]

use mesh_connect::{
    device_link::Peer,
    discovery::Advertisement,
    native::{
        DeviceIdentity,
        mesh_lan::{LanDiscovery, local_interface_routes},
        mesh_runtime::{MeshRuntime, PeerRoute},
    },
};
use std::{net::UdpSocket, time::Duration};
use tokio::time::{sleep, timeout};

async fn local_advertisement(runtime: &MeshRuntime) -> (Peer, Advertisement) {
    let mut address = runtime.status().await.unwrap().gossip_address;
    address.direct_addresses = local_interface_routes(&address.direct_addresses);
    assert!(
        !address.direct_addresses.is_empty(),
        "a LAN interface is required"
    );
    let peer = Peer {
        endpoint_id: address.endpoint_id,
        certificate_sha256: address.server_certificate_sha256,
    };
    let announcement = Advertisement::new("Bluefin DNS-SD test fixture", &address).unwrap();
    (peer, announcement)
}

fn pinned_peer(peer: Peer) -> PeerRoute {
    PeerRoute {
        peer,
        relay_urls: Vec::new(),
        direct_addresses: Vec::new(),
    }
}

async fn browse_port(browser: &mut LanDiscovery, port: u16) -> Advertisement {
    timeout(Duration::from_secs(20), async {
        loop {
            if let Some(candidate) = browser.next_candidate()
                && candidate
                    .direct_addresses()
                    .iter()
                    .any(|address| address.port() == port)
            {
                return candidate;
            }
            sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("DNS-SD must resolve the currently advertised UDP port")
}

#[tokio::test]
#[ignore = "requires a native LAN interface and multicast delivery"]
async fn live_dns_sd_browse_recovers_after_the_peer_restarts() {
    let owner = DeviceIdentity::generate().unwrap();
    let peer_identity = DeviceIdentity::generate().unwrap();
    let bind = "0.0.0.0:0".parse().unwrap();
    let client = MeshRuntime::start(&owner, bind, vec![]).await.unwrap();
    let first = MeshRuntime::start(&peer_identity, bind, vec![])
        .await
        .unwrap();
    let (client_pin, client_advertisement) = local_advertisement(&client).await;
    let (peer_pin, first_advertisement) = local_advertisement(&first).await;
    client.set_peers(vec![pinned_peer(peer_pin)]).await.unwrap();
    first
        .set_peers(vec![pinned_peer(client_pin)])
        .await
        .unwrap();

    let mut browser = LanDiscovery::start(&client_advertisement, &[peer_pin]).unwrap();
    let publisher = LanDiscovery::start(&first_advertisement, &[client_pin]).unwrap();
    let previous_port = first_advertisement.direct_addresses()[0].port();
    let found = browse_port(&mut browser, previous_port).await;
    let saved = client.probe_discovered_peer(&found).await.unwrap();
    assert_eq!(saved.peer, peer_pin);
    client.set_peers(vec![saved.clone()]).await.unwrap();

    publisher.close().await.unwrap();
    first.shutdown().await;
    let occupied = timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(socket) = UdpSocket::bind(("0.0.0.0", previous_port)) {
                break socket;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the retired peer must release its old port");

    let restarted = MeshRuntime::start(&peer_identity, bind, vec![])
        .await
        .unwrap();
    restarted
        .set_peers(vec![pinned_peer(client_pin)])
        .await
        .unwrap();
    let (restarted_pin, next_advertisement) = local_advertisement(&restarted).await;
    assert_eq!(restarted_pin, peer_pin);
    let new_port = next_advertisement.direct_addresses()[0].port();
    assert_ne!(new_port, previous_port);
    let publisher = LanDiscovery::start(&next_advertisement, &[client_pin]).unwrap();

    let found = browse_port(&mut browser, new_port).await;
    let verified = client.probe_discovered_peer(&found).await.unwrap();
    assert_eq!(verified.peer, peer_pin);
    assert!(
        verified
            .direct_addresses
            .iter()
            .any(|address| address.port() == new_port)
    );
    let state = client.status().await.unwrap();
    assert_eq!(
        state.peers[0].route.direct_addresses,
        saved.direct_addresses
    );
    assert!(state.grants.is_empty() && state.topics.is_empty());
    client.set_peers(vec![verified.clone()]).await.unwrap();
    assert_eq!(
        client.status().await.unwrap().peers[0]
            .route
            .direct_addresses,
        verified.direct_addresses
    );

    browser.close().await.unwrap();
    publisher.close().await.unwrap();
    restarted.shutdown().await;
    client.shutdown().await;
    drop(occupied);
}
