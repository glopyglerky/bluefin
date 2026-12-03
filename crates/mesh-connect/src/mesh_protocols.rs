//! Platform-independent management of the installation's Blobs/Gossip runtime.
//! Protected journal commits remain with the device owner. Network startup and
//! receives run independently, so a relay outage cannot block pairing or media.
use crate::device_link_journal::{NotificationGroup, Profile, hex};
type Result<T> = std::result::Result<T, String>;
use base64_022::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::FutureExt;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

#[cfg(target_arch = "wasm32")]
use crate::browser as transport;
#[cfg(not(target_arch = "wasm32"))]
use crate::native as transport;
#[cfg(target_arch = "wasm32")]
use n0_future::task::{JoinHandle, spawn};
#[cfg(not(target_arch = "wasm32"))]
use tokio::task::{JoinHandle, spawn};
pub use transport::mesh_runtime::PeerRoute;
use transport::{
    DeviceIdentity,
    mesh_blobs::BlobShare,
    mesh_gossip::{Change, Notice},
    mesh_runtime::{MeshRuntime, Status},
};

pub const MAX_IMPORT_BYTES: usize = 32 * 1024;
const MAX_CODE_BYTES: usize = 8192;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Group {
    pub topic: String,
    pub code: String,
    pub label: String,
    pub peers: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Imported {
    pub hash: String,
    pub label: String,
    pub bytes: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shared {
    pub grant: String,
    pub code: String,
    pub label: String,
    pub peer: String,
    pub bytes: u64,
    pub expires_ms: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Received {
    pub hash: String,
    pub sender: String,
    pub data: String,
    pub bytes: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct View {
    pub running: bool,
    pub starting: bool,
    pub paused: bool,
    pub receiving: bool,
    pub received_bytes: u64,
    pub error: String,
    pub status: Option<Status>,
    pub groups: Vec<Group>,
    pub imports: Vec<Imported>,
    pub shares: Vec<Shared>,
    pub received: Option<Received>,
    pub max_import_bytes: usize,
    pub refresh_required: bool,
    pub events: Vec<transport::mesh_runtime::RuntimeEvent>,
}
impl Default for View {
    fn default() -> Self {
        Self {
            running: false,
            starting: false,
            paused: false,
            receiving: false,
            received_bytes: 0,
            error: String::new(),
            status: None,
            groups: Vec::new(),
            imports: Vec::new(),
            shares: Vec::new(),
            received: None,
            max_import_bytes: MAX_IMPORT_BYTES,
            refresh_required: false,
            events: Vec::new(),
        }
    }
}

#[derive(Deserialize, Debug)]
#[serde(
    remote = "Self",
    tag = "action",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum Command {
    Refresh,
    NetworkChanged,
    Pause,
    Resume,
    GroupCreate {
        label: String,
        peers: Vec<String>,
    },
    GroupJoin {
        label: String,
        code: String,
        peers: Vec<String>,
    },
    GroupLeave {
        topic: String,
    },
    Notify {
        topic: String,
        change: Change,
    },
    Import {
        label: String,
        data: String,
    },
    Share {
        hash: String,
        peer: String,
    },
    Receive {
        code: String,
    },
    Revoke {
        grant: String,
    },
    ClearReceived,
    CancelReceive,
}

impl<'de> Deserialize<'de> for Command {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // Internally tagged unit variants otherwise ignore extra fields, even
        // with deny_unknown_fields. Every platform uses this same admission
        // check, including a Command nested inside another request object.
        struct Fields;
        impl<'de> serde::de::Visitor<'de> for Fields {
            type Value = serde_json::Map<String, serde_json::Value>;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("one mesh command object")
            }
            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                let mut fields = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(serde::de::Error::custom("Duplicate mesh command field."));
                    }
                    fields.insert(key, map.next_value()?);
                }
                Ok(fields)
            }
        }
        let fields = deserializer.deserialize_map(Fields)?;
        let action = fields.get("action").and_then(serde_json::Value::as_str);
        let allowed: &[&str] = match action {
            Some(
                "refresh" | "networkChanged" | "pause" | "resume" | "clearReceived"
                | "cancelReceive",
            ) => &[],
            Some("groupCreate") => &["label", "peers"],
            Some("groupJoin") => &["label", "code", "peers"],
            Some("groupLeave") => &["topic"],
            Some("notify") => &["topic", "change"],
            Some("import") => &["label", "data"],
            Some("share") => &["hash", "peer"],
            Some("receive") => &["code"],
            Some("revoke") => &["grant"],
            _ => return Err(serde::de::Error::custom("Unknown mesh command.")),
        };
        if fields
            .keys()
            .any(|key| key != "action" && !allowed.contains(&key.as_str()))
        {
            return Err(serde::de::Error::custom("Unknown mesh command field."));
        }
        // The remote derive supplies this inherent method for the payload
        // types after the strict object boundary above has been checked.
        Command::deserialize(serde_json::Value::Object(fields)).map_err(serde::de::Error::custom)
    }
}

#[derive(Default)]
pub struct Manager {
    bind: Option<std::net::SocketAddr>,
    runtime: Option<Arc<MeshRuntime>>,
    starting: Option<JoinHandle<Result<MeshRuntime>>>,
    receiving: Option<JoinHandle<Result<Received>>>,
    receiving_from: Option<[u8; 32]>,
    progress: Arc<AtomicU64>,
    relays: Vec<String>,
    applied_peers: Vec<PeerRoute>,
    applied_groups: BTreeMap<[u8; 32], NotificationGroup>,
    blocked_peers: BTreeSet<[u8; 32]>,
    retry_ms: u64,
    cursor: u64,
    view: View,
    #[cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]
    lan: Option<transport::mesh_lan::LanDiscovery>,
    #[cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]
    lan_key: Option<(
        String,
        Vec<std::net::SocketAddr>,
        Vec<crate::device_link::Peer>,
    )>,
    #[cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]
    lan_probe: Option<JoinHandle<Result<PeerRoute>>>,
    #[cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]
    lan_retry_ms: u64,
}

impl Manager {
    /// Use the installation owner's actual bind policy. The default is a
    /// wildcard ephemeral socket; adapters may inject a concrete interface.
    pub fn with_bind(bind: std::net::SocketAddr) -> Self {
        let mut manager = Self::default();
        manager.bind = Some(bind);
        manager
    }

    pub fn snapshot(&self) -> View {
        let mut view = self.view.clone();
        view.starting = self.starting.is_some();
        view.receiving = self.receiving.is_some();
        view.received_bytes = self.progress.load(Ordering::Acquire);
        view
    }
    pub fn unavailable(&mut self, error: String) {
        self.view.error = error;
    }

    /// The native owner supplies current admitted interface routes. Network
    /// probes run outside its journal lock. A returned Profile has no authority
    /// until the owner commits it, then polls with that exact committed value.
    #[cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]
    pub async fn poll_lan(
        &mut self,
        profile: &Profile,
        admitted: Vec<std::net::SocketAddr>,
    ) -> Result<Option<Profile>> {
        let runtime = self.runtime.clone();
        let address = self
            .view
            .status
            .as_ref()
            .map(|status| status.gossip_address.clone());
        let (Some(runtime), Some(mut address)) = (runtime, address) else {
            self.stop_lan().await;
            return Ok(None);
        };
        address.direct_addresses.retain(|address| {
            admitted.contains(address) && transport::mesh_lan::usable_lan_address(address)
        });
        address.direct_addresses.sort();
        address.direct_addresses.dedup();
        if profile.mesh_paused || address.direct_addresses.is_empty() {
            self.stop_lan().await;
            return Ok(None);
        }
        let peers = profile
            .peers
            .iter()
            .filter(|peer| !self.blocked_peers.contains(&peer.endpoint_id))
            .copied()
            .collect::<Vec<_>>();
        self.ensure_lan(&address, &peers).await?;
        if let Some(result) = self
            .lan_probe
            .as_mut()
            .and_then(|task| (&mut *task).now_or_never())
        {
            self.lan_probe.take();
            if let Ok(Ok(route)) = result
                && profile.peers.contains(&route.peer)
                && !self.blocked_peers.contains(&route.peer.endpoint_id)
            {
                let mut next = profile.clone();
                if next.remember_route(route.peer, route.relay_urls, route.direct_addresses)? {
                    return Ok(Some(next));
                }
            }
        }
        if self.lan_probe.is_none()
            && let Some(advertisement) = self.lan.as_mut().and_then(|lan| lan.next_candidate())
        {
            self.lan_probe = Some(spawn(async move {
                runtime
                    .probe_discovered_peer(&advertisement)
                    .await
                    .map_err(failure)
            }));
        }
        Ok(None)
    }

    #[cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]
    async fn ensure_lan(
        &mut self,
        address: &crate::ServerAddress,
        peers: &[crate::device_link::Peer],
    ) -> Result<()> {
        if self.lan.as_ref().is_some_and(|lan| !lan.is_running()) {
            // A daemon can discard a saturated browse subscription without a
            // route or roster change. Retire the dead worker and retry with a
            // bounded delay; otherwise the unchanged key would suppress repair.
            self.stop_lan().await;
            self.lan_retry_ms = now_ms()?.saturating_add(5000);
            return Err("Local network discovery is reconnecting.".into());
        }
        let key = (
            address.identity(),
            address.direct_addresses.clone(),
            peers.to_vec(),
        );
        if self.lan_key.as_ref() == Some(&key) {
            return Ok(());
        }
        self.stop_lan().await;
        if now_ms()? < self.lan_retry_ms {
            return Ok(());
        }
        let announcement =
            crate::discovery::Advertisement::new("Bluefin device", address).map_err(failure)?;
        match transport::mesh_lan::LanDiscovery::start(&announcement, peers) {
            Ok(lan) => {
                self.lan = Some(lan);
                self.lan_key = Some(key);
                self.lan_retry_ms = 0;
                Ok(())
            }
            Err(_) => {
                self.lan_retry_ms = now_ms()?.saturating_add(5000);
                Err("Local network discovery is unavailable.".into())
            }
        }
    }

    #[cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]
    async fn stop_lan(&mut self) {
        if let Some(task) = self.lan_probe.take() {
            task.abort();
            let _ = task.await;
        }
        if let Some(lan) = self.lan.take() {
            let _ = lan.close().await;
        }
        self.lan_key = None;
    }

    /// Poll completion without awaiting network startup or a receive. The
    /// caller may run this from its normal bounded status reconciliation.
    pub async fn poll(&mut self, profile: &Profile, mut relays: Vec<String>) {
        self.view.paused = profile.mesh_paused;
        self.view.groups = profile
            .notification_groups
            .iter()
            .map(|group| Group {
                topic: hex(&group.topic),
                code: format!("BFG1-{}", hex(&group.topic)),
                label: group.label.clone(),
                peers: group.peers.iter().map(|peer| hex(peer)).collect(),
            })
            .collect();
        if profile.mesh_paused {
            self.stop().await;
            return;
        }
        relays.sort();
        relays.dedup();
        if self.runtime.is_some() && self.relays != relays {
            self.stop().await;
        }
        if let Some(result) = self
            .starting
            .as_mut()
            .and_then(|task| (&mut *task).now_or_never())
        {
            self.starting.take();
            match result {
                Ok(Ok(runtime)) => {
                    self.runtime = Some(Arc::new(runtime));
                    self.view.error.clear();
                    self.view.running = true;
                    self.applied_peers.clear();
                    self.applied_groups.clear();
                }
                Ok(Err(error)) => {
                    self.view.error = error;
                    self.retry_ms = now_ms().unwrap_or(0).saturating_add(5000);
                }
                Err(_) => {
                    self.view.error =
                        "The protocol worker stopped. Saved peers and scopes are retained.".into();
                    self.retry_ms = now_ms().unwrap_or(0).saturating_add(5000);
                }
            }
        }
        if self.runtime.is_none()
            && self.starting.is_none()
            && now_ms().unwrap_or(0) >= self.retry_ms
        {
            match DeviceIdentity::from_seed(profile.seed) {
                Ok(identity) => {
                    self.relays = relays.clone();
                    let bind = self.bind.unwrap_or_else(|| ([0, 0, 0, 0], 0).into());
                    self.starting = Some(spawn(async move {
                        MeshRuntime::start(&identity, bind, relays)
                            .await
                            .map_err(failure)
                    }));
                }
                Err(error) => {
                    self.view.error = failure(error);
                    return;
                }
            }
        }
        if let Some(result) = self
            .receiving
            .as_mut()
            .and_then(|task| (&mut *task).now_or_never())
        {
            self.receiving.take();
            self.receiving_from = None;
            match result {
                Ok(Ok(received)) => {
                    self.view.received = Some(received);
                    self.view.error.clear();
                }
                Ok(Err(error)) => self.view.error = error,
                Err(_) => self.view.error =
                    "The receive stopped. Verified ranges remain cached until the mesh is paused."
                        .into(),
            }
        }
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let result = self.synchronize(&runtime, profile).await;
        if let Err(error) = result {
            self.view.error = error;
        }
        match runtime.status().await {
            Ok(status) => {
                let active: BTreeSet<_> = status
                    .grants
                    .iter()
                    .map(|grant| hex(&grant.grant_id))
                    .collect();
                self.view
                    .shares
                    .retain(|share| active.contains(&share.grant));
                self.view.status = Some(status);
                self.view.running = true;
            }
            Err(error) => self.view.error = failure(error),
        }
        if let Ok(events) = runtime.events(self.cursor) {
            self.cursor = events.cursor;
            self.view.refresh_required = events.refresh_required
                || events.events.iter().any(|event| {
                    matches!(
                        event.event,
                        transport::mesh_gossip::Event::NeighborUp { .. }
                            | transport::mesh_gossip::Event::Lagged { .. }
                            | transport::mesh_gossip::Event::Notice { .. }
                    )
                });
            self.view.events = events.events.into_iter().rev().take(16).collect();
        }
    }

    async fn synchronize(&mut self, runtime: &MeshRuntime, profile: &Profile) -> Result<()> {
        self.blocked_peers
            .retain(|id| profile.peers.iter().any(|peer| peer.endpoint_id == *id));
        let peers = routes(profile, &self.relays)
            .into_iter()
            .filter(|route| !self.blocked_peers.contains(&route.peer.endpoint_id))
            .collect::<Vec<_>>();
        if peers != self.applied_peers {
            runtime.set_peers(peers.clone()).await.map_err(failure)?;
            self.applied_peers = peers;
        }
        let removed: Vec<_> = self
            .applied_groups
            .keys()
            .filter(|topic| {
                !profile
                    .notification_groups
                    .iter()
                    .any(|group| &group.topic == *topic)
            })
            .copied()
            .collect();
        for topic in removed {
            runtime.leave(topic).await.map_err(failure)?;
            self.applied_groups.remove(&topic);
        }
        let mut issue = None;
        for original in &profile.notification_groups {
            let mut group = original.clone();
            group
                .peers
                .retain(|peer| !self.blocked_peers.contains(peer));
            if self.applied_groups.get(&group.topic) == Some(&group) {
                continue;
            }
            // Retire an old roster before a replacement that may have no route.
            if self.applied_groups.remove(&group.topic).is_some() {
                runtime.leave(group.topic).await.map_err(failure)?;
            }
            match runtime.join(group.topic, group.peers.clone()).await {
                Ok(()) => {
                    self.applied_groups.insert(group.topic, group.clone());
                }
                Err(error) => issue = Some(failure(error)),
            }
        }
        issue.map_or(Ok(()), Err)
    }

    /// A returned Profile has not been applied. The owner must commit it first,
    /// then poll with that committed value. A failed save grants no new scope.
    pub async fn execute(
        &mut self,
        command: Command,
        profile: &Profile,
        relays: Vec<String>,
    ) -> Result<Option<Profile>> {
        self.view.error.clear();
        match command {
            Command::Pause | Command::Resume => {
                let mut next = profile.clone();
                next.mesh_paused = matches!(command, Command::Pause);
                next.validate()?;
                return Ok(Some(next));
            }
            Command::GroupCreate { label, peers } => {
                let mut topic = [0; 32];
                getrandom::fill(&mut topic).map_err(|_| "Secure randomness is unavailable.")?;
                return self.group(profile, label, topic, peers).map(Some);
            }
            Command::GroupJoin { label, code, peers } => {
                return self
                    .group(profile, label, group_topic(&code)?, peers)
                    .map(Some);
            }
            Command::GroupLeave { topic } => {
                let topic = id(&topic)?;
                let mut next = profile.clone();
                if !next
                    .notification_groups
                    .iter()
                    .any(|group| group.topic == topic)
                {
                    return Err("The notification scope was not found.".into());
                }
                next.notification_groups
                    .retain(|group| group.topic != topic);
                next.validate()?;
                return Ok(Some(next));
            }
            Command::Refresh => {
                self.retry_ms = 0;
                self.poll(profile, relays).await;
                return Ok(None);
            }
            Command::ClearReceived => {
                self.view.received = None;
                return Ok(None);
            }
            Command::CancelReceive => {
                self.cancel_receive();
                return Ok(None);
            }
            other => {
                self.poll(profile, relays).await;
                let runtime = self
                    .runtime
                    .clone()
                    .ok_or("The mesh is still starting or paused. Saved peers remain available.")?;
                match other {
                    Command::NetworkChanged => runtime.network_change().await.map_err(failure)?,
                    Command::Notify { topic, change } => runtime
                        .notify(
                            id(&topic)?,
                            Notice {
                                generation: now_ms()?.max(1),
                                change,
                            },
                        )
                        .await
                        .map_err(failure)?,
                    Command::Import { label: name, data } => {
                        let name = label(&name)?;
                        if data.len() > MAX_IMPORT_BYTES.div_ceil(3) * 4 {
                            return Err(
                                "Choose a file no larger than 32 KiB for this blob import.".into(),
                            );
                        }
                        let bytes = STANDARD
                            .decode(data)
                            .map_err(|_| "Invalid file encoding.")?;
                        if bytes.is_empty() || bytes.len() > MAX_IMPORT_BYTES {
                            return Err("Choose a nonempty file no larger than 32 KiB.".into());
                        }
                        let size = bytes.len();
                        let hash = runtime.import_owned(bytes).await.map_err(failure)?;
                        self.view.imports.retain(|blob| blob.hash != hex(&hash));
                        self.view.imports.push(Imported {
                            hash: hex(&hash),
                            label: name,
                            bytes: size,
                        });
                    }
                    Command::Share { hash, peer } => {
                        let hash = id(&hash)?;
                        let peer = id(&peer)?;
                        if !profile.peers.iter().any(|saved| saved.endpoint_id == peer) {
                            return Err("Choose a saved linked recipient.".into());
                        }
                        let imported = self
                            .view
                            .imports
                            .iter()
                            .find(|blob| blob.hash == hex(&hash))
                            .ok_or("Import the local source before sharing it.")?
                            .clone();
                        let share = runtime
                            .grant(
                                peer,
                                hash,
                                now_ms()?.saturating_add(600_000),
                                (imported.bytes as u64).max(1) * 4,
                            )
                            .await
                            .map_err(failure)?;
                        self.view.shares.push(Shared {
                            grant: hex(&share.grant_id),
                            code: share_code(&share)?,
                            label: imported.label,
                            peer: hex(&peer),
                            bytes: share.size,
                            expires_ms: share.expires_ms,
                        });
                    }
                    Command::Receive { code } => {
                        if self.receiving.is_some() {
                            return Err("Finish or cancel the current receive first.".into());
                        }
                        let share = parse_share(&code)?;
                        if !profile.peers.iter().any(|peer| {
                            peer.endpoint_id == share.address.endpoint_id
                                && peer.certificate_sha256
                                    == share.address.server_certificate_sha256
                        }) {
                            return Err(
                                "Link and verify this sender before receiving its blob.".into()
                            );
                        }
                        if share.size > transport::mesh_runtime::MAX_BLOB_BYTES {
                            return Err("This blob exceeds the 4 MiB receive limit.".into());
                        }
                        self.progress.store(0, Ordering::Release);
                        self.receiving_from = Some(share.address.endpoint_id);
                        let progress = self.progress.clone();
                        self.receiving = Some(spawn(async move {
                            let mut bytes = Vec::with_capacity(share.size as usize);
                            let mut offset = 0;
                            loop {
                                let part =
                                    runtime.fetch_range(&share, offset).await.map_err(failure)?;
                                bytes.extend(part);
                                progress.store(bytes.len() as u64, Ordering::Release);
                                if bytes.len() as u64 >= share.size {
                                    break;
                                }
                                offset = bytes.len() as u64;
                            }
                            Ok(Received {
                                hash: hex(&share.hash),
                                sender: hex(&share.address.endpoint_id),
                                data: STANDARD.encode(&bytes),
                                bytes: bytes.len(),
                            })
                        }));
                    }
                    Command::Revoke { grant } => {
                        runtime.revoke(id(&grant)?).await.map_err(failure)?;
                        self.view.shares.retain(|share| share.grant != grant);
                    }
                    _ => return Err("Invalid mesh action.".into()),
                }
            }
        }
        Ok(None)
    }

    fn group(
        &self,
        profile: &Profile,
        name: String,
        topic: [u8; 32],
        peers: Vec<String>,
    ) -> Result<Profile> {
        let name = label(&name)?;
        if peers.is_empty() || peers.len() > 64 {
            return Err("Select the linked devices allowed in this notification scope.".into());
        }
        let peers = peers
            .iter()
            .map(|peer| id(peer))
            .collect::<Result<Vec<_>>>()?;
        let mut next = profile.clone();
        next.notification_groups
            .retain(|group| group.topic != topic);
        next.notification_groups.push(NotificationGroup {
            topic,
            label: name,
            peers,
        });
        next.validate()?;
        Ok(next)
    }
    pub async fn forget(&mut self, peer: [u8; 32]) -> Result<()> {
        self.blocked_peers.insert(peer);
        if self.receiving_from == Some(peer) {
            self.cancel_receive();
        }
        if self
            .view
            .received
            .as_ref()
            .is_some_and(|value| value.sender == hex(&peer))
        {
            self.view.received = None;
        }
        if let Some(runtime) = &self.runtime {
            runtime.revoke_peer(peer).await.map_err(failure)?;
        }
        self.view.shares.retain(|share| share.peer != hex(&peer));
        self.applied_peers
            .retain(|route| route.peer.endpoint_id != peer);
        for group in self.applied_groups.values_mut() {
            group.peers.retain(|id| *id != peer);
        }
        Ok(())
    }
    pub async fn shutdown(&mut self) {
        self.stop().await;
    }
    fn cancel_receive(&mut self) {
        if let Some(task) = self.receiving.take() {
            task.abort();
        }
        self.receiving_from = None;
    }
    async fn stop(&mut self) {
        #[cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]
        self.stop_lan().await;
        self.cancel_receive();
        if let Some(task) = self.starting.take() {
            task.abort();
            let _ = task.await;
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.stop().await;
        }
        self.applied_peers.clear();
        self.applied_groups.clear();
        self.cursor = 0;
        self.view.running = false;
        self.view.status = None;
        self.view.imports.clear();
        self.view.shares.clear();
        self.view.received = None;
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        #[cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]
        if let Some(task) = &self.lan_probe {
            task.abort();
        }
        if let Some(task) = &self.starting {
            task.abort();
        }
        if let Some(task) = &self.receiving {
            task.abort();
        }
    }
}

fn routes(profile: &Profile, relays: &[String]) -> Vec<PeerRoute> {
    profile
        .peers
        .iter()
        .map(|peer| {
            let saved = profile.peer_routes.iter().find(|route| route.peer == *peer);
            let mut approved = saved
                .map(|route| {
                    route
                        .relay_urls
                        .iter()
                        .filter(|relay| relays.contains(relay))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for relay in relays {
                if !approved.contains(relay) {
                    approved.push(relay.clone());
                }
            }
            // A descriptor has at most two hints; the installation's relay
            // policy may admit more. Prefer saved, confirmed routing hints.
            approved.truncate(2);
            PeerRoute {
                peer: *peer,
                relay_urls: approved,
                direct_addresses: saved
                    .map(|route| route.direct_addresses.clone())
                    .unwrap_or_default(),
            }
        })
        .collect()
}
pub fn id(value: &str) -> Result<[u8; 32]> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("Invalid mesh identifier.".into());
    }
    let mut result = [0; 32];
    for (i, byte) in result.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16)
            .map_err(|_| "Invalid mesh identifier.")?;
    }
    if result == [0; 32] {
        return Err("Invalid mesh identifier.".into());
    }
    Ok(result)
}
pub fn group_topic(code: &str) -> Result<[u8; 32]> {
    id(code
        .strip_prefix("BFG1-")
        .ok_or("Use a Bluefin notification group code.")?)
}
fn label(value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 160 || value.chars().any(char::is_control) {
        Err("Use a short label of up to 160 UTF-8 bytes.".into())
    } else {
        Ok(value.into())
    }
}
fn share_code(share: &BlobShare) -> Result<String> {
    Ok(format!(
        "BFB1-{}",
        STANDARD.encode(serde_json::to_vec(share).map_err(|_| "Invalid blob grant.")?)
    ))
}
pub fn parse_share(code: &str) -> Result<BlobShare> {
    if code.len() > MAX_CODE_BYTES {
        return Err("Blob grant size limit.".into());
    }
    let bytes = STANDARD
        .decode(
            code.strip_prefix("BFB1-")
                .ok_or("Use a Bluefin blob grant code.")?,
        )
        .map_err(|_| "Invalid blob grant encoding.")?;
    let share: BlobShare = serde_json::from_slice(&bytes).map_err(|_| "Invalid blob grant.")?;
    share.validate().map_err(failure)?;
    Ok(share)
}
fn failure(error: crate::Error) -> String {
    match error { crate::Error::Authentication=>"The peer or resource is not currently approved.".into(),crate::Error::TooLarge=>"The mesh operation exceeds the resource limit.".into(),crate::Error::Expired=>"This resource grant has expired.".into(),_=>"The protocol connection is unavailable. Saved devices and approved scopes are retained.".into() }
}
fn now_ms() -> Result<u64> {
    #[cfg(target_arch = "wasm32")]
    use n0_future::time::SystemTime;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::SystemTime;
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| "The system clock is unavailable.")?
        .as_millis()
        .try_into()
        .map_err(|_| "Invalid system clock.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(feature = "lan-discovery", not(target_arch = "wasm32")))]
    #[tokio::test]
    async fn a_lost_lan_subscription_restarts_with_the_same_publication_after_backoff() {
        let address = crate::ServerAddress {
            endpoint_id: [1; 32],
            server_certificate_sha256: [2; 32],
            service: crate::protocol::GOSSIP_SERVICE.into(),
            relay_urls: vec![],
            direct_addresses: vec!["192.0.2.1:4433".parse().unwrap()],
        };
        let mut manager = Manager::default();
        manager.ensure_lan(&address, &[]).await.unwrap();
        let original_key = manager.lan_key.clone();
        let lan = manager.lan.as_ref().unwrap();
        assert!(lan.is_running());
        lan.interrupt_subscription_for_test();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while manager.lan.as_ref().unwrap().is_running() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(manager.ensure_lan(&address, &[]).await.is_err());
        assert!(manager.lan.is_none() && manager.lan_key.is_none());
        assert!(manager.lan_retry_ms > now_ms().unwrap());
        manager.ensure_lan(&address, &[]).await.unwrap();
        assert!(
            manager.lan.is_none(),
            "repeated polls must preserve backoff"
        );
        manager.lan_retry_ms = 0;
        manager.ensure_lan(&address, &[]).await.unwrap();
        assert_eq!(manager.lan_key, original_key);
        assert!(manager.lan.as_ref().unwrap().is_running());
        assert!(
            manager.runtime.is_none(),
            "discovery cannot create a protocol owner"
        );
        manager.stop_lan().await;
    }

    #[test]
    fn commands_reject_account_fields_and_duplicate_fields_even_in_unit_variants() {
        #[derive(Deserialize)]
        struct Envelope {
            command: Command,
        }
        for action in [
            "refresh",
            "networkChanged",
            "pause",
            "resume",
            "clearReceived",
            "cancelReceive",
        ] {
            assert!(
                serde_json::from_value::<Command>(serde_json::json!({"action":action})).is_ok()
            );
            for key in [
                "deviceSeed",
                "relayAllowlist",
                "accessToken",
                "clientPlatform",
                "path",
            ] {
                let mut value = serde_json::json!({"action":action});
                value[key] = serde_json::json!("extra authority");
                assert!(serde_json::from_value::<Command>(value.clone()).is_err());
                assert!(
                    serde_json::from_value::<Envelope>(serde_json::json!({"command":value}))
                        .is_err()
                );
            }
        }
        let envelope: Envelope =
            serde_json::from_str(r#"{"command":{"action":"refresh"}}"#).unwrap();
        assert!(matches!(envelope.command, Command::Refresh));
        assert!(
            serde_json::from_str::<Command>(r#"{"action":"refresh","action":"pause"}"#).is_err()
        );
        assert!(
            serde_json::from_str::<Command>(
                r#"{"action":"import","label":"a","label":"b","data":"AQ=="}"#
            )
            .is_err()
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn managers_transfer_in_background_and_failed_forget_commit_stays_revoked() {
        let ai = DeviceIdentity::generate().unwrap();
        let bi = DeviceIdentity::generate().unwrap();
        let ar = MeshRuntime::start(&ai, "127.0.0.1:0".parse().unwrap(), vec![])
            .await
            .unwrap();
        let br = MeshRuntime::start(&bi, "127.0.0.1:0".parse().unwrap(), vec![])
            .await
            .unwrap();
        let aa = ar.status().await.unwrap().gossip_address;
        let ba = br.status().await.unwrap().gossip_address;
        let ap = crate::device_link::Peer {
            endpoint_id: aa.endpoint_id,
            certificate_sha256: aa.server_certificate_sha256,
        };
        let bp = crate::device_link::Peer {
            endpoint_id: ba.endpoint_id,
            certificate_sha256: ba.server_certificate_sha256,
        };
        let mut pa = Profile::new(*ai.export_seed());
        pa.remember(bp).unwrap();
        pa.remember_route(bp, ba.relay_urls, ba.direct_addresses)
            .unwrap();
        let mut pb = Profile::new(*bi.export_seed());
        pb.remember(ap).unwrap();
        pb.remember_route(ap, aa.relay_urls, aa.direct_addresses)
            .unwrap();
        let mut a = Manager::default();
        a.runtime = Some(Arc::new(ar));
        let mut b = Manager::default();
        b.runtime = Some(Arc::new(br));
        a.poll(&pa, vec![]).await;
        b.poll(&pb, vec![]).await;
        let next = a
            .execute(
                Command::GroupCreate {
                    label: "Explicit scope".into(),
                    peers: vec![hex(&bp.endpoint_id)],
                },
                &pa,
                vec![],
            )
            .await
            .unwrap()
            .unwrap();
        assert!(
            a.runtime
                .as_ref()
                .unwrap()
                .status()
                .await
                .unwrap()
                .topics
                .is_empty(),
            "prepared consent has no authority before commit"
        );
        pa = next;
        a.poll(&pa, vec![]).await;
        assert_eq!(
            a.runtime
                .as_ref()
                .unwrap()
                .status()
                .await
                .unwrap()
                .topics
                .len(),
            1
        );
        let data = vec![6; 30_000];
        a.execute(
            Command::Import {
                label: "Owned sample".into(),
                data: STANDARD.encode(&data),
            },
            &pa,
            vec![],
        )
        .await
        .unwrap();
        let hash = a.snapshot().imports[0].hash.clone();
        a.execute(
            Command::Share {
                hash,
                peer: hex(&bp.endpoint_id),
            },
            &pa,
            vec![],
        )
        .await
        .unwrap();
        let code = a.snapshot().shares[0].code.clone();
        b.execute(Command::Receive { code: code.clone() }, &pb, vec![])
            .await
            .unwrap();
        assert!(
            b.snapshot().receiving,
            "receive task leaves the owner available for other commands"
        );
        tokio::time::timeout(std::time::Duration::from_secs(8), async {
            while b.receiving.is_some() {
                b.poll(&pb, vec![]).await;
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            STANDARD
                .decode(&b.snapshot().received.unwrap().data)
                .unwrap(),
            data
        );
        b.forget(ap.endpoint_id).await.unwrap();
        // Simulate a failed protected-store commit: the old profile still has
        // this peer, but normal status polling must not undo local revocation.
        b.poll(&pb, vec![]).await;
        assert!(
            b.runtime
                .as_ref()
                .unwrap()
                .status()
                .await
                .unwrap()
                .peers
                .is_empty()
        );
        assert!(b.snapshot().received.is_none());
        b.execute(Command::Receive { code }, &pb, vec![])
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while b.receiving.is_some() {
                b.poll(&pb, vec![]).await;
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(b.snapshot().received.is_none());
        assert!(!b.snapshot().error.is_empty());
        a.shutdown().await;
        b.shutdown().await;
    }
    #[test]
    fn explicit_groups_routes_and_codes_do_not_create_pairing_or_resource_grants() {
        let mut profile = Profile::new([1; 32]);
        let manager = Manager::default();
        assert!(
            manager
                .group(&profile, "Library".into(), [3; 32], vec![hex(&[4; 32])])
                .is_err()
        );
        let peer = crate::device_link::Peer {
            endpoint_id: [4; 32],
            certificate_sha256: [5; 32],
        };
        profile.remember(peer).unwrap();
        let next = manager
            .group(&profile, "Library".into(), [3; 32], vec![hex(&[4; 32])])
            .unwrap();
        assert!(profile.notification_groups.is_empty());
        assert_eq!(next.notification_groups.len(), 1);
        assert_eq!(
            group_topic(&format!("BFG1-{}", hex(&[3; 32]))).unwrap(),
            [3; 32]
        );
        assert!(group_topic(&format!("BFG1-{}", "A".repeat(64))).is_err());
        assert!(parse_share("BFB1-eyJwYXRoIjoiL2V0Yy9wYXNzd2QifQ==").is_err());
        assert_eq!(routes(&next, &[])[0].peer, peer);
        assert!(routes(&next, &[])[0].relay_urls.is_empty());
    }
}
