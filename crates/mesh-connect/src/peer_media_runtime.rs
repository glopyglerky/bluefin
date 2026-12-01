//! Foreground, one-owner reads of a single locally owned media resource.
//! A recipient profile is approved out of band by the local owner. A share
//! address or grant ID alone is insufficient to authorize any read.

use super::{DeviceIdentity, PqcConnection, PqcEndpoint, RelayPolicy};
use crate::{
    Error, Result, ServerAddress, protocol,
    resource_grant::{Grant, Liveness, Scope, Subject, authorize},
};
#[cfg(target_arch = "wasm32")]
use n0_future::{
    task::{JoinHandle, JoinSet, spawn},
    time::{Instant, sleep_until, timeout},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
#[cfg(not(target_arch = "wasm32"))]
use std::net::SocketAddr;
use std::{future::Future, sync::Arc, time::Duration};
use subtle::ConstantTimeEq;
use tokio::sync::Mutex;
#[cfg(not(target_arch = "wasm32"))]
use tokio::{
    task::{JoinHandle, JoinSet, spawn},
    time::{Instant, sleep_until, timeout},
};

const SERVICE: &str = "bluefin/peer-media/1";
pub const MAX_READ: usize = protocol::MAX_FRAME_BYTES - 1;
const MAX_CONNECTIONS: usize = 4;
const SEND_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_LIFETIME: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipient {
    endpoint_id: [u8; 32],
    certificate_sha256: [u8; 32],
}

impl Recipient {
    /// The local standalone principal is derived from this device's PQ key.
    /// It is independent of any NAS account, bearer token, or relay identity.
    pub fn from_device(device: &DeviceIdentity) -> Result<Self> {
        Ok(Self {
            endpoint_id: device.listener_endpoint_id()?,
            certificate_sha256: device.certificate_sha256(),
        })
    }

    /// Construct only after the application has matched this exact saved peer.
    /// This value selects a recipient; it grants no resource by itself.
    pub fn from_linked_peer(peer: crate::device_link::Peer) -> Result<Self> {
        if peer.endpoint_id == [0; 32] || peer.certificate_sha256 == [0; 32] {
            return Err(Error::InvalidFields);
        }
        Ok(Self {
            endpoint_id: peer.endpoint_id,
            certificate_sha256: peer.certificate_sha256,
        })
    }

    fn subject(self) -> Subject {
        let mut hash = Sha256::new();
        hash.update(b"bluefin/standalone-media-principal/v1\0");
        hash.update(self.certificate_sha256);
        Subject {
            account: hash.finalize().into(),
            endpoint: self.endpoint_id,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Share {
    pub address: ServerAddress,
    grant_id: [u8; 32],
}

impl Share {
    /// Validate a typed media grant without treating its address as authority.
    pub fn validate(&self) -> Result<()> {
        self.address.validate()?;
        if self.address.service != SERVICE || self.grant_id == [0; 32] {
            return Err(Error::InvalidFields);
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    grant_id: [u8; 32],
    offset: u64,
    count: usize,
}

#[cfg(not(target_arch = "wasm32"))]
type Reader = dyn Fn(u64, &mut [u8]) -> std::io::Result<usize> + Send + Sync;
#[cfg(target_arch = "wasm32")]
type Reader =
    dyn Fn(u64, usize) -> std::pin::Pin<Box<dyn Future<Output = std::io::Result<Vec<u8>>>>>;

struct Authority {
    grant: Grant,
    owner: Subject,
    started: Instant,
    deadline: Instant,
    live: Mutex<Liveness>,
    read: Box<Reader>,
}

pub struct PeerMediaHost {
    share: Share,
    endpoint: PqcEndpoint,
    authority: Arc<Authority>,
    worker: JoinHandle<()>,
}

impl PeerMediaHost {
    /// The caller must supply a current independent ownership lookup and a
    /// reader over exactly that local resource. Readers must be bounded local
    /// reads, with no network calls or catalog lookups under the grant fence.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn start(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
        approved: Recipient,
        resource: [u8; 32],
        lifetime: Duration,
        read: impl Fn(u64, &mut [u8]) -> std::io::Result<usize> + Send + Sync + 'static,
    ) -> Result<Self> {
        validate_input(approved, resource, lifetime)?;
        let endpoint = PqcEndpoint::bind_server(identity, bind, relays, SERVICE).await?;
        Self::start_endpoint(
            identity,
            endpoint,
            approved,
            resource,
            lifetime,
            Box::new(read),
        )
        .await
    }

    /// Browser files are read asynchronously in bounded slices. The supplied
    /// reader must retain exactly the explicitly selected local File/Blob,
    /// never a provider URL, peer cache or network fetch.
    #[cfg(target_arch = "wasm32")]
    pub async fn start<F>(
        identity: &DeviceIdentity,
        relays: Vec<String>,
        approved: Recipient,
        resource: [u8; 32],
        lifetime: Duration,
        read: impl Fn(u64, usize) -> F + 'static,
    ) -> Result<Self>
    where
        F: Future<Output = std::io::Result<Vec<u8>>> + 'static,
    {
        validate_input(approved, resource, lifetime)?;
        let endpoint = PqcEndpoint::device_server(identity, relays, SERVICE).await?;
        Self::start_endpoint(
            identity,
            endpoint,
            approved,
            resource,
            lifetime,
            Box::new(move |offset, count| Box::pin(read(offset, count))),
        )
        .await
    }

    async fn start_endpoint(
        identity: &DeviceIdentity,
        endpoint: PqcEndpoint,
        approved: Recipient,
        resource: [u8; 32],
        lifetime: Duration,
        read: Box<Reader>,
    ) -> Result<Self> {
        let prepared = async {
            let owner = Recipient::from_device(identity)?.subject();
            let mut grant_id = [0; 32];
            getrandom::fill(&mut grant_id).map_err(|_| Error::Randomness)?;
            if grant_id == [0; 32] {
                return Err(Error::Randomness);
            }
            let address = endpoint.ready_peer_address().await?;
            Ok((owner, grant_id, address))
        }
        .await;
        let (owner, grant_id, address) = match prepared {
            Ok(value) => value,
            Err(error) => {
                endpoint.close().await;
                return Err(error);
            }
        };
        let started = Instant::now();
        let authority = Arc::new(Authority {
            grant: Grant {
                id: grant_id,
                issuer: owner,
                subject: approved.subject(),
                resource,
                scope: Scope::MediaRead,
                generation: 1,
                not_before_ms: 0,
                expires_ms: lifetime.as_millis() as u64,
            },
            owner,
            started,
            deadline: started + lifetime,
            live: Mutex::new(Liveness::Active { generation: 1 }),
            read,
        });
        let worker = spawn(serve(endpoint.clone(), authority.clone()));
        Ok(Self {
            share: Share { address, grant_id },
            endpoint,
            authority,
            worker,
        })
    }

    pub fn share(&self) -> &Share {
        &self.share
    }

    /// Selects this owned host for revocation without exposing mutable grant state.
    /// Matching the identifier does not authorize any media read.
    pub fn matches_grant(&self, grant_id: &[u8; 32]) -> bool {
        bool::from(self.share.grant_id.ct_eq(grant_id))
    }

    pub fn is_active(&self) -> bool {
        !self.worker.is_finished() && Instant::now() < self.authority.deadline
    }

    pub async fn revoke(mut self) {
        *self.authority.live.lock().await = Liveness::Revoked;
        self.endpoint.close().await;
        let _ = (&mut self.worker).await;
    }
}

impl Drop for PeerMediaHost {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

async fn serve(endpoint: PqcEndpoint, authority: Arc<Authority>) {
    let mut tasks = JoinSet::new();
    let deadline = sleep_until(authority.deadline);
    let mut deadline = std::pin::pin!(deadline);
    enum Event {
        Expired,
        Completed,
        Incoming(Box<Result<super::PendingConnection>>),
    }
    loop {
        let incoming = endpoint.incoming();
        let mut incoming = std::pin::pin!(incoming);
        let event = std::future::poll_fn(|cx| {
            if deadline.as_mut().poll(cx).is_ready() {
                return std::task::Poll::Ready(Event::Expired);
            }
            if !tasks.is_empty() {
                let completed = tasks.join_next();
                let mut completed = std::pin::pin!(completed);
                if completed.as_mut().poll(cx).is_ready() {
                    return std::task::Poll::Ready(Event::Completed);
                }
            }
            incoming
                .as_mut()
                .poll(cx)
                .map(|incoming| Event::Incoming(Box::new(incoming)))
        })
        .await;
        match event {
            Event::Expired => break,
            Event::Completed => (),
            Event::Incoming(incoming) => {
                let Ok(incoming) = *incoming else { break };
                if tasks.len() >= MAX_CONNECTIONS {
                    incoming.refuse();
                    continue;
                }
                let authority = Arc::clone(&authority);
                tasks.spawn(async move {
                    if let Ok(mut connection) = incoming.authenticate().await {
                        let _ = serve_reads(&mut connection, &authority).await;
                        connection.close().await;
                    }
                });
            }
        }
    }
    tasks.shutdown().await;
    endpoint.close().await;
}

async fn serve_reads(connection: &mut PqcConnection, authority: &Authority) -> Result<()> {
    let peer = Recipient {
        endpoint_id: *connection.outer.remote_id().as_bytes(),
        certificate_sha256: connection
            .peer_device()
            .ok_or(Error::Authentication)?
            .certificate_sha256(),
    }
    .subject();
    loop {
        let request: Read = connection.receive().await?;
        // A revoke waits for this bounded emission before returning. Subsequent
        // reads cannot emit bytes. The deadline cancels a send still in flight.
        let live = authority.live.lock().await;
        let now_ms = authority.started.elapsed().as_millis() as u64;
        let allowed = bool::from(request.grant_id.ct_eq(&authority.grant.id))
            && request.count > 0
            && request.count <= MAX_READ
            && request.offset.checked_add(request.count as u64).is_some()
            && authorize(
                Some(&authority.grant),
                authority.owner,
                peer,
                authority.grant.resource,
                Scope::MediaRead,
                now_ms,
                *live,
            );
        let mut frame = vec![0];
        if allowed {
            frame.resize(request.count + 1, 0);
            #[cfg(not(target_arch = "wasm32"))]
            match (authority.read)(request.offset, &mut frame[1..]) {
                Ok(n) if n > 0 && n <= request.count => {
                    frame[0] = 1;
                    frame.truncate(n + 1);
                }
                _ => frame.truncate(1),
            }
            #[cfg(target_arch = "wasm32")]
            match timeout(
                SEND_TIMEOUT,
                (authority.read)(request.offset, request.count),
            )
            .await
            {
                Ok(Ok(bytes)) if !bytes.is_empty() && bytes.len() <= request.count => {
                    frame.truncate(1);
                    frame[0] = 1;
                    frame.extend_from_slice(&bytes);
                }
                _ => frame.truncate(1),
            }
        }
        // A local browser slice may have yielded, and a native file read may
        // have blocked. Never poll a positive send with an already expired
        // deadline: a zero timeout can still poll an immediately ready future.
        if frame[0] == 1
            && (Instant::now() >= authority.deadline
                || !authorize(
                    Some(&authority.grant),
                    authority.owner,
                    peer,
                    authority.grant.resource,
                    Scope::MediaRead,
                    authority.started.elapsed().as_millis() as u64,
                    *live,
                ))
        {
            return Err(Error::Expired);
        }
        let deadline = (Instant::now() + SEND_TIMEOUT).min(authority.deadline);
        timeout(
            deadline.saturating_duration_since(Instant::now()),
            connection.send_frame(&frame),
        )
        .await
        .map_err(|_| Error::Timeout)??;
        drop(live);
        if frame[0] == 0 {
            // Exit after the client receives the denial or a short drain. An
            // immediate outer QUIC close could discard the queued frame.
            let _ = timeout(SEND_TIMEOUT, connection.receive::<Read>()).await;
            return Err(Error::Authentication);
        }
    }
}

pub struct PeerMediaReader {
    endpoint: PqcEndpoint,
    connection: PqcConnection,
    grant_id: [u8; 32],
    address: ServerAddress,
    owns_endpoint: bool,
}

impl PeerMediaReader {
    pub async fn connect(
        identity: &DeviceIdentity,
        policy: RelayPolicy,
        share: &Share,
    ) -> Result<Self> {
        share.validate()?;
        #[cfg(not(target_arch = "wasm32"))]
        let endpoint = PqcEndpoint::client_with_policy(identity, policy).await?;
        #[cfg(target_arch = "wasm32")]
        let endpoint = PqcEndpoint::device_client_with_policy(identity, policy).await?;
        let connection = match endpoint.connect_server(&share.address).await {
            Ok(connection) => connection,
            Err(error) => {
                endpoint.close().await;
                return Err(error);
            }
        };
        Ok(Self {
            endpoint,
            connection,
            grant_id: share.grant_id,
            address: share.address.clone(),
            owns_endpoint: true,
        })
    }

    /// Open another bounded read stream on this exact recipient endpoint and
    /// immutable grant. Closing it never closes its factory or sibling stream.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn fork(&self) -> Result<Self> {
        let connection = self.endpoint.connect_server(&self.address).await?;
        Ok(Self {
            endpoint: self.endpoint.clone(),
            connection,
            grant_id: self.grant_id,
            address: self.address.clone(),
            owns_endpoint: false,
        })
    }

    /// Immediately interrupt a browser read when its local playback owner stops.
    #[cfg(target_arch = "wasm32")]
    pub fn cancel_handle(&self) -> super::CancelHandle {
        self.connection.cancel_handle()
    }

    pub async fn read(&mut self, offset: u64, count: usize) -> Result<Vec<u8>> {
        if self.address.service != SERVICE
            || count == 0
            || count > MAX_READ
            || offset.checked_add(count as u64).is_none()
        {
            return Err(Error::InvalidFields);
        }
        self.connection
            .send(&Read {
                grant_id: self.grant_id,
                offset,
                count,
            })
            .await?;
        let mut frame = self.connection.receive_frame().await?;
        if frame.first() != Some(&1) || frame.len() <= 1 || frame.len() > count + 1 {
            self.connection.poison();
            return Err(Error::Authentication);
        }
        frame.remove(0);
        Ok(frame)
    }

    pub async fn close(mut self) {
        self.connection.close().await;
        if self.owns_endpoint {
            self.endpoint.close().await;
        }
    }
}

fn validate_input(approved: Recipient, resource: [u8; 32], lifetime: Duration) -> Result<()> {
    if lifetime.as_millis() == 0
        || lifetime > MAX_LIFETIME
        || approved.certificate_sha256 == [0; 32]
        || approved.endpoint_id == [0; 32]
        || resource == [0; 32]
    {
        return Err(Error::InvalidFields);
    }
    Ok(())
}
