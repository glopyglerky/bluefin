//! Native DNS-SD for already paired installations. The owner supplies actual,
//! admitted interface addresses. Resolved records remain untrusted candidates
//! until the shared runtime completes a pinned PQ probe on that direct path.
use crate::{
    Error, Result,
    device_link::Peer,
    discovery::{Advertisement, BLUEFIN_SERVICE_TYPE},
};
use mdns_sd::{DaemonStatus, IfKind, ResolvedService, ServiceDaemon, ServiceEvent, ServiceInfo};
use std::{
    collections::{BTreeMap, VecDeque},
    net::{IpAddr, SocketAddr},
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, task::JoinHandle};

const MAX_CANDIDATES: usize = 8;
const RETRY: Duration = Duration::from_secs(5);
const SHUTDOWN: Duration = Duration::from_secs(3);

/// Intersect Iroh's bound routes with current operating-system interfaces.
/// Reflected public addresses and peer-to-peer/tunnel-only interfaces are not
/// silently added to native desktop DNS-SD publication.
pub fn local_interface_routes(actual: &[SocketAddr]) -> Vec<SocketAddr> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_default();
    let mut admitted = actual
        .iter()
        .copied()
        .filter(|address| {
            usable_lan_address(address)
                && interfaces.iter().any(|interface| {
                    let name = interface.name.to_ascii_lowercase();
                    interface.ip() == address.ip()
                        && !interface.is_p2p
                        && matches!(interface.oper_status, if_addrs::IfOperStatus::Up)
                        && !["awdl", "llw", "utun", "ipsec"]
                            .iter()
                            .any(|prefix| name.starts_with(prefix))
                })
        })
        .collect::<Vec<_>>();
    admitted.sort();
    admitted.dedup();
    admitted.truncate(4);
    admitted
}

pub fn usable_lan_address(address: &SocketAddr) -> bool {
    address.port() != 0
        && !address.ip().is_loopback()
        && !address.ip().is_unspecified()
        && !address.ip().is_multicast()
        && match address {
            SocketAddr::V4(value) => !value.ip().is_broadcast(),
            SocketAddr::V6(value) => {
                value.scope_id() == 0
                    && value.flowinfo() == 0
                    && !value.ip().is_unicast_link_local()
            }
        }
}

/// A dedicated, bounded publication/browser lifetime. It cannot create a pair,
/// grant, topic or durable route. Closing it does not stop the Iroh endpoint.
pub struct LanDiscovery {
    daemon: ServiceDaemon,
    worker: Option<JoinHandle<()>>,
    candidates: mpsc::Receiver<Advertisement>,
}

fn records(announcement: &Advertisement) -> Result<Vec<ServiceInfo>> {
    if announcement.service() != crate::protocol::GOSSIP_SERVICE
        || announcement
            .direct_addresses()
            .iter()
            .any(|address| !usable_lan_address(address))
    {
        return Err(Error::InvalidFields);
    }
    let properties = announcement
        .to_txt()
        .into_iter()
        .map(|(key, value)| {
            String::from_utf8(value)
                .map(|value| (key, value))
                .map_err(|_| Error::InvalidFields)
        })
        .collect::<Result<Vec<_>>>()?;
    let suffix = crate::device_link_journal::hex(&announcement.endpoint_id());
    let mut ports = BTreeMap::<u16, Vec<IpAddr>>::new();
    for address in announcement.direct_addresses() {
        ports.entry(address.port()).or_default().push(address.ip());
    }
    ports
        .into_iter()
        .map(|(port, ips)| {
            let mut info = ServiceInfo::new(
                BLUEFIN_SERVICE_TYPE,
                &format!("Bluefin-device-{}-{port}", &suffix[..16]),
                &format!("bluefin-device-{}-{port}.local.", &suffix[..16]),
                ips.as_slice(),
                port,
                properties.as_slice(),
            )
            .map_err(|_| Error::Network)?;
            info.set_interfaces(ips.iter().copied().map(IfKind::Addr).collect());
            Ok(info)
        })
        .collect()
}

fn candidate(info: &ResolvedService, peers: &BTreeMap<[u8; 32], Peer>) -> Option<Advertisement> {
    let txt = info
        .get_properties()
        .iter()
        .take(6)
        .map(|property| {
            (
                property.key().to_owned(),
                property.val().unwrap_or_default().to_vec(),
            )
        })
        .collect::<Vec<_>>();
    let addresses = info
        .get_addresses()
        .iter()
        .take(5)
        .map(|ip| SocketAddr::new(ip.to_ip_addr(), info.get_port()))
        .collect::<Vec<_>>();
    let advertisement = Advertisement::from_txt(
        BLUEFIN_SERVICE_TYPE,
        crate::protocol::GOSSIP_SERVICE,
        &txt,
        &addresses,
    )
    .ok()?;
    let peer = peers.get(&advertisement.endpoint_id())?;
    advertisement.matched_device_address(peer, &[]).ok()?;
    Some(advertisement)
}

impl LanDiscovery {
    pub fn start(announcement: &Advertisement, peers: &[Peer]) -> Result<Self> {
        let records = records(announcement)?;
        if peers.len() > 64 {
            return Err(Error::TooLarge);
        }
        let mut roster = BTreeMap::new();
        for peer in peers {
            if peer.endpoint_id == [0; 32]
                || peer.certificate_sha256 == [0; 32]
                || roster.insert(peer.endpoint_id, *peer).is_some()
            {
                return Err(Error::InvalidFields);
            }
        }
        let daemon = ServiceDaemon::new().map_err(|_| Error::Network)?;
        let (send, candidates) = mpsc::channel(MAX_CANDIDATES);
        // Install the drop guard before any daemon operation may fail.
        let mut discovery = Self {
            daemon,
            worker: None,
            candidates,
        };
        discovery
            .daemon
            .disable_interface(IfKind::All)
            .map_err(|_| Error::Network)?;
        discovery
            .daemon
            .include_apple_p2p(false)
            .map_err(|_| Error::Network)?;
        discovery
            .daemon
            .set_ip_check_interval(0)
            .map_err(|_| Error::Network)?;
        discovery
            .daemon
            .enable_interface(
                announcement
                    .direct_addresses()
                    .iter()
                    .map(|address| IfKind::Addr(address.ip()))
                    .collect::<Vec<_>>(),
            )
            .map_err(|_| Error::Network)?;
        for record in records {
            discovery
                .daemon
                .register(record)
                .map_err(|_| Error::Network)?;
        }
        let events = discovery
            .daemon
            .browse(BLUEFIN_SERVICE_TYPE)
            .map_err(|_| Error::Network)?;
        discovery.worker = Some(tokio::spawn(async move {
            let mut next = BTreeMap::<[u8; 32], Instant>::new();
            let mut pending = VecDeque::<Advertisement>::with_capacity(roster.len());
            let mut retry = tokio::time::interval(RETRY);
            retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    event = events.recv_async() => match event {
                        Ok(ServiceEvent::SearchStopped(_)) | Err(_) => break,
                        Ok(ServiceEvent::ServiceResolved(info)) => {
                            if let Some(advertisement) = candidate(&info, &roster) {
                                let id = advertisement.endpoint_id();
                                // Preserve queue position under repeated announcements.
                                if let Some(queued) = pending
                                    .iter_mut()
                                    .find(|queued| queued.endpoint_id() == id)
                                {
                                    *queued = advertisement;
                                } else {
                                    pending.push_back(advertisement);
                                }
                            }
                        }
                        Ok(_) => {}
                    },
                    _ = retry.tick(), if !pending.is_empty() => {}
                    _ = send.closed() => break,
                }

                // There is at most one deferred candidate per paired peer.
                // Skip peers on cooldown so they cannot hold up ready peers.
                let now = Instant::now();
                for _ in 0..pending.len() {
                    let Some(advertisement) = pending.pop_front() else {
                        break;
                    };
                    let id = advertisement.endpoint_id();
                    if next.get(&id).is_some_and(|due| *due > now) {
                        pending.push_back(advertisement);
                        continue;
                    }
                    match send.try_send(advertisement) {
                        Ok(()) => {
                            next.insert(id, now + RETRY);
                        }
                        Err(mpsc::error::TrySendError::Full(advertisement)) => {
                            pending.push_front(advertisement);
                            break;
                        }
                        Err(mpsc::error::TrySendError::Closed(_)) => return,
                    }
                }
                tokio::task::yield_now().await;
            }
        }));
        Ok(discovery)
    }

    /// A stopped subscription or terminated worker must be recreated by its
    /// owner even when the installation's interface and roster are unchanged.
    pub fn is_running(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
            && !self.candidates.is_closed()
    }

    #[cfg(test)]
    pub(crate) fn interrupt_subscription_for_test(&self) {
        self.daemon.stop_browse(BLUEFIN_SERVICE_TYPE).unwrap();
    }

    pub fn next_candidate(&mut self) -> Option<Advertisement> {
        self.candidates.try_recv().ok()
    }

    pub async fn close(mut self) -> Result<()> {
        if let Some(worker) = self.worker.take() {
            worker.abort();
            let _ = worker.await;
        }
        let reply = self.daemon.shutdown().map_err(|_| Error::Closed)?;
        let status = tokio::time::timeout(SHUTDOWN, reply.recv_async())
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| Error::Closed)?;
        if !matches!(status, DaemonStatus::Shutdown) {
            return Err(Error::Closed);
        }
        Ok(())
    }
}

impl Drop for LanDiscovery {
    fn drop(&mut self) {
        if let Some(worker) = &self.worker {
            worker.abort();
        }
        let _ = self.daemon.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn announcement() -> Advertisement {
        Advertisement::new(
            "Bluefin device",
            &crate::ServerAddress {
                endpoint_id: [1; 32],
                server_certificate_sha256: [2; 32],
                service: crate::protocol::GOSSIP_SERVICE.into(),
                relay_urls: vec![],
                direct_addresses: vec!["192.0.2.1:4433".parse().unwrap()],
            },
        )
        .unwrap()
    }
    #[test]
    fn publication_contains_only_exact_public_pins_and_admitted_addresses() {
        let records = records(&announcement()).unwrap();
        assert_eq!(records.len(), 1);
        assert!(!records[0].is_addr_auto());
        assert_eq!(records[0].get_port(), 4433);
        let keys = records[0]
            .get_properties()
            .iter()
            .map(|property| property.key())
            .collect::<Vec<_>>();
        assert_eq!(keys, vec!["alpn", "eid", "name", "pin", "v"]);
        for address in [
            "127.0.0.1:1234",
            "0.0.0.0:1",
            "224.0.0.1:1",
            "[fe80::1]:1",
            "192.0.2.1:0",
        ] {
            assert!(!usable_lan_address(&address.parse().unwrap()));
        }
    }
    #[tokio::test]
    async fn shutdown_acknowledges_the_dedicated_daemon_without_stopping_any_endpoint() {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        drop(socket);
        let daemon = ServiceDaemon::new_with_port(port).unwrap();
        daemon.disable_interface(IfKind::All).unwrap();
        let observer = daemon.clone();
        let (_, candidates) = mpsc::channel(1);
        let discovery = LanDiscovery {
            daemon,
            worker: None,
            candidates,
        };
        discovery.close().await.unwrap();
        assert!(matches!(
            tokio::time::timeout(SHUTDOWN, observer.status().unwrap().recv_async())
                .await
                .unwrap()
                .unwrap(),
            DaemonStatus::Shutdown
        ));
    }

    #[tokio::test]
    #[ignore = "requires an admitted physical LAN interface and multicast delivery"]
    async fn physical_lan_browse_proves_the_advertised_peer_without_granting_a_scope() {
        use super::super::{
            DeviceIdentity,
            mesh_runtime::{MeshRuntime, PeerRoute},
        };
        let a = MeshRuntime::start(
            &DeviceIdentity::generate().unwrap(),
            "0.0.0.0:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let b = MeshRuntime::start(
            &DeviceIdentity::generate().unwrap(),
            "0.0.0.0:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let mut aa = a.status().await.unwrap().gossip_address;
        let mut ba = b.status().await.unwrap().gossip_address;
        aa.direct_addresses = local_interface_routes(&aa.direct_addresses);
        ba.direct_addresses = local_interface_routes(&ba.direct_addresses);
        assert!(
            !aa.direct_addresses.is_empty() && !ba.direct_addresses.is_empty(),
            "a real admitted LAN interface is required"
        );
        let ap = Peer {
            endpoint_id: aa.endpoint_id,
            certificate_sha256: aa.server_certificate_sha256,
        };
        let bp = Peer {
            endpoint_id: ba.endpoint_id,
            certificate_sha256: ba.server_certificate_sha256,
        };
        a.set_peers(vec![PeerRoute {
            peer: bp,
            relay_urls: vec![],
            direct_addresses: vec![],
        }])
        .await
        .unwrap();
        b.set_peers(vec![PeerRoute {
            peer: ap,
            relay_urls: vec![],
            direct_addresses: vec![],
        }])
        .await
        .unwrap();
        let mut browser =
            LanDiscovery::start(&Advertisement::new("Bluefin device", &aa).unwrap(), &[bp])
                .unwrap();
        let publisher =
            LanDiscovery::start(&Advertisement::new("Bluefin device", &ba).unwrap(), &[ap])
                .unwrap();
        let found = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let Some(value) = browser.next_candidate() {
                    break value;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .expect("multicast browse must resolve the other actual endpoint");
        let verified = a.probe_discovered_peer(&found).await.unwrap();
        assert_eq!(verified.peer, bp);
        assert!(!verified.direct_addresses.is_empty());
        let status = a.status().await.unwrap();
        assert!(
            status.peers[0].route.direct_addresses.is_empty(),
            "a verified candidate still requires owner persistence"
        );
        assert!(status.topics.is_empty() && status.grants.is_empty());
        browser.close().await.unwrap();
        publisher.close().await.unwrap();
        a.shutdown().await;
        b.shutdown().await;
    }
}
