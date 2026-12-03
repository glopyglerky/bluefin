//! Iroh Blobs' Bao proofs over Bluefin's pinned post-quantum channel.
//!
//! A blob hash, paired device, or gossip topic is never a read capability. The
//! local application explicitly issues a recipient-specific grant. Each range
//! is checked under the same lock as revocation, including the response send.
//! No stock QUIC provider is exposed: push, observe and get-many are rejected.
//! The supplied store belongs to the application; this service cannot accept
//! remote writes. `fetch_range` imports only requested, verified Bao ranges.

use super::mesh_protocol_platform::{
    Duration, JoinHandle, JoinSet, SystemTime, UNIX_EPOCH, interval, spawn, start_endpoint, timeout,
};
use super::{DeviceIdentity, PqcConnection, PqcEndpoint};
use crate::{Error, Result, ServerAddress, device_link::Peer};
use iroh_blobs::{
    Hash,
    api::Store,
    api::proto::BlobStatus,
    protocol::{ChunkRanges, ChunkRangesExt},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tokio::sync::{Mutex, Semaphore};

pub const SERVICE: &str = "bluefin/blobs/1";
/// Match Iroh Blobs' proof group. Large files never require a full-file buffer.
pub const RANGE_BYTES: u64 = 16 * 1024;
const MAX_GRANTS: usize = 1024;
const MAX_CONNECTIONS: usize = 8;
// Match the runtime's four outbound transfers while preserving room for a
// different peer. The outer routing identity is only a resource-limit key.
const MAX_CONNECTIONS_PER_PEER: usize = 4;

type PeerCounts = Arc<StdMutex<BTreeMap<[u8; 32], usize>>>;

struct PeerSlot {
    counts: PeerCounts,
    peer: [u8; 32],
}

impl PeerSlot {
    fn acquire(counts: &PeerCounts, peer: [u8; 32]) -> Option<Self> {
        let mut active = counts.lock().ok()?;
        let count = active.entry(peer).or_default();
        if *count >= MAX_CONNECTIONS_PER_PEER {
            return None;
        }
        *count += 1;
        Some(Self {
            counts: counts.clone(),
            peer,
        })
    }
}

impl Drop for PeerSlot {
    fn drop(&mut self) {
        if let Ok(mut active) = self.counts.lock() {
            if let Some(count) = active.get_mut(&self.peer) {
                *count -= 1;
                if *count == 0 {
                    active.remove(&self.peer);
                }
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlobShare {
    pub address: ServerAddress,
    pub grant_id: [u8; 32],
    pub hash: [u8; 32],
    pub size: u64,
    pub expires_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrantStatus {
    pub grant_id: [u8; 32],
    pub peer: Peer,
    pub hash: [u8; 32],
    pub size: u64,
    pub expires_ms: u64,
    pub remaining_bytes: u64,
}

impl BlobShare {
    pub fn validate(&self) -> Result<()> {
        self.address.validate()?;
        if self.address.service != SERVICE || self.grant_id == [0; 32] {
            return Err(Error::InvalidFields);
        }
        if now_ms()? >= self.expires_ms {
            return Err(Error::Expired);
        }
        Ok(())
    }
}

struct Access {
    peer: Peer,
    hash: Hash,
    size: u64,
    expires_ms: u64,
    remaining_bytes: AtomicU64,
    active: AtomicBool,
    fence: Mutex<()>,
}

type Grants = Arc<Mutex<BTreeMap<[u8; 32], Arc<Access>>>>;

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Get {
        grant_id: [u8; 32],
        hash: [u8; 32],
        offset: u64,
    },
    GetMany,
    Observe,
    Push,
}

/// One installation's blob service, with independently revocable recipients.
/// Applications reconstitute grants only from their own trusted durable policy.
pub struct BlobService {
    endpoint: PqcEndpoint,
    store: Store,
    grants: Grants,
    worker: Option<JoinHandle<()>>,
}

impl BlobService {
    pub async fn start(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
        store: Store,
    ) -> Result<Self> {
        let endpoint = start_endpoint(identity, bind, relays, SERVICE).await?;
        let grants = Arc::new(Mutex::new(BTreeMap::new()));
        let worker = spawn(serve(endpoint.clone(), store.clone(), grants.clone()));
        Ok(Self {
            endpoint,
            store,
            grants,
            worker: Some(worker),
        })
    }

    pub fn address(&self) -> Result<ServerAddress> {
        self.endpoint.server_address()
    }

    pub async fn grants(&self) -> Vec<GrantStatus> {
        let now = now_ms().unwrap_or(u64::MAX);
        self.grants
            .lock()
            .await
            .iter()
            .filter(|(_, access)| access.active.load(Ordering::Acquire) && access.expires_ms > now)
            .map(|(id, access)| GrantStatus {
                grant_id: *id,
                peer: access.peer,
                hash: *access.hash.as_bytes(),
                size: access.size,
                expires_ms: access.expires_ms,
                remaining_bytes: access.remaining_bytes.load(Ordering::Acquire),
            })
            .collect()
    }

    pub async fn fetch_range(
        &self,
        share: &BlobShare,
        offset: u64,
        store: &Store,
        max_blob_bytes: u64,
    ) -> Result<Vec<u8>> {
        fetch_range(&self.endpoint, share, offset, store, max_blob_bytes).await
    }

    /// Prove the saved PQ identity over an actually observed advertised IP
    /// path. A successful fallback through an old relay is not LAN evidence.
    pub(crate) async fn probe_direct_route(
        &self,
        address: &ServerAddress,
    ) -> Result<Vec<SocketAddr>> {
        let mut direct = address.clone();
        direct.relay_urls.clear();
        // The advertisement identifies the installation. Probe its sibling
        // blob service so LAN recovery does not require notification consent.
        // Possession of this PQ channel still conveys no blob read grant.
        direct.service = SERVICE.to_owned();
        direct.validate()?;
        let mut connection = self.endpoint.connect_server(&direct).await?;
        let result = timeout(Duration::from_millis(500), async {
            let mut clock = interval(Duration::from_millis(10));
            loop {
                let mut observed: Vec<_> = connection
                    .outer
                    .paths()
                    .iter()
                    .filter_map(|path| match path.remote_addr() {
                        iroh::TransportAddr::Ip(address)
                            if direct.direct_addresses.contains(address) =>
                        {
                            Some(*address)
                        }
                        _ => None,
                    })
                    .collect();
                observed.sort();
                observed.dedup();
                if !observed.is_empty() {
                    return observed;
                }
                clock.tick().await;
            }
        })
        .await
        .map_err(|_| Error::Timeout);
        // No application request or grant was sent. Retire only this probe's
        // channel; the installation's protocol leases remain available.
        connection.abort();
        result
    }

    /// Must be called only after the local resource owner approves this exact
    /// peer and hash. Pairing never calls this method automatically.
    pub async fn grant(
        &self,
        peer: Peer,
        hash: [u8; 32],
        expires_ms: u64,
        transfer_budget_bytes: u64,
    ) -> Result<BlobShare> {
        if peer.endpoint_id == [0; 32]
            || peer.certificate_sha256 == [0; 32]
            || expires_ms <= now_ms()?
            || transfer_budget_bytes == 0
        {
            return Err(Error::InvalidFields);
        }
        let hash = Hash::from(hash);
        let BlobStatus::Complete { size } = self
            .store
            .blobs()
            .status(hash)
            .await
            .map_err(|_| Error::Closed)?
        else {
            return Err(Error::InvalidFields);
        };
        let mut grants = self.grants.lock().await;
        let now = now_ms().unwrap_or(u64::MAX);
        grants.retain(|_, grant| {
            if grant.active.load(Ordering::Acquire) && grant.expires_ms > now {
                return true;
            }
            grant.active.store(false, Ordering::Release);
            // Keep retirement visible until every already admitted send has
            // drained. A concurrent revoke must find the same send fence.
            grant.fence.try_lock().is_err()
        });
        if grants.len() >= MAX_GRANTS {
            return Err(Error::TooLarge);
        }
        let mut id = [0u8; 32];
        getrandom::fill(&mut id).map_err(|_| Error::Randomness)?;
        if id == [0; 32] || grants.contains_key(&id) {
            return Err(Error::Randomness);
        }
        let share = BlobShare {
            address: self.endpoint.server_address()?,
            grant_id: id,
            hash: *hash.as_bytes(),
            size,
            expires_ms,
        };
        grants.insert(
            id,
            Arc::new(Access {
                peer,
                hash,
                size,
                expires_ms,
                remaining_bytes: AtomicU64::new(transfer_budget_bytes),
                active: AtomicBool::new(true),
                fence: Mutex::new(()),
            }),
        );
        Ok(share)
    }

    /// When this returns, no future range can pass this grant's fence. Bytes
    /// already delivered cannot be recalled from the recipient's own store.
    pub async fn revoke(&self, grant_id: [u8; 32]) -> bool {
        let grant = self.grants.lock().await.get(&grant_id).cloned();
        let Some(grant) = grant else {
            return false;
        };
        grant.active.store(false, Ordering::Release);
        self.finish_retirement(grant_id, &grant).await;
        true
    }

    pub async fn revoke_peer(&self, endpoint_id: [u8; 32]) {
        let retired = {
            let grants = self.grants.lock().await;
            grants
                .iter()
                .filter(|(_, grant)| grant.peer.endpoint_id == endpoint_id)
                .map(|(id, grant)| {
                    grant.active.store(false, Ordering::Release);
                    (*id, grant.clone())
                })
                .collect::<Vec<_>>()
        };
        for (id, grant) in retired {
            self.finish_retirement(id, &grant).await;
        }
    }

    async fn finish_retirement(&self, id: [u8; 32], grant: &Arc<Access>) {
        let _fence = grant.fence.lock().await;
        let mut grants = self.grants.lock().await;
        if grants
            .get(&id)
            .is_some_and(|current| Arc::ptr_eq(current, grant))
        {
            grants.remove(&id);
        }
    }

    pub async fn shutdown(mut self) {
        self.stop().await;
        if let Some(worker) = self.worker.take() {
            worker.abort();
            let _ = worker.await;
        }
    }

    pub async fn stop(&self) {
        self.endpoint.close().await;
        if let Some(worker) = &self.worker {
            worker.abort();
        }
    }
}

impl Drop for BlobService {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.abort();
        }
    }
}

async fn serve(endpoint: PqcEndpoint, store: Store, grants: Grants) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let peers = PeerCounts::default();
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            incoming = endpoint.incoming() => {
                let Ok(incoming) = incoming else { break; };
                let Ok(slot) = slots.clone().try_acquire_owned() else { incoming.refuse(); continue; };
                let Some(peer_slot) = PeerSlot::acquire(&peers, incoming.remote_endpoint_id()) else {
                    incoming.refuse();
                    continue;
                };
                let store = store.clone();
                let grants = grants.clone();
                tasks.spawn(async move {
                    let _slot = slot;
                    let _peer_slot = peer_slot;
                    if let Ok(mut connection) = incoming.authenticate().await {
                        let _ = serve_peer(&mut connection, &store, grants).await;
                        connection.abort();
                    }
                });
            }
            _ = tasks.join_next(), if !tasks.is_empty() => {}
        }
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
}

async fn serve_peer(connection: &mut PqcConnection, store: &Store, grants: Grants) -> Result<()> {
    let certificate = connection
        .peer_device()
        .ok_or(Error::Authentication)?
        .certificate_sha256();
    let endpoint: iroh::EndpointId = connection
        .remote_endpoint()
        .parse()
        .map_err(|_| Error::Authentication)?;
    loop {
        let request: Request = connection.receive().await?;
        let Request::Get {
            grant_id,
            hash,
            offset,
        } = request
        else {
            return Err(Error::Authentication);
        };
        let grant = grants
            .lock()
            .await
            .get(&grant_id)
            .cloned()
            .ok_or(Error::Authentication)?;
        let _fence = grant.fence.lock().await;
        if !grant.active.load(Ordering::Acquire)
            || grant.peer.endpoint_id != *endpoint.as_bytes()
            || grant.peer.certificate_sha256 != certificate
            || grant.hash.as_bytes() != &hash
            || now_ms()? >= grant.expires_ms
        {
            return Err(Error::Authentication);
        }
        let count = range_length(grant.size, offset)?;
        // An empty blob still consumes one unit, preventing unlimited work.
        let charge = count.max(1);
        if grant.remaining_bytes.load(Ordering::Acquire) < charge {
            return Err(Error::TooLarge);
        }
        let ranges = ranges(offset, count);
        let encoded = timeout(
            Duration::from_secs(10),
            store.blobs().export_bao(grant.hash, ranges).bao_to_vec(),
        )
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::InvalidMessage)?;
        if encoded.len() > crate::protocol::MAX_FRAME_BYTES {
            return Err(Error::TooLarge);
        }
        if encoded.len() < 8
            || u64::from_le_bytes(encoded[..8].try_into().map_err(|_| Error::InvalidMessage)?)
                != grant.size
        {
            return Err(Error::InvalidMessage);
        }
        // Persistent stores can await. Recheck retirement and expiry at the
        // send fence, so a delayed read cannot outlive its grant's authority.
        if !grant.active.load(Ordering::Acquire) || now_ms()? >= grant.expires_ms {
            return Err(Error::Authentication);
        }
        // Account actual provider work even when the recipient drops a reply.
        grant.remaining_bytes.fetch_sub(charge, Ordering::AcqRel);
        connection.send_frame(&encoded).await?;
        // Release the fence before reading the next network request.
    }
}

/// Fetch one independently verified range into an application-owned store.
/// The caller's byte limit is checked before any remote response can allocate
/// a partial blob. Retain this store to resume only missing ranges later.
pub async fn fetch_range(
    endpoint: &PqcEndpoint,
    share: &BlobShare,
    offset: u64,
    store: &Store,
    max_blob_bytes: u64,
) -> Result<Vec<u8>> {
    share.validate()?;
    if share.size > max_blob_bytes {
        return Err(Error::TooLarge);
    }
    let count = range_length(share.size, offset)?;
    let mut connection = endpoint.connect_server(&share.address).await?;
    let outcome = async {
        connection
            .send(&Request::Get {
                grant_id: share.grant_id,
                hash: share.hash,
                offset,
            })
            .await?;
        let encoded = connection.receive_frame().await?;
        if encoded.len() < 8
            || u64::from_le_bytes(encoded[..8].try_into().map_err(|_| Error::InvalidMessage)?)
                != share.size
        {
            return Err(Error::InvalidMessage);
        }
        let hash = Hash::from(share.hash);
        store
            .blobs()
            .import_bao_bytes(hash, ranges(offset, count), encoded)
            .await
            .map_err(|_| Error::Authentication)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        store
            .blobs()
            .export_ranges(hash, offset..offset + count)
            .concatenate()
            .await
            .map_err(|_| Error::InvalidMessage)
    }
    .await;
    connection.close().await;
    outcome
}

/// Return a verified local range, or `None` if it must be requested. This uses
/// the store's Bao validator, not an untrusted download-progress boolean.
pub async fn cached_range(
    share: &BlobShare,
    offset: u64,
    store: &Store,
) -> Result<Option<Vec<u8>>> {
    let count = range_length(share.size, offset)?;
    let encoded = match store
        .blobs()
        .export_bao(Hash::from(share.hash), ranges(offset, count))
        .bao_to_vec()
        .await
    {
        Ok(bytes) => bytes,
        Err(_) => return Ok(None),
    };
    if encoded.len() < 8
        || u64::from_le_bytes(encoded[..8].try_into().map_err(|_| Error::InvalidMessage)?)
            != share.size
    {
        return Ok(None);
    }
    if count == 0 {
        return Ok(Some(Vec::new()));
    }
    let bytes = store
        .blobs()
        .export_ranges(Hash::from(share.hash), offset..offset + count)
        .concatenate()
        .await
        .map_err(|_| Error::InvalidMessage)?;
    Ok(Some(bytes))
}

fn range_length(size: u64, offset: u64) -> Result<u64> {
    if !offset.is_multiple_of(RANGE_BYTES) || (offset >= size && !(offset == 0 && size == 0)) {
        return Err(Error::InvalidFields);
    }
    Ok((size - offset).min(RANGE_BYTES))
}

fn ranges(offset: u64, count: u64) -> ChunkRanges {
    if count == 0 {
        ChunkRanges::all()
    } else {
        ChunkRanges::bytes(offset..offset + count)
    }
}

fn now_ms() -> Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Expired)?
        .as_millis()
        .try_into()
        .map_err(|_| Error::Expired)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::super::RelayPolicy;
    use super::*;
    use iroh_blobs::store::mem::MemStore;

    fn peer(identity: &DeviceIdentity) -> Peer {
        Peer {
            endpoint_id: identity.listener_endpoint_id().unwrap(),
            certificate_sha256: identity.certificate_sha256(),
        }
    }

    #[tokio::test]
    async fn route_probe_requires_live_pq_pin_and_actual_advertised_path() {
        let local = DeviceIdentity::generate().unwrap();
        let remote = DeviceIdentity::generate().unwrap();
        let source = BlobService::start(
            &local,
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            MemStore::new().into(),
        )
        .await
        .unwrap();
        let destination = BlobService::start(
            &remote,
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            MemStore::new().into(),
        )
        .await
        .unwrap();
        let mut advertised = destination.address().unwrap();
        advertised.service = crate::discovery::BLUEFIN_DEVICE_ALPN.to_owned();
        assert_eq!(
            source.probe_direct_route(&advertised).await.unwrap(),
            advertised.direct_addresses
        );
        let mut wrong_pin = advertised.clone();
        wrong_pin.server_certificate_sha256 = [9; 32];
        assert!(source.probe_direct_route(&wrong_pin).await.is_err());
        let reserved = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut false_route = advertised.clone();
        false_route.direct_addresses = vec![reserved.local_addr().unwrap()];
        assert!(
            timeout(
                Duration::from_secs(5),
                source.probe_direct_route(&false_route)
            )
            .await
            .unwrap()
            .is_err(),
            "a connection through a cached route must not qualify a different address"
        );
        assert!(destination.grants().await.is_empty());
        assert_eq!(
            source.probe_direct_route(&advertised).await.unwrap(),
            advertised.direct_addresses
        );
        source.shutdown().await;
        destination.shutdown().await;
    }

    #[tokio::test]
    async fn pq_verified_ranges_resume_and_revocation_denies_future_reads() {
        let owner = DeviceIdentity::generate().unwrap();
        let reader = DeviceIdentity::generate().unwrap();
        let other = DeviceIdentity::generate().unwrap();
        let source = MemStore::new();
        let bytes: Vec<_> = (0..50_000).map(|i| (i % 251) as u8).collect();
        let tag = source.blobs().add_bytes(bytes.clone()).await.unwrap();
        let service = BlobService::start(
            &owner,
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            source.clone().into(),
        )
        .await
        .unwrap();
        let share = service
            .grant(
                peer(&reader),
                *tag.hash.as_bytes(),
                now_ms().unwrap() + 60_000,
                100_000,
            )
            .await
            .unwrap();
        let client = PqcEndpoint::client(&reader).await.unwrap();
        let destination = MemStore::new();
        let store = destination.as_ref();
        assert_eq!(
            fetch_range(&client, &share, 0, store, 50_000)
                .await
                .unwrap(),
            bytes[..RANGE_BYTES as usize]
        );
        assert!(cached_range(&share, 0, store).await.unwrap().is_some());
        assert!(
            cached_range(&share, RANGE_BYTES, store)
                .await
                .unwrap()
                .is_none()
        );
        let wrong = PqcEndpoint::client(&other).await.unwrap();
        assert!(
            fetch_range(&wrong, &share, RANGE_BYTES, store, 50_000)
                .await
                .is_err()
        );
        assert!(
            fetch_range(&client, &share, RANGE_BYTES, store, 49_999)
                .await
                .is_err()
        );
        for offset in [RANGE_BYTES, RANGE_BYTES * 2, RANGE_BYTES * 3] {
            fetch_range(&client, &share, offset, store, 50_000)
                .await
                .unwrap();
        }
        assert_eq!(
            destination
                .blobs()
                .get_bytes(tag.hash)
                .await
                .unwrap()
                .as_ref(),
            bytes
        );
        assert!(service.revoke(share.grant_id).await);
        assert!(
            fetch_range(&client, &share, 0, store, 50_000)
                .await
                .is_err()
        );
        wrong.close().await;
        client.close().await;
        service.shutdown().await;
    }

    #[tokio::test]
    async fn stalled_grant_does_not_block_other_recipients_or_their_revocation() {
        let owner = DeviceIdentity::generate().unwrap();
        let reader = DeviceIdentity::generate().unwrap();
        let source = MemStore::new();
        let tag = source.blobs().add_bytes(vec![7; 100]).await.unwrap();
        let service = Arc::new(
            BlobService::start(
                &owner,
                "127.0.0.1:0".parse().unwrap(),
                vec![],
                source.into(),
            )
            .await
            .unwrap(),
        );
        let first = service
            .grant(
                peer(&reader),
                *tag.hash.as_bytes(),
                now_ms().unwrap() + 60_000,
                1000,
            )
            .await
            .unwrap();
        let second = service
            .grant(
                peer(&reader),
                *tag.hash.as_bytes(),
                now_ms().unwrap() + 60_000,
                1000,
            )
            .await
            .unwrap();
        // Deterministically pause the same fence held during a slow store/send.
        let grant = service.grants.lock().await[&first.grant_id].clone();
        let stalled = grant.fence.lock().await;
        let revoker = service.clone();
        let revoke = tokio::spawn(async move { revoker.revoke(first.grant_id).await });
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while grant.active.load(Ordering::Acquire) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(
            !revoke.is_finished(),
            "revocation waits for its own in-flight send"
        );
        let client = PqcEndpoint::client(&reader).await.unwrap();
        let cache = MemStore::new();
        assert_eq!(
            tokio::time::timeout(
                std::time::Duration::from_secs(3),
                fetch_range(&client, &second, 0, cache.as_ref(), 100)
            )
            .await
            .unwrap()
            .unwrap(),
            vec![7; 100]
        );
        assert!(
            tokio::time::timeout(
                std::time::Duration::from_secs(1),
                service.revoke(second.grant_id)
            )
            .await
            .unwrap()
        );
        drop(stalled);
        assert!(revoke.await.unwrap());
        assert!(
            fetch_range(&client, &first, 0, cache.as_ref(), 100)
                .await
                .is_err()
        );
        client.close().await;
        Arc::try_unwrap(service).ok().unwrap().shutdown().await;
    }

    #[tokio::test]
    async fn concurrent_retirements_wait_for_the_same_in_flight_fence() {
        let owner = DeviceIdentity::generate().unwrap();
        let reader = DeviceIdentity::generate().unwrap();
        let source = MemStore::new();
        let tag = source.blobs().add_bytes(vec![9; 100]).await.unwrap();
        let service = Arc::new(
            BlobService::start(
                &owner,
                "127.0.0.1:0".parse().unwrap(),
                vec![],
                source.into(),
            )
            .await
            .unwrap(),
        );
        let share = service
            .grant(
                peer(&reader),
                *tag.hash.as_bytes(),
                now_ms().unwrap() + 60_000,
                1000,
            )
            .await
            .unwrap();
        let access = service.grants.lock().await[&share.grant_id].clone();
        let stalled = access.fence.lock().await;
        let revoker = service.clone();
        let first = tokio::spawn(async move { revoker.revoke(share.grant_id).await });
        timeout(Duration::from_secs(1), async {
            while access.active.load(Ordering::Acquire) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let revoker = service.clone();
        let mut repeated = tokio::spawn(async move { revoker.revoke(share.grant_id).await });
        let revoker = service.clone();
        let mut peer_retirement = tokio::spawn(async move {
            revoker.revoke_peer(peer(&reader).endpoint_id).await;
        });
        assert!(
            timeout(Duration::from_millis(50), &mut repeated)
                .await
                .is_err(),
            "a repeated revoke must wait for the already retiring grant's send"
        );
        assert!(
            timeout(Duration::from_millis(50), &mut peer_retirement)
                .await
                .is_err(),
            "peer retirement must include an already retiring grant's send"
        );
        drop(stalled);
        assert!(first.await.unwrap());
        assert!(repeated.await.unwrap());
        peer_retirement.await.unwrap();
        assert!(service.grants.lock().await.is_empty());
        Arc::try_unwrap(service).ok().unwrap().shutdown().await;
    }

    #[tokio::test]
    async fn one_peers_idle_channels_leave_capacity_for_another_recipient() {
        let owner = DeviceIdentity::generate().unwrap();
        let idle_peer = DeviceIdentity::generate().unwrap();
        let reader = DeviceIdentity::generate().unwrap();
        let source = MemStore::new();
        let tag = source.blobs().add_bytes(vec![5; 100]).await.unwrap();
        let service = BlobService::start(
            &owner,
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            source.into(),
        )
        .await
        .unwrap();
        let share = service
            .grant(
                peer(&reader),
                *tag.hash.as_bytes(),
                now_ms().unwrap() + 60_000,
                1000,
            )
            .await
            .unwrap();
        let idle = PqcEndpoint::client(&idle_peer).await.unwrap();
        let mut held = Vec::new();
        for _ in 0..MAX_CONNECTIONS {
            if let Ok(connection) = idle.connect_server(&service.address().unwrap()).await {
                held.push(connection);
            }
        }
        assert_eq!(
            held.len(),
            4,
            "one outer peer cannot occupy every protocol slot"
        );
        let client = PqcEndpoint::client(&reader).await.unwrap();
        let cache = MemStore::new();
        assert_eq!(
            timeout(
                Duration::from_secs(3),
                fetch_range(&client, &share, 0, cache.as_ref(), 100)
            )
            .await
            .unwrap()
            .unwrap(),
            vec![5; 100],
        );
        drop(held);
        idle.close().await;
        client.close().await;
        service.shutdown().await;
    }

    #[tokio::test]
    async fn no_push_observe_or_multi_get_bypass() {
        let owner = DeviceIdentity::generate().unwrap();
        let reader = DeviceIdentity::generate().unwrap();
        let source = MemStore::new();
        let service = BlobService::start(
            &owner,
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            source.into(),
        )
        .await
        .unwrap();
        let client = PqcEndpoint::client_with_policy(&reader, RelayPolicy::direct_only())
            .await
            .unwrap();
        for request in [Request::Push, Request::Observe, Request::GetMany] {
            let mut conn = client
                .connect_server(&service.endpoint.server_address().unwrap())
                .await
                .unwrap();
            conn.send(&request).await.unwrap();
            assert!(conn.receive_frame().await.is_err());
        }
        client.close().await;
        service.shutdown().await;
    }
}
