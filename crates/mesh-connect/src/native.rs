//! Native app-level iroh transport with a mandatory inner PQ mutual TLS session.
//! This module never opens or configures a system VPN.
#[path = "approval_return_runtime.rs"]
pub mod approval_return;
#[path = "device_link_runtime.rs"]
pub mod device_link;
mod identity;
mod installation;
#[cfg(feature = "mesh-protocols")]
pub mod mesh_blobs;
#[cfg(feature = "mesh-protocols")]
pub mod mesh_gossip;
#[cfg(feature = "lan-discovery")]
pub mod mesh_lan;
#[cfg(feature = "mesh-protocols")]
mod mesh_protocol_platform;
#[cfg(feature = "mesh-protocols")]
pub mod mesh_runtime;
#[path = "peer_media_runtime.rs"]
pub mod peer_media;
#[cfg(feature = "native-account")]
pub mod peer_storage;
mod tls;
pub use identity::verify_signature as verify_device_signature;
pub use identity::{DeviceIdentity, verify_signature};

use crate::{
    ConnectInvite, Error, Result, ServerAddress,
    capsule::{canonical_relay, validate_service},
    protocol,
};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl, Watcher};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);
const FRAME_TIMEOUT: Duration = Duration::from_secs(30);
type QuicIo = tokio::io::Join<iroh::endpoint::RecvStream, iroh::endpoint::SendStream>;

fn handshake_error(error: std::io::Error) -> Error {
    // TLS verification failures carry rustls::Error. EOF, reset and other I/O
    // failures during the handshake do not prove a permanent identity refusal.
    if error
        .get_ref()
        .is_some_and(|inner| inner.is::<rustls::Error>())
    {
        Error::Authentication
    } else if error.kind() == std::io::ErrorKind::TimedOut {
        Error::Timeout
    } else {
        Error::Network
    }
}

fn quic_transport() -> iroh::endpoint::QuicTransportConfig {
    iroh::endpoint::QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(1u32.into())
        .max_concurrent_uni_streams(0u32.into())
        .stream_receive_window((1024 * 1024u32).into())
        .receive_window((1024 * 1024u32).into())
        .send_window(2 * 1024 * 1024)
        .datagram_receive_buffer_size(None)
        .build()
}

/// Administrative/application relay policy, never constructed from an imported
/// invitation. Empty by default: public discovery and default relays stay off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelayPolicy {
    allowed: BTreeSet<String>,
}
impl RelayPolicy {
    pub fn allowlist(urls: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut allowed = BTreeSet::new();
        for url in urls {
            allowed.insert(canonical_relay(&url)?);
        }
        if allowed.len() > 16 {
            return Err(Error::TooLarge);
        }
        Ok(Self { allowed })
    }
    pub fn direct_only() -> Self {
        Self::default()
    }
    /// Validate current application policy before reusing a cached channel.
    pub fn validate_server_address(&self, address: &ServerAddress) -> Result<()> {
        self.permitted_routes(address).map(|_| ())
    }
    fn permitted_routes(&self, address: &ServerAddress) -> Result<ServerAddress> {
        address.validate()?;
        let mut permitted = address.clone();
        permitted
            .relay_urls
            .retain(|url| self.allowed.contains(url));
        if permitted.direct_addresses.is_empty() && permitted.relay_urls.is_empty() {
            return Err(Error::RelayNotAllowed);
        }
        Ok(permitted)
    }
    fn mode(&self) -> Result<RelayMode> {
        if self.allowed.is_empty() {
            return Ok(RelayMode::Disabled);
        }
        let urls = self
            .allowed
            .iter()
            .map(|u| u.parse::<RelayUrl>().map_err(|_| Error::InvalidFields))
            .collect::<Result<Vec<_>>>()?;
        Ok(RelayMode::custom(urls))
    }
}

/// Only a completed strict inner handshake constructs this value.
/// It proves a live peer's key possession, not an account authorization.
pub struct AuthenticatedDevice {
    public_key: Vec<u8>,
    certificate_sha256: [u8; 32],
    connection_binding: [u8; 32],
}
impl std::fmt::Debug for AuthenticatedDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthenticatedDevice")
            .finish_non_exhaustive()
    }
}
impl AuthenticatedDevice {
    pub fn public_key(&self) -> &[u8] {
        &self.public_key
    }
    pub fn certificate_sha256(&self) -> [u8; 32] {
        self.certificate_sha256
    }
    pub fn connection_binding(&self) -> [u8; 32] {
        self.connection_binding
    }
}

/// Shared per-application endpoint. Reuse it across requests rather than
/// opening a new UDP endpoint for every HTTP operation.
#[derive(Clone)]
pub struct PqcEndpoint {
    endpoint: Endpoint,
    lease: Arc<installation::Lease>,
    identity: DeviceIdentity,
    relay_policy: RelayPolicy,
    service: Option<String>,
    server_config: Option<Arc<rustls::ServerConfig>>,
}
impl PqcEndpoint {
    pub async fn client(identity: &DeviceIdentity) -> Result<Self> {
        Self::client_with_policy(identity, RelayPolicy::direct_only()).await
    }
    pub async fn client_with_policy(
        identity: &DeviceIdentity,
        relay_policy: RelayPolicy,
    ) -> Result<Self> {
        Self::bind_client(identity, relay_policy, false).await
    }
    /// Use only configured relays. This client opens no direct IP transport.
    pub async fn relay_only_client(
        identity: &DeviceIdentity,
        relay_policy: RelayPolicy,
    ) -> Result<Self> {
        if relay_policy.allowed.is_empty() {
            return Err(Error::RelayNotAllowed);
        }
        Self::bind_client(identity, relay_policy, true).await
    }
    async fn bind_client(
        identity: &DeviceIdentity,
        relay_policy: RelayPolicy,
        relay_only: bool,
    ) -> Result<Self> {
        tls::provider()?;
        let lease = installation::acquire(
            identity.iroh_secret()?,
            &relay_policy,
            None,
            relay_only,
            None,
        )
        .await?;
        let endpoint = lease.endpoint();
        Ok(Self {
            endpoint,
            lease,
            identity: identity.clone(),
            relay_policy,
            service: None,
            server_config: None,
        })
    }
    pub async fn server(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
        service: &str,
    ) -> Result<Self> {
        let server = Self::bind_server(identity, bind, relays, service).await?;
        let readiness = async {
            // Account invitations still require a live relay before signing routes.
            if !server.relay_policy.allowed.is_empty() {
                tokio::time::timeout(HANDSHAKE_TIMEOUT, server.endpoint.online())
                    .await
                    .map_err(|_| Error::Timeout)?;
            }
            server.ready_peer_address().await.map(|_| ())
        }
        .await;
        if let Err(error) = readiness {
            server.close().await;
            return Err(error);
        }
        Ok(server)
    }
    async fn bind_server(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
        service: &str,
    ) -> Result<Self> {
        Self::bind_server_with_key(identity, bind, relays, service, identity.iroh_secret()?).await
    }
    async fn bind_server_with_key(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
        service: &str,
        routing_key: iroh::SecretKey,
    ) -> Result<Self> {
        validate_service(service)?;
        if relays.len() > 2 {
            return Err(Error::InvalidFields);
        }
        let relay_policy = RelayPolicy::allowlist(relays)?;
        let server_config = tls::server(identity, service)?;
        let lease =
            installation::acquire(routing_key, &relay_policy, Some(bind), false, Some(service))
                .await?;
        let endpoint = lease.endpoint();
        Ok(Self {
            endpoint,
            lease,
            identity: identity.clone(),
            relay_policy,
            service: Some(service.to_owned()),
            server_config: Some(server_config),
        })
    }
    /// A device must have one live client endpoint owner. Clones share its
    /// socket, stable routing identity, relay registration and network state.
    pub fn endpoint_id(&self) -> [u8; 32] {
        *self.endpoint.id().as_bytes()
    }
    pub fn is_closed(&self) -> bool {
        self.lease.is_closed()
    }
    /// Platform path/foreground notifications supplement iroh's own monitor.
    /// Existing connections retain their identity and can migrate in place.
    pub async fn network_change(&self) {
        self.endpoint.network_change().await;
    }
    pub fn certificate_sha256(&self) -> [u8; 32] {
        self.identity.certificate_sha256()
    }
    pub fn direct_addresses(&self) -> Vec<SocketAddr> {
        let mut addresses: Vec<_> = self
            .endpoint
            .addr()
            .ip_addrs()
            .copied()
            .filter(|a| !a.ip().is_unspecified() && !a.ip().is_multicast() && a.port() != 0)
            .collect();
        // An explicitly bound loopback endpoint is useful for local callers
        // and conformance. Do not manufacture a loopback origin for a relay.
        for bound in self.endpoint.bound_sockets() {
            if !bound.ip().is_unspecified() && bound.port() != 0 {
                addresses.push(bound);
            }
        }
        addresses.sort();
        addresses.dedup();
        addresses.truncate(4);
        addresses
    }
    pub fn server_address(&self) -> Result<ServerAddress> {
        if self.is_closed() {
            return Err(Error::Closed);
        }
        let service = self.service.clone().ok_or(Error::ServiceMismatch)?;
        // A saved descriptor must outlive the current home-relay connection.
        // Keep all configured server hints in canonical order. Clients still
        // approve each hint independently; no client routes are added here.
        let relay_urls = self.relay_policy.allowed.iter().cloned().collect();
        let address = ServerAddress {
            endpoint_id: self.endpoint_id(),
            server_certificate_sha256: self.certificate_sha256(),
            service,
            relay_urls,
            direct_addresses: self.direct_addresses(),
        };
        address.validate()?;
        Ok(address)
    }

    /// Preserve configured relay hints even before their registration completes.
    /// A direct-only wildcard listener still waits for a real interface address.
    async fn ready_peer_address(&self) -> Result<ServerAddress> {
        if self.relay_policy.allowed.is_empty() {
            let mut addresses = self.endpoint.watch_addr();
            tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
                loop {
                    if self.is_closed() {
                        return Err(Error::Closed);
                    }
                    if !self.direct_addresses().is_empty() {
                        return Ok(());
                    }
                    addresses.updated().await.map_err(|_| Error::Closed)?;
                }
            })
            .await
            .map_err(|_| Error::Timeout)??;
        }
        // The independent receiver policy still decides which configured hints
        // it permits. Current relay availability cannot erase a saved route.
        self.server_address()
    }
    pub async fn connect(&self, invite: &ConnectInvite) -> Result<PqcConnection> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::Expired)?;
        invite.validate_at(now.as_millis().try_into().map_err(|_| Error::Expired)?)?;
        self.connect_server(&invite.server_address()).await
    }
    pub async fn connect_server(&self, address: &ServerAddress) -> Result<PqcConnection> {
        if self.is_closed() {
            return Err(Error::Closed);
        }
        let address = self.relay_policy.permitted_routes(address)?;
        let id =
            EndpointId::from_bytes(&address.endpoint_id).map_err(|_| Error::InvalidIdentity)?;
        let mut peer = EndpointAddr::new(id);
        for addr in &address.direct_addresses {
            peer = peer.with_ip_addr(*addr);
        }
        for url in &address.relay_urls {
            peer = peer.with_relay_url(url.parse().map_err(|_| Error::InvalidFields)?);
        }
        let config = tls::client(
            &self.identity,
            address.server_certificate_sha256,
            &address.service,
        )?;
        let future = async {
            let outer = self
                .endpoint
                .connect(peer, address.service.as_bytes())
                .await
                .map_err(|_| Error::Network)?;
            if outer.remote_id() != id || outer.alpn() != address.service.as_bytes() {
                return Err(Error::Authentication);
            }
            let owner = self.lease.track(&outer)?;
            let (send, recv) = outer.open_bi().await.map_err(|_| Error::Network)?;
            let io = tokio::io::join(recv, send);
            let name = rustls::pki_types::ServerName::try_from(tls::SERVER_NAME)
                .map_err(|_| Error::InvalidIdentity)?;
            let stream = TlsConnector::from(config)
                .connect(name, io)
                .await
                .map_err(handshake_error)?;
            tls::check_negotiated(stream.get_ref().1, &address.service)?;
            let binding = stream
                .get_ref()
                .1
                .export_keying_material(
                    [0u8; 32],
                    tls::EXPORTER_LABEL,
                    Some(address.service.as_bytes()),
                )
                .map_err(|_| Error::Authentication)?;
            Ok(PqcConnection {
                stream: TlsStream::Client(stream),
                outer,
                _endpoint: self.endpoint.clone(),
                _owner: owner,
                binding,
                peer_device: None,
                failed: false,
            })
        };
        tokio::time::timeout(HANDSHAKE_TIMEOUT, future)
            .await
            .map_err(|_| Error::Timeout)?
    }
    /// Receives an outer connection from the bounded installation router.
    /// The service reserves its own slot before authenticate performs inner PQ
    /// TLS; a slow peer cannot block other services or their accept queues.
    pub async fn incoming(&self) -> Result<PendingConnection> {
        let config = self.server_config.clone().ok_or(Error::ServiceMismatch)?;
        let service = self.service.clone().ok_or(Error::ServiceMismatch)?;
        let (incoming, owner) = self.lease.incoming().await?;
        Ok(PendingConnection {
            incoming,
            owner,
            endpoint: self.endpoint.clone(),
            config,
            service,
        })
    }
    pub async fn accept(&self) -> Result<PqcConnection> {
        self.incoming().await?.authenticate().await
    }
    /// Retires this lease's listener and channels. Other client and protocol
    /// leases keep the installation alive. The last lease closes its endpoint.
    pub async fn close(&self) {
        self.lease.close().await;
    }
}

/// An unverified incoming transport. It has no device identity and cannot
/// carry application frames until authenticate completes the full PQ handshake.
pub struct PendingConnection {
    incoming: iroh::endpoint::Connection,
    owner: installation::ChannelOwner,
    endpoint: Endpoint,
    config: Arc<rustls::ServerConfig>,
    service: String,
}
impl PendingConnection {
    /// Untrusted outer transport key for rate limiting only. Application
    /// authorization still requires the complete inner PQ authentication.
    pub(crate) fn remote_endpoint_id(&self) -> [u8; 32] {
        *self.incoming.remote_id().as_bytes()
    }

    pub fn refuse(self) {
        self.incoming
            .close(1u32.into(), b"service admission refused");
    }
    pub async fn authenticate(self) -> Result<PqcConnection> {
        let Self {
            incoming,
            owner,
            endpoint,
            config,
            service,
        } = self;
        let future = async move {
            let outer = incoming;
            if outer.alpn() != service.as_bytes() {
                return Err(Error::ServiceMismatch);
            }
            let (send, recv) = outer.accept_bi().await.map_err(|_| Error::Network)?;
            let stream = TlsAcceptor::from(config)
                .accept(tokio::io::join(recv, send))
                .await
                .map_err(handshake_error)?;
            tls::check_negotiated(stream.get_ref().1, &service)?;
            let binding = stream
                .get_ref()
                .1
                .export_keying_material([0u8; 32], tls::EXPORTER_LABEL, Some(service.as_bytes()))
                .map_err(|_| Error::Authentication)?;
            let certificates = stream
                .get_ref()
                .1
                .peer_certificates()
                .ok_or(Error::Authentication)?;
            if certificates.len() != 1 {
                return Err(Error::Authentication);
            }
            let public_key =
                tls::certificate_key(&certificates[0]).map_err(|_| Error::Authentication)?;
            let certificate_sha256 = Sha256::digest(certificates[0].as_ref()).into();
            let peer_device = Some(AuthenticatedDevice {
                public_key,
                certificate_sha256,
                connection_binding: binding,
            });
            Ok(PqcConnection {
                stream: TlsStream::Server(stream),
                outer,
                _endpoint: endpoint,
                _owner: owner,
                binding,
                peer_device,
                failed: false,
            })
        };
        tokio::time::timeout(HANDSHAKE_TIMEOUT, future)
            .await
            .map_err(|_| Error::Timeout)?
    }
}

/// Framed application channel. Its fields and constructor are private so
/// callers cannot substitute a boolean "PQC verified" assertion.
pub struct PqcConnection {
    stream: TlsStream<QuicIo>,
    outer: iroh::endpoint::Connection,
    _endpoint: Endpoint,
    _owner: installation::ChannelOwner,
    binding: [u8; 32],
    peer_device: Option<AuthenticatedDevice>,
    failed: bool,
}
impl PqcConnection {
    pub fn binding(&self) -> [u8; 32] {
        self.binding
    }
    /// This reports transport liveness only, never account authorization.
    pub fn is_closed(&self) -> bool {
        self.failed || self.outer.close_reason().is_some()
    }
    /// Retire an incomplete/cancelled framed exchange without waiting for TLS
    /// shutdown. Its unread bytes must never be reused for another request.
    pub fn abort(&mut self) {
        self.poison();
    }
    pub fn peer_device(&self) -> Option<&AuthenticatedDevice> {
        self.peer_device.as_ref()
    }
    /// Untrusted routing label, suitable for rate-limiter keys; never an IP
    /// address or local-network proof. Auth decisions use peer_device instead.
    pub fn remote_endpoint(&self) -> String {
        self.outer.remote_id().to_string()
    }
    pub async fn send<T: Serialize>(&mut self, value: &T) -> Result<()> {
        if self.failed {
            return Err(Error::Closed);
        }
        self.send_frame(&protocol::encode(value)?).await
    }
    pub(crate) async fn send_frame(&mut self, bytes: &[u8]) -> Result<()> {
        if self.failed {
            return Err(Error::Closed);
        }
        if bytes.is_empty() || bytes.len() > protocol::MAX_FRAME_BYTES {
            return Err(Error::TooLarge);
        }
        let result = tokio::time::timeout(FRAME_TIMEOUT, async {
            self.stream
                .write_u32(bytes.len() as u32)
                .await
                .map_err(|_| Error::Network)?;
            self.stream
                .write_all(bytes)
                .await
                .map_err(|_| Error::Network)?;
            self.stream.flush().await.map_err(|_| Error::Network)
        })
        .await
        .map_err(|_| Error::Timeout)
        .and_then(|r| r);
        if result.is_err() {
            self.poison();
        }
        result
    }
    pub async fn receive<T: DeserializeOwned>(&mut self) -> Result<T> {
        let bytes = self.receive_frame().await?;
        let result = protocol::decode(&bytes);
        if result.is_err() {
            self.poison();
        }
        result
    }
    pub(crate) async fn receive_frame(&mut self) -> Result<Vec<u8>> {
        if self.failed {
            return Err(Error::Closed);
        }
        let result = tokio::time::timeout(FRAME_TIMEOUT, async {
            let len = self.stream.read_u32().await.map_err(|_| Error::Network)? as usize;
            if len == 0 || len > protocol::MAX_FRAME_BYTES {
                return Err(Error::TooLarge);
            }
            let mut bytes = vec![0; len];
            self.stream
                .read_exact(&mut bytes)
                .await
                .map_err(|_| Error::Network)?;
            Ok(bytes)
        })
        .await
        .map_err(|_| Error::Timeout)
        .and_then(|r| r);
        if result.is_err() {
            self.poison();
        }
        result
    }
    fn poison(&mut self) {
        self.failed = true;
        self.outer.close(1u32.into(), b"protocol closed");
    }
    pub async fn close(&mut self) {
        // QUIC shutdown only queues FIN. Give the final response the same
        // bounded delivery window as a frame before closing its outer channel.
        // A short cleanup timeout must not truncate an in-budget cellular pause.
        if !self.failed {
            let _ = tokio::time::timeout(FRAME_TIMEOUT, async {
                if self.stream.shutdown().await.is_ok() {
                    let _ = self.stream.get_ref().0.writer().stopped().await;
                }
            })
            .await;
        }
        self.failed = true;
        self.outer.close(0u32.into(), b"closed");
    }
}

#[cfg(test)]
mod close_delivery_tests;

#[cfg(test)]
mod server_address_tests;

#[cfg(test)]
mod handshake_failure_tests {
    use super::*;
    #[test]
    fn interrupted_handshake_does_not_claim_an_identity_refusal() {
        assert!(matches!(
            handshake_error(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)),
            Error::Network
        ));
        assert!(matches!(
            handshake_error(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
            Error::Network
        ));
        assert!(matches!(
            handshake_error(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                rustls::Error::NoCertificatesPresented
            )),
            Error::Authentication
        ));
    }
}

#[cfg(test)]
mod relay_probe_tests {
    use super::*;

    /// Exchanges QUIC control traffic on the existing authenticated channel.
    /// This sends no application frame and changes only this connection's
    /// receive credit, from 1 MiB to 1 MiB plus one byte.
    async fn network_change_health(
        endpoint: &PqcEndpoint,
        connection: &PqcConnection,
    ) -> Result<u128> {
        let endpoint_id = endpoint.endpoint_id();
        let channel_id = connection.outer.stable_id();
        let before = connection.outer.stats();
        let before_acks = before
            .frame_rx
            .acks
            .saturating_add(before.frame_rx.path_acks);
        let started = std::time::Instant::now();
        tokio::time::timeout(Duration::from_secs(5), async {
            endpoint.network_change().await;
            connection
                .outer
                .set_receive_window((1024 * 1024 + 1u32).into());
            loop {
                if connection.outer.close_reason().is_some() {
                    return Err(Error::Closed);
                }
                if endpoint.endpoint_id() != endpoint_id
                    || connection.outer.stable_id() != channel_id
                {
                    return Err(Error::Network);
                }
                let after = connection.outer.stats();
                let after_acks = after.frame_rx.acks.saturating_add(after.frame_rx.path_acks);
                if after.frame_tx.max_data > before.frame_tx.max_data && after_acks > before_acks {
                    return Ok(started.elapsed().as_micros());
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .map_err(|_| Error::Timeout)?
    }

    #[tokio::test]
    async fn relay_only_client_refuses_an_empty_relay_policy() {
        let identity = DeviceIdentity::from_seed([93; 32]).unwrap();
        assert!(matches!(
            PqcEndpoint::relay_only_client(&identity, RelayPolicy::direct_only()).await,
            Err(Error::RelayNotAllowed)
        ));
    }

    #[tokio::test]
    async fn network_change_keeps_the_established_pq_channel_live() {
        let server = PqcEndpoint::server(
            &DeviceIdentity::from_seed([91; 32]).unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            "bluefin/connect/1",
        )
        .await
        .unwrap();
        let address = server.server_address().unwrap();
        let accepting = server.clone();
        let accepted = tokio::spawn(async move { accepting.accept().await });
        let client = PqcEndpoint::client(&DeviceIdentity::from_seed([92; 32]).unwrap())
            .await
            .unwrap();
        let mut connection = client.connect_server(&address).await.unwrap();
        let mut remote = accepted.await.unwrap().unwrap();
        let health = network_change_health(&client, &connection).await;
        connection.close().await;
        remote.close().await;
        client.close().await;
        server.close().await;
        assert!(
            health.is_ok(),
            "existing PQ channel lost transport liveness: {health:?}"
        );
    }

    /// Operator-supplied public routing and pin data only. This diagnostic proves
    /// strict PQ reachability through an approved relay without an account,
    /// invitation, application request, or changes to the listener's routing.
    #[tokio::test]
    #[ignore = "live relay proof requires explicit public inputs and its own source-bound Forge run"]
    async fn live_relay_only_pinned_pq_handshake() {
        let mut address: ServerAddress = serde_json::from_str(
            &std::env::var("BLUEFIN_MESH_PROBE_SERVER_ADDRESS")
                .expect("supply the public ServerAddress JSON for the intended listener"),
        )
        .expect("invalid public ServerAddress JSON");
        let relays: Vec<String> = serde_json::from_str(
            &std::env::var("BLUEFIN_MESH_PROBE_APPROVED_RELAYS")
                .expect("supply the independently approved relay URL JSON array"),
        )
        .expect("invalid approved relay URL array");
        let policy = RelayPolicy::allowlist(relays).expect("invalid approved relay policy");
        address.direct_addresses.clear();
        let address = policy
            .permitted_routes(&address)
            .expect("the intended listener must have an approved relay route");
        tls::provider().expect("strict PQ provider is unavailable");
        let identity = DeviceIdentity::generate().expect("ephemeral probe identity unavailable");
        let endpoint = PqcEndpoint::relay_only_client(&identity, policy)
            .await
            .expect("relay-only diagnostic endpoint could not bind");
        let started = std::time::Instant::now();
        let result = tokio::time::timeout(Duration::from_secs(30), async {
            if !endpoint.endpoint.bound_sockets().is_empty() {
                return Err(Error::Network);
            }
            let mut connection = endpoint.connect_server(&address).await?;
            let peer = connection.remote_endpoint();
            let elapsed_us = started.elapsed().as_micros();
            // The path snapshot is actor-published. Wait briefly for its first
            // observation, without enabling any IP transport or sending a frame.
            let relay_only = tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    let observed = {
                        let paths = connection.outer.paths();
                        if paths.iter().any(|path| !path.is_relay()) {
                            return false;
                        }
                        paths.iter().any(|path| path.is_relay())
                    };
                    if observed {
                        return true;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap_or(false);
            let health = if relay_only {
                network_change_health(&endpoint, &connection).await
            } else {
                Err(Error::Network)
            };
            let still_relay_only = {
                let paths = connection.outer.paths();
                paths.iter().any(|path| path.is_relay()) && paths.iter().all(|path| path.is_relay())
            };
            connection.close().await;
            let recovery_us = health?;
            if !still_relay_only {
                return Err(Error::Network);
            }
            Ok((peer, elapsed_us, recovery_us))
        })
        .await
        .map_err(|_| Error::Timeout)
        .and_then(|value| value);
        // Never cancel the close future: Iroh's close owner must finish even if
        // the handshake or path proof failed. The Forge job bounds this process.
        endpoint.close().await;
        match result {
            Ok((peer, elapsed_us, recovery_us)) => eprintln!(
                "mesh_relay_probe transport=relay_only pq_handshake=ok peer={peer} elapsed_us={elapsed_us} network_change=same_channel_live recovery_us={recovery_us}"
            ),
            Err(error) => panic!("relay-only pinned PQ handshake failed: {error:?}"),
        }
    }
}
