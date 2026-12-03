//! Scheduler and transport construction at the native/browser boundary.
//! Protocol authority and wire behavior remain in the common implementations.

use super::{DeviceIdentity, PqcEndpoint};
use crate::Result;
use std::net::SocketAddr;

#[cfg(target_arch = "wasm32")]
pub(super) use n0_future::{
    task::{JoinHandle, JoinSet, spawn},
    time::{Duration, Instant, MissedTickBehavior, SystemTime, interval, timeout},
};
#[cfg(not(target_arch = "wasm32"))]
pub(super) use std::time::SystemTime;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use tokio::{
    task::{JoinHandle, JoinSet, spawn},
    time::{Duration, Instant, MissedTickBehavior, interval, timeout},
};

pub(super) const UNIX_EPOCH: SystemTime = SystemTime::UNIX_EPOCH;

pub(super) async fn start_endpoint(
    identity: &DeviceIdentity,
    bind: SocketAddr,
    relays: Vec<String>,
    service: &str,
) -> Result<PqcEndpoint> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Standalone protocols can remain available through a genuine direct
        // route while a configured relay is recovering. Account invitations
        // retain the stricter PqcEndpoint::server registration contract.
        let endpoint = PqcEndpoint::bind_server(identity, bind, relays, service).await?;
        if let Err(error) = endpoint.ready_peer_address().await {
            endpoint.close().await;
            return Err(error);
        }
        Ok(endpoint)
    }
    #[cfg(target_arch = "wasm32")]
    {
        // Browser endpoints use admitted relays. Reject requested native
        // socket ownership instead of silently claiming to have bound it.
        if !bind.ip().is_unspecified() || bind.port() != 0 {
            return Err(crate::Error::TransportConflict);
        }
        let endpoint = PqcEndpoint::device_server(identity, relays, service).await?;
        if let Err(error) = endpoint.ready_peer_address().await {
            endpoint.close().await;
            return Err(error);
        }
        Ok(endpoint)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn peer_protocol_serves_a_real_direct_route_while_relay_registration_is_unavailable() {
        // Reserve a real TCP socket without accepting relay TLS, rather than
        // relying on a DNS name or assuming a port will remain unused.
        let unavailable = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let relay = format!("https://{}/", unavailable.local_addr().unwrap());
        let server = timeout(
            Duration::from_secs(8),
            start_endpoint(
                &DeviceIdentity::generate().unwrap(),
                "127.0.0.1:0".parse().unwrap(),
                vec![relay],
                "bluefin/installation-direct/1",
            ),
        )
        .await
        .expect("relay outage must not hold a working direct listener")
        .unwrap();
        let address = server.server_address().unwrap();
        assert!(!address.direct_addresses.is_empty());
        let accepting = server.clone();
        let worker = spawn(async move {
            let mut channel = accepting.accept().await.unwrap();
            let request: u64 = channel.receive().await.unwrap();
            channel.send(&request).await.unwrap();
            channel.close().await;
        });
        let client = PqcEndpoint::client(&DeviceIdentity::generate().unwrap())
            .await
            .unwrap();
        let mut channel = client.connect_server(&address).await.unwrap();
        channel.send(&73u64).await.unwrap();
        assert_eq!(channel.receive::<u64>().await.unwrap(), 73);
        worker.await.unwrap();
        channel.close().await;
        client.close().await;
        server.close().await;
    }
}
