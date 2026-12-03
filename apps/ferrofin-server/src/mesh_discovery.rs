//! Standard link-local Bonjour publication for the existing mesh listener.
//! TXT data is public routing metadata; invitations and account data never enter it.
use anyhow::{Context as _, Result, ensure};
use bluefin_mesh_connect::{
    ServerAddress,
    discovery::{Advertisement, BLUEFIN_SERVICE_TYPE},
    native::PqcEndpoint,
};
use ferrofin_api::AppState;
use ferrofin_model::net::IpData;
use mdns_sd::{DaemonStatus, IfKind, ServiceDaemon, ServiceInfo};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::sync::watch;

const REFRESH: Duration = Duration::from_secs(5);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, PartialEq, Eq)]
struct Snapshot {
    label: String,
    address: ServerAddress,
}

/// This selector intersects the actual endpoint with the existing network
/// owner's admitted interfaces. A private IP alone never implies authorization.
fn selected_addresses(actual: &[SocketAddr], admitted: &[IpData]) -> Vec<SocketAddr> {
    let allowed: BTreeSet<IpAddr> = admitted
        .iter()
        .filter(|interface| {
            let name = interface.name.to_ascii_lowercase();
            interface.index > 0
                && !name.starts_with("awdl")
                && !name.starts_with("llw")
                && !name.starts_with("utun")
                && !name.starts_with("ipsec")
        })
        .map(|interface| interface.address)
        .collect();
    let mut addresses: Vec<_> = actual
        .iter()
        .copied()
        .filter(|address| {
            allowed.contains(&address.ip())
                && address.port() != 0
                && !address.ip().is_unspecified()
                && !address.ip().is_loopback()
                && !address.ip().is_multicast()
                && match address {
                    SocketAddr::V4(value) => !value.ip().is_broadcast(),
                    SocketAddr::V6(value) => {
                        value.scope_id() == 0
                            && value.flowinfo() == 0
                            && !value.ip().is_unicast_link_local()
                    }
                }
        })
        .collect();
    addresses.sort();
    addresses.dedup();
    addresses.truncate(4);
    addresses
}

fn public_label(value: &str) -> String {
    let mut label = String::new();
    for character in value.trim().chars() {
        if character.is_control()
            || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            continue;
        }
        if label.len() + character.len_utf8() > 96 {
            break;
        }
        label.push(character);
    }
    if label.is_empty() {
        "Bluefin".into()
    } else {
        label
    }
}

fn admitted_interfaces(state: &AppState) -> Option<Vec<IpData>> {
    let network = state.network.as_ref()?;
    Some({
        let network = network.read().ok()?;
        let policy = network.configuration();
        if !policy.auto_discovery
            || !policy.enable_remote_access
            || policy
                .remote_ip_filter
                .iter()
                .any(|value| !value.trim().is_empty())
        {
            return None;
        }
        network.get_all_bind_interfaces(true)
    })
}

async fn snapshot(endpoint: &PqcEndpoint, state: &AppState) -> Option<Snapshot> {
    let admitted = admitted_interfaces(state)?;
    let direct_addresses = selected_addresses(&endpoint.direct_addresses(), &admitted);
    if direct_addresses.is_empty() {
        return None;
    }
    let label = state.config.configuration().await.map_or_else(
        |_| "Bluefin".into(),
        |value| public_label(&value.server_name),
    );
    let address = ServerAddress {
        endpoint_id: endpoint.endpoint_id(),
        server_certificate_sha256: endpoint.certificate_sha256(),
        service: bluefin_mesh_connect::discovery::BLUEFIN_ALPN.into(),
        // Relays remain in the verified invite/session descriptor, never mDNS.
        relay_urls: Vec::new(),
        direct_addresses,
    };
    Advertisement::new(&label, &address).ok()?;
    Some(Snapshot { label, address })
}

/// The standalone peer identity uses the same interface owner as account
/// publication. Its browser, PQ probe and durable route fence are shared with
/// native desktop clients; account and peer advertisements remain distinct.
pub(crate) async fn run_peer(
    service: std::sync::Arc<ferrofin_api::handlers::bluefin_device_links::Service>,
    state: AppState,
    mut stop: watch::Receiver<bool>,
) -> Result<()> {
    let mut timer = tokio::time::interval(REFRESH);
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut failed = false;
    while !*stop.borrow() {
        tokio::select! {
            changed=stop.changed()=>{if changed.is_err(){break;}},
            _=timer.tick()=>{
                let admitted=admitted_interfaces(&state).map(|interfaces|selected_addresses(&service.direct_addresses(),&interfaces)).unwrap_or_default();
                let result=service.maintain_lan(admitted).await;
                if result.is_err() && !failed {tracing::warn!("Bluefin paired-device LAN discovery is unavailable");}
                failed=result.is_err();
            }
        }
    }
    service
        .maintain_lan(Vec::new())
        .await
        .map_err(|_| anyhow::anyhow!("paired-device discovery shutdown unavailable"))
}

/// Construct only public routing records, with each port paired to its own
/// admitted addresses. No account, invitation, relay, or API URL is published.
fn service_records(snapshot: &Snapshot) -> Result<Vec<ServiceInfo>> {
    let advertisement = Advertisement::new(&snapshot.label, &snapshot.address)?;
    let properties: Vec<(String, String)> = advertisement
        .to_txt()
        .into_iter()
        .map(|(key, value)| Ok((key, String::from_utf8(value)?)))
        .collect::<Result<_>>()?;
    let mut prefix = String::with_capacity(16);
    for byte in &snapshot.address.endpoint_id[..8] {
        write!(prefix, "{byte:02x}")?;
    }
    let mut ports = BTreeMap::<u16, Vec<IpAddr>>::new();
    for address in &snapshot.address.direct_addresses {
        ports.entry(address.port()).or_default().push(address.ip());
    }
    let mut records = Vec::with_capacity(ports.len());
    for (port, ips) in ports {
        let instance = format!("Bluefin-{prefix}-{port}");
        let host = format!("bluefin-{prefix}-{port}.local.");
        let mut info = ServiceInfo::new(
            BLUEFIN_SERVICE_TYPE,
            &instance,
            &host,
            ips.as_slice(),
            port,
            properties.as_slice(),
        )?;
        info.set_interfaces(ips.iter().copied().map(IfKind::Addr).collect());
        // Never enable automatic addresses outside the admitted snapshot.
        records.push(info);
    }
    Ok(records)
}

struct Publisher {
    daemon: ServiceDaemon,
    snapshot: Snapshot,
}
impl Publisher {
    async fn start(snapshot: Snapshot) -> Result<Self> {
        let daemon = ServiceDaemon::new().context("LAN discovery is unavailable")?;
        Self::with_daemon(snapshot, daemon).await
    }

    async fn with_daemon(snapshot: Snapshot, daemon: ServiceDaemon) -> Result<Self> {
        // Install the cancellation guard before configuration can fail or await.
        let publisher = Self { daemon, snapshot };
        let daemon = &publisher.daemon;
        let snapshot = &publisher.snapshot;
        let setup = (|| -> Result<()> {
            // Queue interface restrictions before registering any service.
            daemon.disable_interface(IfKind::All)?;
            daemon.include_apple_p2p(false)?;
            // The existing NetworkManager supplies refreshed, policy-filtered
            // snapshots. Do not silently expand to newly appearing interfaces.
            daemon.set_ip_check_interval(0)?;
            let interfaces: Vec<_> = snapshot
                .address
                .direct_addresses
                .iter()
                .map(|address| IfKind::Addr(address.ip()))
                .collect();
            daemon.enable_interface(interfaces)?;
            for info in service_records(snapshot)? {
                daemon.register(info)?;
            }
            Ok(())
        })();
        if let Err(error) = setup {
            let _ = shutdown(daemon).await;
            return Err(error);
        }
        Ok(publisher)
    }
    async fn close(self) -> Result<()> {
        shutdown(&self.daemon).await
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        // Cancellation cannot leave the dedicated daemon advertising a stale
        // listener. The normal lifetime awaits the acknowledgement above.
        let _ = self.daemon.shutdown();
    }
}

async fn shutdown(daemon: &ServiceDaemon) -> Result<()> {
    // The upstream acknowledgement follows removal of services, goodbyes,
    // cancellation of browsers and closure of its command receiver.
    let reply = daemon
        .shutdown()
        .context("LAN discovery shutdown unavailable")?;
    let status = tokio::time::timeout(STOP_TIMEOUT, reply.recv_async())
        .await
        .context("LAN discovery shutdown timed out")?
        .context("LAN discovery shutdown acknowledgement unavailable")?;
    ensure!(
        matches!(status, DaemonStatus::Shutdown),
        "LAN discovery did not stop"
    );
    Ok(())
}

/// Discovery failure leaves the existing QR/code path available. No multicast
/// reachability claim is made; network client isolation can prevent delivery.
pub(crate) async fn run(
    endpoint: PqcEndpoint,
    state: AppState,
    mut stop: watch::Receiver<bool>,
) -> Result<()> {
    if *stop.borrow() {
        return Ok(());
    }
    let mut publisher: Option<Publisher> = None;
    let mut refresh = tokio::time::interval(REFRESH);
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            _ = stop.changed() => break,
            _ = refresh.tick() => {
                let current = snapshot(&endpoint, &state).await;
                if publisher.as_ref().map(|value| &value.snapshot) == current.as_ref() { continue; }
                if let Some(previous) = publisher.take() { previous.close().await?; }
                if let Some(current) = current {
                    if let Ok(value) = Publisher::start(current).await {
                        publisher = Some(value);
                    } else {
                        // No public label, address, TXT or invite appears in this message.
                        tracing::warn!("Bluefin LAN discovery is unavailable; QR/code connection remains available");
                        // Avoid a repeated bind/log loop. The next server
                        // lifetime retries discovery under the current policy.
                        return Ok(());
                    }
                }
            }
        }
    }
    if let Some(publisher) = publisher {
        publisher.close().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn interface(ip: &str, name: &str) -> IpData {
        let mut value = IpData::new(ip.parse().unwrap(), None, name);
        value.index = 1;
        value
    }
    #[test]
    fn mdns_selection_requires_actual_admitted_non_peer_to_peer_interface() {
        let actual: Vec<SocketAddr> = [
            "192.0.2.1:4433",
            "192.0.2.2:4433",
            "192.0.2.3:4433",
            "127.0.0.1:4433",
            "[fe80::1%5]:4433",
            "0.0.0.0:4433",
        ]
        .into_iter()
        .map(|value| value.parse().unwrap())
        .collect();
        let admitted = [
            interface("192.0.2.1", "en0"),
            interface("192.0.2.3", "awdl0"),
            interface("127.0.0.1", "lo0"),
            interface("192.0.2.4", "en1"),
        ];
        assert_eq!(
            selected_addresses(&actual, &admitted),
            ["192.0.2.1:4433".parse().unwrap()]
        );
        assert_eq!(
            selected_addresses(&actual, &[interface("192.0.2.1", "utun0")]),
            [] as [SocketAddr; 0]
        );
        assert_eq!(selected_addresses(&actual, &[]), [] as [SocketAddr; 0]);
    }
    #[test]
    fn mdns_public_label_is_bounded_and_cannot_change_text_direction() {
        assert_eq!(public_label(" \u{202e}\n"), "Bluefin");
        assert!(!public_label("room\u{202e}one").contains('\u{202e}'));
        let value = public_label(&"🐟".repeat(200));
        assert!(value.len() <= 96);
        assert!(std::str::from_utf8(value.as_bytes()).is_ok());
    }
    fn fixture_snapshot() -> Snapshot {
        Snapshot {
            label: "Living room".into(),
            address: ServerAddress {
                endpoint_id: [1; 32],
                server_certificate_sha256: [2; 32],
                service: bluefin_mesh_connect::discovery::BLUEFIN_ALPN.into(),
                relay_urls: Vec::new(),
                direct_addresses: vec![
                    "192.0.2.1:4433".parse().unwrap(),
                    "[2001:db8::1]:4434".parse().unwrap(),
                ],
            },
        }
    }

    #[test]
    fn service_records_keep_pins_ports_and_public_fields() {
        let snapshot = fixture_snapshot();
        let records = service_records(&snapshot).unwrap();
        assert_eq!(records.len(), 2);
        for info in records {
            assert!(!info.is_addr_auto());
            let addresses: Vec<SocketAddr> = info
                .get_addresses()
                .iter()
                .map(|ip| SocketAddr::new(*ip, info.get_port()))
                .collect();
            assert_eq!(addresses.len(), 1);
            assert!(snapshot.address.direct_addresses.contains(&addresses[0]));
            let txt: Vec<_> = info
                .get_properties()
                .iter()
                .map(|property| {
                    (
                        property.key().to_owned(),
                        property.val().unwrap_or_default().to_vec(),
                    )
                })
                .collect();
            let parsed = Advertisement::from_txt(
                BLUEFIN_SERVICE_TYPE,
                bluefin_mesh_connect::discovery::BLUEFIN_ALPN,
                &txt,
                &addresses,
            )
            .unwrap();
            assert_eq!(parsed.endpoint_id(), snapshot.address.endpoint_id);
            assert_eq!(parsed.name(), snapshot.label);
            assert_eq!(txt.len(), 5);
            assert!(
                txt.iter()
                    .all(|(key, _)| ["alpn", "eid", "name", "pin", "v"].contains(&key.as_str()))
            );
        }
    }

    #[tokio::test]
    async fn publisher_shutdown_retires_its_dedicated_daemon() {
        // No service is registered: this exercises ownership without exposing
        // the fixture on a physical interface or using the system mDNS port.
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        drop(socket);
        let daemon = ServiceDaemon::new_with_port(port).unwrap();
        daemon.disable_interface(IfKind::All).unwrap();
        let observer = daemon.clone();
        let publisher = Publisher {
            daemon,
            snapshot: fixture_snapshot(),
        };
        publisher.close().await.unwrap();
        let status = tokio::time::timeout(STOP_TIMEOUT, observer.status().unwrap().recv_async())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(status, DaemonStatus::Shutdown));
    }
}
