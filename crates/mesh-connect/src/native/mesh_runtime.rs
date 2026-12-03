//! Installation-owned Blobs and Gossip, shared by every native adapter.
//!
//! The platform supplies its protected identity and durable pairing policy.
//! Pairing, topic membership and source-blob grants are separate decisions.
//! Default stores are bounded transient memory; platform-owned protected stores
//! may be injected for verified-range resume across process restarts. No method
//! accepts a filesystem path or writes durable consent on the platform's behalf.

use super::mesh_protocol_platform::{Duration, JoinHandle, SystemTime, UNIX_EPOCH, spawn, timeout};
use super::{
    DeviceIdentity,
    mesh_blobs::{self, BlobService, BlobShare, GrantStatus},
    mesh_gossip::{self, GossipNode, Notice, Phase, Topic},
};
#[cfg(test)]
use crate::device_link::Peer;
use crate::{Error, Result, ServerAddress};
use iroh_blobs::{
    Hash,
    api::{Store, proto::BlobStatus},
    store::mem::MemStore,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};

pub const MAX_PEERS: usize = 64;
pub const MAX_TOPICS: usize = 32;
pub const MAX_BLOB_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_STORE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_BLOBS: usize = 128;
const MAX_EVENTS: usize = 256;

/// A route copied from the platform's protected, confirmed pairing record.
/// Route changes preserve both identity pins. A changed pin is a new pairing.
pub use crate::device_link_journal::PeerRoute;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PeerStatus {
    pub route: PeerRoute,
    /// Most recently observed outgoing PQ session, not a reachability promise.
    pub phase: Phase,
    pub last_error: Option<String>,
    pub observed_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TopicStatus {
    pub topic: Topic,
    pub peers: Vec<[u8; 32]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Status {
    pub blobs_address: ServerAddress,
    pub gossip_address: ServerAddress,
    pub peers: Vec<PeerStatus>,
    pub topics: Vec<TopicStatus>,
    pub grants: Vec<GrantStatus>,
    pub owned_blobs: usize,
    pub owned_bytes: u64,
    pub cache_blobs: usize,
    pub cache_reserved_bytes: u64,
    pub max_blob_bytes: u64,
    pub max_store_bytes: u64,
    pub max_blobs: usize,
    pub range_bytes: u64,
    pub event_cursor: u64,
    /// Default memory stores require the app to reimport owned data on restart.
    pub external_stores: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeEvent {
    pub sequence: u64,
    pub event: mesh_gossip::Event,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Events {
    pub cursor: u64,
    /// A bounded queue gap or process restart requires an authoritative refresh.
    pub refresh_required: bool,
    pub events: Vec<RuntimeEvent>,
}

#[derive(Default)]
struct State {
    peers: BTreeMap<[u8; 32], PeerStatus>,
    topics: BTreeMap<Topic, Vec<[u8; 32]>>,
    owned: BTreeMap<[u8; 32], u64>,
    cached: BTreeMap<[u8; 32], u64>,
    sequence: u64,
    events: VecDeque<RuntimeEvent>,
}

/// Retain one value for the installation's protected identity. It leases two
/// protocols on the same Iroh endpoint used by pairing, accounts and media.
pub struct MeshRuntime {
    blobs: Option<BlobService>,
    gossip: Option<GossipNode>,
    owned_store: Store,
    cache_store: Store,
    state: Arc<Mutex<State>>,
    management: AsyncMutex<()>,
    transfers: Semaphore,
    route_probes: Semaphore,
    worker: Option<JoinHandle<()>>,
    external_stores: bool,
    stopped: AtomicBool,
}

impl MeshRuntime {
    pub async fn start(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
    ) -> Result<Self> {
        Self::start_inner(
            identity,
            bind,
            relays,
            MemStore::new().into(),
            MemStore::new().into(),
            false,
        )
        .await
    }

    /// Stores are exclusive platform-owned custody handles, with independent
    /// source and download namespaces. The platform enforces disk/encryption
    /// policy and retains them across restarts. Register only locally approved
    /// source hashes with `register_owned`; downloaded hashes never qualify.
    pub async fn start_with_stores(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
        owned_store: Store,
        cache_store: Store,
    ) -> Result<Self> {
        Self::start_inner(identity, bind, relays, owned_store, cache_store, true).await
    }

    async fn start_inner(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
        owned_store: Store,
        cache_store: Store,
        external_stores: bool,
    ) -> Result<Self> {
        let blobs = BlobService::start(identity, bind, relays.clone(), owned_store.clone()).await?;
        let gossip = match GossipNode::start(identity, bind, relays).await {
            Ok(node) => node,
            Err(error) => {
                blobs.shutdown().await;
                return Err(error);
            }
        };
        let state = Arc::new(Mutex::new(State::default()));
        let mut events = gossip.subscribe();
        let view = state.clone();
        let worker = spawn(async move {
            loop {
                match events.recv().await {
                    Ok(event) => {
                        if let Ok(mut state) = view.lock() {
                            observe(&mut state, event);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if let Ok(mut state) = view.lock() {
                            let topics: Vec<_> = state.topics.keys().copied().collect();
                            for topic in topics {
                                record(&mut state, mesh_gossip::Event::Lagged { topic });
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            blobs: Some(blobs),
            gossip: Some(gossip),
            owned_store,
            cache_store,
            state,
            management: AsyncMutex::new(()),
            transfers: Semaphore::new(4),
            route_probes: Semaphore::new(2),
            worker: Some(worker),
            external_stores,
            stopped: AtomicBool::new(false),
        })
    }

    /// Public LAN metadata for this standalone device identity. The platform
    /// publishes its actual SRV port and addresses using its OS discovery API.
    pub fn device_announcement(&self) -> Result<crate::discovery::Advertisement> {
        let address = self.gossip()?.address()?;
        let suffix: String = address.endpoint_id[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        crate::discovery::Advertisement::new(&format!("Bluefin device {suffix}"), &address)
    }

    /// Discovery can refresh an existing paired route only after the saved
    /// endpoint and PQ certificate prove possession on an advertised IP path.
    /// This returns a candidate for the caller's protected store, and creates
    /// no pairing, group membership, grant or durable state. Cancellation drops
    /// its channel; two probes and five seconds bound its transport work.
    pub async fn probe_discovered_peer(
        &self,
        advertisement: &crate::discovery::Advertisement,
    ) -> Result<PeerRoute> {
        self.ensure_running()?;
        let _slot = self
            .route_probes
            .try_acquire()
            .map_err(|_| Error::TooLarge)?;
        let previous = self
            .state
            .lock()
            .map_err(|_| Error::Closed)?
            .peers
            .get(&advertisement.endpoint_id())
            .ok_or(Error::Authentication)?
            .route
            .clone();
        let candidate =
            advertisement.matched_device_address(&previous.peer, &previous.relay_urls)?;
        let direct_addresses = timeout(
            Duration::from_secs(5),
            self.blobs()?.probe_direct_route(&candidate),
        )
        .await
        .map_err(|_| Error::Timeout)??;
        self.ensure_running()?;
        let state = self.state.lock().map_err(|_| Error::Closed)?;
        if state
            .peers
            .get(&previous.peer.endpoint_id)
            .is_none_or(|current| current.route != previous)
        {
            return Err(Error::Authentication);
        }
        Ok(PeerRoute {
            direct_addresses,
            ..previous
        })
    }

    /// Replace the locally confirmed pair roster. This does not join a topic or
    /// issue a blob grant. Removing/changing a pin also retires its permissions.
    pub async fn set_peers(&self, peers: Vec<PeerRoute>) -> Result<()> {
        let _guard = self.management.lock().await;
        self.set_peers_inner(peers).await
    }

    async fn set_peers_inner(&self, peers: Vec<PeerRoute>) -> Result<()> {
        if peers.len() > MAX_PEERS {
            return Err(Error::TooLarge);
        }
        let me = self.blobs()?.address()?.endpoint_id;
        let mut incoming = BTreeMap::new();
        for route in peers {
            route.validate()?;
            if route.peer.endpoint_id == me
                || incoming.insert(route.peer.endpoint_id, route).is_some()
            {
                return Err(Error::InvalidFields);
            }
        }
        let (removed, topics) = {
            let mut state = self.state.lock().map_err(|_| Error::Closed)?;
            let removed: Vec<_> = state
                .peers
                .iter()
                .filter(|(id, old)| {
                    incoming
                        .get(*id)
                        .is_none_or(|new| new.peer != old.route.peer)
                })
                .map(|(id, _)| *id)
                .collect();
            let mut next = BTreeMap::new();
            for (id, route) in incoming {
                let routed = !route.relay_urls.is_empty() || !route.direct_addresses.is_empty();
                let old = state
                    .peers
                    .get(&id)
                    .filter(|old| old.route.peer == route.peer);
                next.insert(
                    id,
                    PeerStatus {
                        route,
                        phase: old
                            .map_or(if routed { Phase::Idle } else { Phase::Retrying }, |old| {
                                old.phase
                            }),
                        last_error: old
                            .and_then(|old| old.last_error.clone())
                            .or_else(|| (!routed).then(|| "route_unavailable".into())),
                        observed_ms: old.map_or(0, |old| old.observed_ms),
                    },
                );
            }
            state.peers = next;
            for peers in state.topics.values_mut() {
                peers.retain(|peer| !removed.contains(peer));
            }
            (removed, state.topics.clone())
        };
        for peer in removed {
            self.blobs()?.revoke_peer(peer).await;
        }
        for (topic, peers) in topics {
            self.apply_topic(topic, &peers).await?;
        }
        Ok(())
    }

    /// Explicit permission to forward typed hints within exactly this scope.
    /// The caller persists this approved scope separately from pairing records.
    pub async fn join(&self, topic: Topic, peers: Vec<[u8; 32]>) -> Result<()> {
        let _guard = self.management.lock().await;
        if topic == [0; 32]
            || peers.len() > MAX_PEERS
            || peers.iter().collect::<BTreeSet<_>>().len() != peers.len()
        {
            return Err(Error::InvalidFields);
        }
        {
            let state = self.state.lock().map_err(|_| Error::Closed)?;
            if !state.topics.contains_key(&topic) && state.topics.len() >= MAX_TOPICS {
                return Err(Error::TooLarge);
            }
        }
        self.apply_topic(topic, &peers).await?;
        self.state
            .lock()
            .map_err(|_| Error::Closed)?
            .topics
            .insert(topic, peers);
        Ok(())
    }

    async fn apply_topic(&self, topic: Topic, peers: &[[u8; 32]]) -> Result<()> {
        let routes = {
            let state = self.state.lock().map_err(|_| Error::Closed)?;
            peers
                .iter()
                .map(|peer| {
                    state
                        .peers
                        .get(peer)
                        .ok_or(Error::Authentication)?
                        .route
                        .address(mesh_gossip::SERVICE)
                })
                .collect::<Result<Vec<_>>>()?
        };
        self.gossip()?.join(topic, routes).await
    }

    pub async fn leave(&self, topic: Topic) -> Result<()> {
        let _guard = self.management.lock().await;
        self.gossip()?.leave(topic).await?;
        self.state
            .lock()
            .map_err(|_| Error::Closed)?
            .topics
            .remove(&topic);
        Ok(())
    }

    pub async fn notify(&self, topic: Topic, notice: Notice) -> Result<()> {
        if !self
            .state
            .lock()
            .map_err(|_| Error::Closed)?
            .topics
            .contains_key(&topic)
        {
            return Err(Error::Authentication);
        }
        self.gossip()?.notify(topic, notice).await
    }

    /// Only an explicit local import can make bytes a shareable source. Native
    /// bridges pass bytes read from their protected library, never remote paths.
    pub async fn import_owned(&self, bytes: Vec<u8>) -> Result<[u8; 32]> {
        let _guard = self.management.lock().await;
        self.ensure_running()?;
        let hash = *Hash::new(&bytes).as_bytes();
        let size = bytes.len() as u64;
        {
            let state = self.state.lock().map_err(|_| Error::Closed)?;
            reserve(&state.owned, hash, size)?;
        }
        let added = self
            .owned_store
            .blobs()
            .add_bytes(bytes)
            .await
            .map_err(|_| Error::Closed)?;
        if *added.hash.as_bytes() != hash {
            return Err(Error::InvalidMessage);
        }
        self.state
            .lock()
            .map_err(|_| Error::Closed)?
            .owned
            .insert(hash, size);
        Ok(hash)
    }

    /// Re-admit a source hash from a platform-owned persistent source store,
    /// after restoring local approval. Source and download stores stay separate.
    pub async fn register_owned(&self, hash: [u8; 32], size: u64) -> Result<()> {
        let _guard = self.management.lock().await;
        self.ensure_running()?;
        {
            let state = self.state.lock().map_err(|_| Error::Closed)?;
            reserve(&state.owned, hash, size)?;
        }
        match self
            .owned_store
            .blobs()
            .status(Hash::from(hash))
            .await
            .map_err(|_| Error::Closed)?
        {
            BlobStatus::Complete { size: actual } if actual == size => {}
            _ => return Err(Error::InvalidFields),
        }
        self.state
            .lock()
            .map_err(|_| Error::Closed)?
            .owned
            .insert(hash, size);
        Ok(())
    }

    pub async fn grant(
        &self,
        peer: [u8; 32],
        hash: [u8; 32],
        expires_ms: u64,
        transfer_budget_bytes: u64,
    ) -> Result<BlobShare> {
        let _guard = self.management.lock().await;
        let recipient = {
            let state = self.state.lock().map_err(|_| Error::Closed)?;
            if !state.owned.contains_key(&hash) {
                return Err(Error::Authentication);
            }
            state
                .peers
                .get(&peer)
                .ok_or(Error::Authentication)?
                .route
                .peer
        };
        self.blobs()?
            .grant(recipient, hash, expires_ms, transfer_budget_bytes)
            .await
    }

    pub async fn revoke(&self, grant_id: [u8; 32]) -> Result<bool> {
        Ok(self.blobs()?.revoke(grant_id).await)
    }

    /// Disconnect a peer, remove it from all local scopes and revoke every
    /// source grant. Other pairings, topics and grants continue independently.
    pub async fn revoke_peer(&self, peer: [u8; 32]) -> Result<()> {
        let _guard = self.management.lock().await;
        let peers = self
            .state
            .lock()
            .map_err(|_| Error::Closed)?
            .peers
            .iter()
            .filter(|(id, _)| **id != peer)
            .map(|(_, state)| state.route.clone())
            .collect();
        self.set_peers_inner(peers).await
    }

    pub async fn fetch_range(&self, share: &BlobShare, offset: u64) -> Result<Vec<u8>> {
        self.ensure_running()?;
        let _slot = self.transfers.try_acquire().map_err(|_| Error::TooLarge)?;
        share.validate()?;
        let peer = share.address.endpoint_id;
        {
            let mut state = self.state.lock().map_err(|_| Error::Closed)?;
            check_source(&state, share)?;
            reserve(&state.cached, share.hash, share.size)?;
            // Reserve full logical size before importing an untrusted partial
            // range. Failed transfers retain their reservation until shutdown.
            state.cached.insert(share.hash, share.size);
        }
        if let Some(bytes) = mesh_blobs::cached_range(share, offset, &self.cache_store).await? {
            self.ensure_running()?;
            share.validate()?;
            check_source(&*self.state.lock().map_err(|_| Error::Closed)?, share)?;
            return Ok(bytes);
        }
        self.phase(peer, Phase::Connecting, None);
        let result = self
            .blobs()?
            .fetch_range(share, offset, &self.cache_store, MAX_BLOB_BYTES)
            .await;
        self.phase(
            peer,
            if result.is_ok() {
                Phase::Connected
            } else {
                Phase::Retrying
            },
            result.as_ref().err().map(|error| {
                match error {
                    Error::Authentication => "peer_not_authorized",
                    Error::Timeout => "peer_timeout",
                    _ => "peer_unreachable",
                }
                .into()
            }),
        );
        self.ensure_running()?;
        share.validate()?;
        check_source(&*self.state.lock().map_err(|_| Error::Closed)?, share)?;
        result
    }

    pub async fn status(&self) -> Result<Status> {
        let grants = self.blobs()?.grants().await;
        let state = self.state.lock().map_err(|_| Error::Closed)?;
        Ok(Status {
            blobs_address: self.blobs()?.address()?,
            gossip_address: self.gossip()?.address()?,
            peers: state.peers.values().cloned().collect(),
            topics: state
                .topics
                .iter()
                .map(|(topic, peers)| TopicStatus {
                    topic: *topic,
                    peers: peers.clone(),
                })
                .collect(),
            grants,
            owned_blobs: state.owned.len(),
            owned_bytes: state.owned.values().sum(),
            cache_blobs: state.cached.len(),
            cache_reserved_bytes: state.cached.values().sum(),
            max_blob_bytes: MAX_BLOB_BYTES,
            max_store_bytes: MAX_STORE_BYTES,
            max_blobs: MAX_BLOBS,
            range_bytes: mesh_blobs::RANGE_BYTES,
            event_cursor: state.sequence,
            external_stores: self.external_stores,
        })
    }

    pub fn events(&self, after: u64) -> Result<Events> {
        self.ensure_running()?;
        let state = self.state.lock().map_err(|_| Error::Closed)?;
        Ok(Events {
            cursor: state.sequence,
            refresh_required: after > state.sequence
                || state
                    .events
                    .front()
                    .is_some_and(|event| after.saturating_add(1) < event.sequence),
            events: state
                .events
                .iter()
                .filter(|event| event.sequence > after)
                .cloned()
                .collect(),
        })
    }

    pub async fn network_change(&self) -> Result<()> {
        let _guard = self.management.lock().await;
        self.gossip()?.network_change().await;
        let topics = self.state.lock().map_err(|_| Error::Closed)?.topics.clone();
        for (topic, peers) in topics {
            self.apply_topic(topic, &peers).await?;
        }
        Ok(())
    }

    pub async fn shutdown(mut self) {
        self.stop().await;
        if let Some(worker) = self.worker.take() {
            worker.abort();
            let _ = worker.await;
        }
        if let Some(gossip) = self.gossip.take() {
            gossip.shutdown().await;
        }
        if let Some(blobs) = self.blobs.take() {
            blobs.shutdown().await;
        }
    }

    /// Idempotently stop protocol leases even while another caller owns a
    /// runtime reference. In-flight work fails closed; other installation
    /// services (pairing, accounts and media) keep their own leases.
    pub async fn stop(&self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(worker) = &self.worker {
            worker.abort();
        }
        if let Some(gossip) = &self.gossip {
            gossip.stop().await;
        }
        if let Some(blobs) = &self.blobs {
            blobs.stop().await;
        }
        if !self.external_stores {
            let _ = self.owned_store.shutdown().await;
            let _ = self.cache_store.shutdown().await;
        }
    }

    fn ensure_running(&self) -> Result<()> {
        if self.stopped.load(Ordering::Acquire) {
            Err(Error::Closed)
        } else {
            Ok(())
        }
    }
    fn blobs(&self) -> Result<&BlobService> {
        self.ensure_running()?;
        self.blobs.as_ref().ok_or(Error::Closed)
    }
    fn gossip(&self) -> Result<&GossipNode> {
        self.ensure_running()?;
        self.gossip.as_ref().ok_or(Error::Closed)
    }
    fn phase(&self, peer: [u8; 32], phase: Phase, last_error: Option<String>) {
        if let Ok(mut state) = self.state.lock() {
            observe(
                &mut state,
                mesh_gossip::Event::PeerStatus {
                    peer,
                    phase,
                    last_error,
                },
            );
        }
    }
}

impl Drop for MeshRuntime {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.abort();
        }
    }
}

fn check_source(state: &State, share: &BlobShare) -> Result<()> {
    let peer = state
        .peers
        .get(&share.address.endpoint_id)
        .ok_or(Error::Authentication)?;
    if peer.route.peer.certificate_sha256 != share.address.server_certificate_sha256 {
        return Err(Error::Authentication);
    }
    Ok(())
}

fn reserve(current: &BTreeMap<[u8; 32], u64>, hash: [u8; 32], size: u64) -> Result<()> {
    if size > MAX_BLOB_BYTES {
        return Err(Error::TooLarge);
    }
    if let Some(previous) = current.get(&hash) {
        return if *previous == size {
            Ok(())
        } else {
            Err(Error::InvalidMessage)
        };
    }
    if current.len() >= MAX_BLOBS
        || current
            .values()
            .sum::<u64>()
            .checked_add(size)
            .is_none_or(|sum| sum > MAX_STORE_BYTES)
    {
        return Err(Error::TooLarge);
    }
    Ok(())
}

fn observe(state: &mut State, event: mesh_gossip::Event) {
    if let mesh_gossip::Event::PeerStatus {
        peer,
        phase,
        last_error,
    } = &event
    {
        let Some(status) = state.peers.get_mut(peer) else {
            return;
        };
        status.phase = *phase;
        status.last_error = last_error.clone();
        status.observed_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| {
                duration.as_millis().min(u64::MAX as u128) as u64
            });
    }
    record(state, event);
}

fn record(state: &mut State, event: mesh_gossip::Event) {
    state.sequence = state.sequence.saturating_add(1);
    if state.events.len() == MAX_EVENTS {
        state.events.pop_front();
    }
    state.events.push_back(RuntimeEvent {
        sequence: state.sequence,
        event,
    });
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    async fn route(runtime: &MeshRuntime) -> PeerRoute {
        let address = runtime.status().await.unwrap().gossip_address;
        PeerRoute {
            peer: Peer {
                endpoint_id: address.endpoint_id,
                certificate_sha256: address.server_certificate_sha256,
            },
            relay_urls: address.relay_urls,
            direct_addresses: address.direct_addresses,
        }
    }

    #[tokio::test]
    async fn pairing_scopes_and_blob_ownership_remain_independent() {
        let a = MeshRuntime::start(
            &DeviceIdentity::generate().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let b = MeshRuntime::start(
            &DeviceIdentity::generate().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let c = MeshRuntime::start(
            &DeviceIdentity::generate().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let ar = route(&a).await;
        let br = route(&b).await;
        let cr = route(&c).await;
        a.set_peers(vec![br.clone(), cr.clone()]).await.unwrap();
        b.set_peers(vec![ar.clone(), cr.clone()]).await.unwrap();
        c.set_peers(vec![ar.clone(), br.clone()]).await.unwrap();
        let astatus = a.status().await.unwrap();
        assert!(astatus.topics.is_empty());
        assert!(astatus.grants.is_empty());
        assert_eq!(
            astatus.blobs_address.endpoint_id,
            astatus.gossip_address.endpoint_id
        );
        assert!(
            a.notify(
                [4; 32],
                Notice {
                    generation: 1,
                    change: mesh_gossip::Change::Catalog
                }
            )
            .await
            .is_err()
        );
        let data = vec![7u8; 50_000];
        let hash = a.import_owned(data.clone()).await.unwrap();
        let expires = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
            + 60_000;
        let share = a
            .grant(br.peer.endpoint_id, hash, expires, 100_000)
            .await
            .unwrap();
        assert_eq!(
            b.fetch_range(&share, 0).await.unwrap(),
            &data[..mesh_blobs::RANGE_BYTES as usize]
        );
        assert!(c.fetch_range(&share, 0).await.is_err());
        assert!(
            b.grant(cr.peer.endpoint_id, hash, expires, 100_000)
                .await
                .is_err(),
            "received content never becomes a source grant"
        );
        a.join([4; 32], vec![br.peer.endpoint_id]).await.unwrap();
        b.join([4; 32], vec![ar.peer.endpoint_id]).await.unwrap();
        a.revoke_peer(br.peer.endpoint_id).await.unwrap();
        assert!(
            b.fetch_range(&share, mesh_blobs::RANGE_BYTES)
                .await
                .is_err()
        );
        let status = a.status().await.unwrap();
        assert_eq!(status.peers.len(), 1);
        assert!(status.grants.is_empty());
        assert!(status.topics[0].peers.is_empty());
        assert!(b.status().await.unwrap().cache_reserved_bytes >= data.len() as u64);
        a.shutdown().await;
        b.shutdown().await;
        c.shutdown().await;
    }

    #[tokio::test]
    async fn persistent_stores_resume_but_do_not_restore_permissions_implicitly() {
        let identity = DeviceIdentity::generate().unwrap();
        let source: Store = MemStore::new().into();
        let cache: Store = MemStore::new().into();
        let runtime = MeshRuntime::start_with_stores(
            &identity,
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            source.clone(),
            cache.clone(),
        )
        .await
        .unwrap();
        let hash = runtime.import_owned(vec![1, 2, 3]).await.unwrap();
        runtime.shutdown().await;
        let restored = MeshRuntime::start_with_stores(
            &identity,
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            source.clone(),
            cache.clone(),
        )
        .await
        .unwrap();
        assert_eq!(restored.status().await.unwrap().owned_blobs, 0);
        restored.register_owned(hash, 3).await.unwrap();
        assert_eq!(restored.status().await.unwrap().owned_blobs, 1);
        assert!(restored.status().await.unwrap().grants.is_empty());
        assert!(restored.register_owned(hash, 4).await.is_err());
        restored.shutdown().await;
        source.shutdown().await.unwrap();
        cache.shutdown().await.unwrap();
    }
}
