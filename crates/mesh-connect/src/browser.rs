//! Browser iroh transport with the same strict pinned PQ inner TLS profile.
//! The outer transport is relay-only. No certificate bypass, public discovery,
//! default relay, or HTTP credential fallback is provided.
#[path = "approval_return_runtime.rs"]
pub mod approval_return;
#[path = "device_link_runtime.rs"]
pub mod device_link;
#[path = "native/identity.rs"]
mod identity;
#[path = "native/installation.rs"]
mod installation;
#[cfg(feature = "mesh-protocols")]
#[path = "native/mesh_blobs.rs"]
pub mod mesh_blobs;
#[cfg(feature = "mesh-protocols")]
#[path = "native/mesh_gossip.rs"]
pub mod mesh_gossip;
#[cfg(feature = "mesh-protocols")]
#[path = "native/mesh_protocol_platform.rs"]
mod mesh_protocol_platform;
#[cfg(feature = "mesh-protocols")]
#[path = "native/mesh_runtime.rs"]
pub mod mesh_runtime;
#[path = "peer_media_runtime.rs"]
pub mod peer_media;
#[path = "native/tls.rs"]
mod tls;
pub use identity::{DeviceIdentity, verify_signature};

use crate::{
    ConnectInvite, Error, Result, ServerAddress,
    capsule::{canonical_relay, validate_service},
    protocol,
};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl, Watcher};
use n0_future::time::{SystemTime, timeout};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);
const FRAME_TIMEOUT: Duration = Duration::from_secs(30);
type QuicIo = tokio::io::Join<iroh::endpoint::RecvStream, iroh::endpoint::SendStream>;

fn handshake_error(error: std::io::Error) -> Error {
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

/// The trusted HTTPS application's independent relay policy. An invitation
/// supplies routing hints only and cannot populate this allowlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayPolicy {
    allowed: BTreeSet<String>,
}
impl RelayPolicy {
    pub fn allowlist(urls: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut allowed = BTreeSet::new();
        for url in urls {
            allowed.insert(canonical_relay(&url)?);
            if allowed.len() > 16 {
                return Err(Error::TooLarge);
            }
        }
        if allowed.is_empty() {
            return Err(Error::RelayNotAllowed);
        }
        Ok(Self { allowed })
    }

    fn mode(&self) -> Result<RelayMode> {
        let urls = self
            .allowed
            .iter()
            .map(|url| url.parse::<RelayUrl>().map_err(|_| Error::InvalidFields))
            .collect::<Result<Vec<_>>>()?;
        Ok(RelayMode::custom(urls))
    }

    fn peer(&self, address: &ServerAddress) -> Result<EndpointAddr> {
        address.validate()?;
        let id =
            EndpointId::from_bytes(&address.endpoint_id).map_err(|_| Error::InvalidIdentity)?;
        let mut peer = EndpointAddr::new(id);
        let mut admitted = 0;
        for url in address
            .relay_urls
            .iter()
            .filter(|url| self.allowed.contains(*url))
        {
            peer = peer.with_relay_url(url.parse().map_err(|_| Error::InvalidFields)?);
            admitted += 1;
        }
        // Browsers have no direct UDP path. Do not spend the invitation if its
        // only routes are direct or outside the application allowlist.
        if admitted == 0 {
            return Err(Error::RelayNotAllowed);
        }
        Ok(peer)
    }

    pub fn permits(&self, address: &ServerAddress) -> Result<()> {
        self.peer(address).map(|_| ())
    }
}

#[derive(Debug)]
struct BrowserClock;
impl rustls::time_provider::TimeProvider for BrowserClock {
    fn current_time(&self) -> Option<rustls::pki_types::UnixTime> {
        let duration = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?;
        Some(rustls::pki_types::UnixTime::since_unix_epoch(duration))
    }
}

pub fn now_ms() -> Result<u64> {
    let duration = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| Error::Expired)?;
    duration.as_millis().try_into().map_err(|_| Error::Expired)
}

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
    pub async fn client_with_policy(
        identity: &DeviceIdentity,
        relay_policy: RelayPolicy,
    ) -> Result<Self> {
        tls::provider()?;
        // Account tabs do not own the exclusive installation identity lease.
        // Keep their outer identity ephemeral; the inner PQ identity is pinned.
        let lease =
            installation::acquire(iroh::SecretKey::generate(), &relay_policy, None, true, None)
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

    /// A standalone device-link owner must hold the platform's exclusive
    /// identity lease for this endpoint's entire lifetime. Account tabs keep
    /// using the separate ephemeral client above.
    pub async fn device_client_with_policy(
        identity: &DeviceIdentity,
        policy: RelayPolicy,
    ) -> Result<Self> {
        Self::device_endpoint(identity, policy, None).await
    }
    async fn device_server(
        identity: &DeviceIdentity,
        relays: Vec<String>,
        service: &str,
    ) -> Result<Self> {
        if relays.len() > 2 {
            return Err(Error::InvalidFields);
        }
        validate_service(service)?;
        Self::device_endpoint(identity, RelayPolicy::allowlist(relays)?, Some(service)).await
    }
    async fn device_endpoint(
        identity: &DeviceIdentity,
        relay_policy: RelayPolicy,
        service: Option<&str>,
    ) -> Result<Self> {
        tls::provider()?;
        let server_config = match service {
            Some(service) => {
                let mut config = (*tls::server(identity, service)?).clone();
                config.time_provider = Arc::new(BrowserClock);
                Some(Arc::new(config))
            }
            None => None,
        };
        let lease =
            installation::acquire(identity.iroh_secret()?, &relay_policy, None, true, service)
                .await?;
        let endpoint = lease.endpoint();
        Ok(Self {
            endpoint,
            lease,
            identity: identity.clone(),
            relay_policy,
            service: service.map(str::to_owned),
            server_config,
        })
    }
    async fn ready_peer_address(&self) -> Result<ServerAddress> {
        if self.is_closed() {
            return Err(Error::Closed);
        }
        // A browser has no UDP route. It must have an approved registered relay
        // before presenting a code that another installation can reach.
        timeout(HANDSHAKE_TIMEOUT, self.endpoint.online())
            .await
            .map_err(|_| Error::Timeout)?;
        let relay_urls = self
            .endpoint
            .home_relay_status()
            .get()
            .into_iter()
            .filter(|relay| relay.is_connected())
            .map(|relay| relay.url().to_string())
            .filter(|url| self.relay_policy.allowed.contains(url))
            .take(2)
            .collect::<Vec<_>>();
        if relay_urls.is_empty() {
            return Err(Error::RelayNotAllowed);
        }
        let address = ServerAddress {
            endpoint_id: self.endpoint_id(),
            server_certificate_sha256: self.identity.certificate_sha256(),
            service: self.service.clone().ok_or(Error::ServiceMismatch)?,
            relay_urls,
            direct_addresses: Vec::new(),
        };
        address.validate()?;
        Ok(address)
    }
    /// Reserves an unverified connection before beginning its bounded handshake.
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

    /// Outer routing identity for a private relay bootstrap request. This is
    /// not the inner PQ device identity and grants no account authority.
    pub fn endpoint_id(&self) -> [u8; 32] {
        *self.endpoint.id().as_bytes()
    }
    pub fn is_closed(&self) -> bool {
        self.lease.is_closed()
    }

    pub fn certificate_sha256(&self) -> [u8; 32] {
        self.identity.certificate_sha256()
    }

    /// A saved descriptor retains the installation's admitted relay routes
    /// across reconnects. New listeners first await live relay registration.
    pub fn server_address(&self) -> Result<ServerAddress> {
        if self.is_closed() {
            return Err(Error::Closed);
        }
        let address = ServerAddress {
            endpoint_id: self.endpoint_id(),
            server_certificate_sha256: self.certificate_sha256(),
            service: self.service.clone().ok_or(Error::ServiceMismatch)?,
            relay_urls: self.relay_policy.allowed.iter().cloned().collect(),
            direct_addresses: Vec::new(),
        };
        address.validate()?;
        Ok(address)
    }

    pub async fn connect(&self, invite: &ConnectInvite) -> Result<PqcConnection> {
        invite.validate_at(now_ms()?)?;
        self.connect_server(&invite.server_address()).await
    }

    pub async fn connect_server(&self, address: &ServerAddress) -> Result<PqcConnection> {
        if self.is_closed() {
            return Err(Error::Closed);
        }
        let peer = self.relay_policy.peer(address)?;
        let id =
            EndpointId::from_bytes(&address.endpoint_id).map_err(|_| Error::InvalidIdentity)?;
        let mut config = (*tls::client(
            &self.identity,
            address.server_certificate_sha256,
            &address.service,
        )?)
        .clone();
        config.time_provider = Arc::new(BrowserClock);
        let future = async {
            let outer = self
                .endpoint
                .connect(peer, address.service.as_bytes())
                .await
                .map_err(|_| Error::Network)?;
            if outer.remote_id() != id || outer.alpn() != address.service.as_bytes() {
                outer.close(1u32.into(), b"authentication failed");
                return Err(Error::Authentication);
            }
            let owner = self.lease.track(&outer)?;
            let (send, recv) = outer.open_bi().await.map_err(|_| Error::Network)?;
            let name = rustls::pki_types::ServerName::try_from(tls::SERVER_NAME)
                .map_err(|_| Error::InvalidIdentity)?;
            let stream = TlsConnector::from(Arc::new(config))
                .connect(name, tokio::io::join(recv, send))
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
        timeout(HANDSHAKE_TIMEOUT, future)
            .await
            .map_err(|_| Error::Timeout)?
    }

    /// Wake relay registration and path recovery after a browser online,
    /// foreground or Network Information event. Pins and relay policy stay fixed.
    pub async fn network_change(&self) {
        self.endpoint.network_change().await;
    }

    pub async fn close(&self) {
        self.lease.close().await;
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
        timeout(HANDSHAKE_TIMEOUT, future)
            .await
            .map_err(|_| Error::Timeout)?
    }
}

#[derive(Clone)]
pub struct CancelHandle {
    outer: iroh::endpoint::Connection,
}
impl CancelHandle {
    pub fn cancel(&self) {
        self.outer.close(0u32.into(), b"canceled");
    }
}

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
    pub fn remote_endpoint(&self) -> String {
        self.outer.remote_id().to_string()
    }

    pub fn peer_device(&self) -> Option<&AuthenticatedDevice> {
        self.peer_device.as_ref()
    }
    pub fn is_closed(&self) -> bool {
        self.failed || self.outer.close_reason().is_some()
    }
    pub fn binding(&self) -> [u8; 32] {
        self.binding
    }
    pub fn cancel_handle(&self) -> CancelHandle {
        CancelHandle {
            outer: self.outer.clone(),
        }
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
        let result = timeout(FRAME_TIMEOUT, async {
            self.stream
                .write_u32(bytes.len() as u32)
                .await
                .map_err(handshake_error)?;
            self.stream
                .write_all(bytes)
                .await
                .map_err(handshake_error)?;
            self.stream.flush().await.map_err(handshake_error)
        })
        .await
        .map_err(|_| Error::Timeout)
        .and_then(|result| result);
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
        let result = timeout(FRAME_TIMEOUT, async {
            let length = self.stream.read_u32().await.map_err(handshake_error)? as usize;
            if length == 0 || length > protocol::MAX_FRAME_BYTES {
                return Err(Error::TooLarge);
            }
            let mut bytes = vec![0; length];
            self.stream
                .read_exact(&mut bytes)
                .await
                .map_err(handshake_error)?;
            Ok(bytes)
        })
        .await
        .map_err(|_| Error::Timeout)
        .and_then(|result| result);
        if result.is_err() {
            self.poison();
        }
        result
    }
    fn poison(&mut self) {
        self.failed = true;
        self.outer.close(1u32.into(), b"protocol closed");
    }
    pub fn abort(&mut self) {
        self.poison();
    }
    pub async fn close(&mut self) {
        // Preserve the final framed receipt before releasing this lease's
        // channel. Browser and native peers use the same bounded drain.
        if !self.failed {
            let _ = timeout(Duration::from_secs(2), async {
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
impl Drop for PqcConnection {
    fn drop(&mut self) {
        // Aborted browser work must not keep an unobserved stream active.
        self.outer.close(0u32.into(), b"released");
    }
}
