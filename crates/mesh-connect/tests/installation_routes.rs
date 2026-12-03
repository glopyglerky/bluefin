#![cfg(all(feature = "native", not(target_arch = "wasm32")))]

use mesh_connect::{
    device_link::{ClaimAction, ClaimState, Peer},
    native::{
        DeviceIdentity, PqcEndpoint, RelayPolicy,
        device_link::{DeviceLinkHost, claim},
    },
};
use std::time::Duration;

#[tokio::test]
async fn confirmed_pairing_captures_only_the_authenticated_peers_real_paths() {
    tokio::time::timeout(Duration::from_secs(20), async {
        let issuer = DeviceIdentity::generate().unwrap();
        let recipient = DeviceIdentity::generate().unwrap();
        // The installation keeps a protocol lease, so pairing phases and
        // their cleanup cannot replace the recipient's actual listening port.
        let recipient_service = PqcEndpoint::server(
            &recipient,
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            "bluefin/route-persist/1",
        )
        .await
        .unwrap();
        let host = DeviceLinkHost::issue(&issuer, "127.0.0.1:0".parse().unwrap(), vec![])
            .await
            .unwrap();
        assert!(host.peer_address().unwrap().is_none());
        let invite = host.invitation().clone();
        let request = [31; 16];
        let (state, _) = claim(
            &invite,
            &recipient,
            RelayPolicy::direct_only(),
            request,
            ClaimAction::Prepare,
        )
        .await
        .unwrap();
        assert_eq!(state, ClaimState::Prepared);
        assert!(
            host.peer_address().unwrap().is_none(),
            "preparation alone must not expose a confirmed peer route"
        );
        let (state, _) = claim(
            &invite,
            &recipient,
            RelayPolicy::direct_only(),
            request,
            ClaimAction::Confirm,
        )
        .await
        .unwrap();
        assert_eq!(state, ClaimState::Pending);
        let peer = Peer {
            endpoint_id: recipient.listener_endpoint_id().unwrap(),
            certificate_sha256: recipient.certificate_sha256(),
        };
        assert_eq!(host.status().unwrap().peer, Some(peer));
        let mut observed = host
            .peer_address()
            .unwrap()
            .expect("confirmed native peer has a real IP path");
        assert_eq!(observed.endpoint_id, peer.endpoint_id);
        assert_eq!(observed.server_certificate_sha256, peer.certificate_sha256);
        assert!(observed.relay_urls.is_empty());
        assert_eq!(
            observed.direct_addresses,
            recipient_service.direct_addresses()
        );
        host.seal(None).unwrap();
        host.seal(Some(peer)).unwrap();
        let (state, _) = claim(
            &invite,
            &recipient,
            RelayPolicy::direct_only(),
            request,
            ClaimAction::Confirm,
        )
        .await
        .unwrap();
        assert_eq!(state, ClaimState::Confirmed);
        host.retire().await;

        // A captured route remains a route, not a grant. This test listener
        // separately admits an authenticated echo so the actual hint is tested.
        observed.service = "bluefin/route-persist/1".into();
        let accepting = recipient_service.clone();
        let worker = tokio::spawn(async move {
            let mut channel = accepting.accept().await.unwrap();
            let value: u64 = channel.receive().await.unwrap();
            channel.send(&value).await.unwrap();
            channel.close().await;
        });
        let caller = PqcEndpoint::client(&issuer).await.unwrap();
        let mut channel = caller.connect_server(&observed).await.unwrap();
        channel.send(&91u64).await.unwrap();
        assert_eq!(channel.receive::<u64>().await.unwrap(), 91);
        worker.await.unwrap();
        channel.close().await;
        caller.close().await;
        recipient_service.close().await;
    })
    .await
    .expect("route capture must not hold pairing cleanup or sibling protocols");
}
