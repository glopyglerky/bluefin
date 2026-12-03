//! Upstream HyParView/Plumtree over authenticated Bluefin PQ channels.
//!
//! Topic admission is an explicit local policy decision. Learned membership
//! never adds a route or resource grant. Gossip carries typed invalidation
//! hints only, never catalog entries, media bytes, credentials or permissions.
//! An event tells the application to refresh through its current grant checks.
//! The sender of a forwarded notice is not its original publisher.
//!
//! Every peer has a bounded independent queue. A slow connection cannot stall
//! the state machine, other topics or healthy peers. Upstream's SendDropped and
//! timer inputs retain its repair behavior. Rejoining also emits NeighborUp so
//! the application can reconcile authoritative durable state after an outage.

use super::mesh_protocol_platform::{
    Duration, Instant, JoinHandle, JoinSet, MissedTickBehavior, interval, spawn, start_endpoint,
    timeout,
};
use super::{DeviceIdentity, PqcConnection, PqcEndpoint};
use crate::{Error, Result, ServerAddress};
use iroh_gossip::proto::{self, topic};
use rand::{SeedableRng, rngs::StdRng};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    net::SocketAddr,
    sync::{Arc, RwLock, Weak},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, oneshot};

pub const SERVICE: &str = crate::protocol::GOSSIP_SERVICE;
pub type Topic = [u8; 32];
type PeerId = [u8; 32];
type Policies = Arc<RwLock<BTreeMap<Topic, BTreeMap<PeerId, ServerAddress>>>>;
const MAX_TOPICS: usize = 32;
const MAX_PEERS: usize = 64;
const MAX_WIRE: usize = 8192;
const MAX_TIMERS: usize = 8192;
// Reserve an independent timer share for every admitted topic. One busy
// roster must not consume another topic's expiry or topology-repair timers.
const MAX_TIMERS_PER_TOPIC: usize = MAX_TIMERS / MAX_TOPICS;
const MAX_CHANNELS_PER_PEER: usize = 2;
const PEER_QUEUE: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Catalog,
    Sharing,
    Connections,
}

/// No private resource identifiers or payloads are included. Repeated hints
/// for one generation are naturally deduplicated by the upstream message hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notice {
    pub generation: u64,
    pub change: Change,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    Connecting,
    Connected,
    Retrying,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    PeerStatus {
        peer: PeerId,
        phase: Phase,
        last_error: Option<String>,
    },
    NeighborUp {
        topic: Topic,
        peer: PeerId,
    },
    NeighborDown {
        topic: Topic,
        peer: PeerId,
    },
    Notice {
        topic: Topic,
        via: PeerId,
        notice: Notice,
    },
    /// The app should refresh current state; this is not a data-loss receipt.
    Lagged {
        topic: Topic,
    },
}

#[derive(Clone, Serialize, Deserialize)]
struct Wire {
    topic: Topic,
    message: topic::Message<PeerId>,
}

// The pinned 0.102.0 sans-I/O API exposes Message::kind but keeps payload
// fields private. This minimal serde view checks its public wire encoding
// before the state machine can cache or forward a data message. The real
// three-node conformance test exercises this view against upstream output.
#[derive(Deserialize)]
enum NoticeFrame {
    Swarm,
    Gossip(NoticeMessage),
}
#[derive(Deserialize)]
enum NoticeMessage {
    Gossip(NoticeEnvelope),
}
#[derive(Deserialize)]
struct NoticeEnvelope {
    id: [u8; 32],
    content: Vec<u8>,
    scope: proto::DeliveryScope,
}

fn valid_notice_payload(message: &topic::Message<PeerId>) -> bool {
    if !matches!(message.kind(), proto::state::MessageKind::Data) {
        return true;
    }
    let Ok(bytes) = postcard::to_stdvec(message) else {
        return false;
    };
    if bytes.len() > 96 {
        return false;
    }
    let Ok(NoticeFrame::Gossip(NoticeMessage::Gossip(payload))) = postcard::from_bytes(&bytes)
    else {
        return false;
    };
    let _scope = payload.scope;
    *iroh_blobs::Hash::new(&payload.content).as_bytes() == payload.id
        && postcard::from_bytes::<Notice>(&payload.content)
            .is_ok_and(|notice| notice.generation != 0)
}

enum Input {
    Join {
        topic: Topic,
        peers: Vec<ServerAddress>,
        reply: oneshot::Sender<Result<()>>,
    },
    Leave {
        topic: Topic,
        reply: oneshot::Sender<()>,
    },
    Notify {
        topic: Topic,
        notice: Notice,
        reply: oneshot::Sender<Result<()>>,
    },
    Wire {
        peer: PeerId,
        certificate: [u8; 32],
        wire: Wire,
        reply: oneshot::Sender<bool>,
    },
    Disconnected {
        peer: PeerId,
        topic: Topic,
    },
    Dropped {
        peer: PeerId,
        wire: Wire,
    },
}

struct TopicState {
    epoch: u64,
    state: topic::State<PeerId, StdRng>,
}
struct Outbound {
    sender: mpsc::Sender<Wire>,
    worker: JoinHandle<()>,
}
impl Drop for Outbound {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

pub struct GossipNode {
    endpoint: PqcEndpoint,
    input: mpsc::Sender<Input>,
    events: broadcast::Sender<Event>,
    workers: Vec<JoinHandle<()>>,
}

impl GossipNode {
    pub async fn start(
        identity: &DeviceIdentity,
        bind: SocketAddr,
        relays: Vec<String>,
    ) -> Result<Self> {
        let endpoint = start_endpoint(identity, bind, relays, SERVICE).await?;
        let (input, receiver) = mpsc::channel(256);
        let (events, _) = broadcast::channel(256);
        let policies: Policies = Arc::new(RwLock::new(BTreeMap::new()));
        let actor = Actor {
            me: endpoint.endpoint_id(),
            endpoint: endpoint.clone(),
            input: input.clone(),
            receiver,
            events: events.clone(),
            policies: policies.clone(),
            topics: BTreeMap::new(),
            outbound: BTreeMap::new(),
            timers: Vec::new(),
            next_epoch: 0,
            traffic: BTreeMap::new(),
        };
        let workers = vec![
            spawn(actor.run()),
            spawn(listen(endpoint.clone(), input.clone(), policies)),
        ];
        Ok(Self {
            endpoint,
            input,
            events,
            workers,
        })
    }

    pub fn address(&self) -> Result<ServerAddress> {
        self.endpoint.server_address()
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Replace this topic's explicitly approved peer roster. Call only from
    /// local trusted sharing policy. A saved pairing alone does not call join.
    /// At acknowledgement, new inbound messages and queued outbound packets
    /// use the new roster. A packet whose send already started may still arrive;
    /// membership removal cannot recall bytes already admitted for transmission.
    pub async fn join(&self, topic: Topic, peers: Vec<ServerAddress>) -> Result<()> {
        let (reply, rx) = oneshot::channel();
        self.input
            .send(Input::Join {
                topic,
                peers,
                reply,
            })
            .await
            .map_err(|_| Error::Closed)?;
        rx.await.map_err(|_| Error::Closed)?
    }

    pub async fn leave(&self, topic: Topic) -> Result<()> {
        let (reply, rx) = oneshot::channel();
        self.input
            .send(Input::Leave { topic, reply })
            .await
            .map_err(|_| Error::Closed)?;
        rx.await.map_err(|_| Error::Closed)
    }

    pub async fn notify(&self, topic: Topic, notice: Notice) -> Result<()> {
        let (reply, rx) = oneshot::channel();
        self.input
            .send(Input::Notify {
                topic,
                notice,
                reply,
            })
            .await
            .map_err(|_| Error::Closed)?;
        rx.await.map_err(|_| Error::Closed)?
    }

    pub async fn network_change(&self) {
        self.endpoint.network_change().await;
    }

    pub async fn shutdown(mut self) {
        self.stop().await;
        for worker in self.workers.drain(..) {
            worker.abort();
            let _ = worker.await;
        }
    }

    pub async fn stop(&self) {
        self.endpoint.close().await;
        for worker in &self.workers {
            worker.abort();
        }
    }
}
impl Drop for GossipNode {
    fn drop(&mut self) {
        for worker in &self.workers {
            worker.abort();
        }
    }
}

struct Actor {
    me: PeerId,
    endpoint: PqcEndpoint,
    input: mpsc::Sender<Input>,
    receiver: mpsc::Receiver<Input>,
    events: broadcast::Sender<Event>,
    policies: Policies,
    topics: BTreeMap<Topic, TopicState>,
    outbound: BTreeMap<PeerId, Outbound>,
    timers: Vec<(Instant, Topic, u64, topic::Timer<PeerId>)>,
    next_epoch: u64,
    traffic: BTreeMap<PeerId, (Instant, usize)>,
}

impl Actor {
    async fn run(mut self) {
        let mut clock = interval(Duration::from_millis(100));
        clock.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                input = self.receiver.recv() => {
                    let Some(input) = input else { break; };
                    self.input(input);
                }
                _ = clock.tick() => {
                    let now = Instant::now();
                    let mut due = Vec::new();
                    let mut i = 0;
                    while i < self.timers.len() {
                        if self.timers[i].0 <= now { due.push(self.timers.swap_remove(i)); }
                        else { i += 1; }
                    }
                    for (_, topic, epoch, timer) in due {
                        if self.topics.get(&topic).is_some_and(|state| state.epoch == epoch) {
                            self.drive(topic, topic::InEvent::TimerExpired(timer));
                        }
                    }
                }
            }
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Join {
                topic,
                peers,
                reply,
            } => {
                let result = self.join(topic, peers);
                let _ = reply.send(result);
            }
            Input::Leave { topic, reply } => {
                self.topics.remove(&topic);
                if let Ok(mut policies) = self.policies.write() {
                    policies.remove(&topic);
                }
                self.timers.retain(|(_, id, _, _)| *id != topic);
                self.prune_outbound();
                let _ = reply.send(());
            }
            Input::Notify {
                topic,
                notice,
                reply,
            } => {
                let result = if !self.topics.contains_key(&topic) || notice.generation == 0 {
                    Err(Error::InvalidFields)
                } else {
                    match postcard::to_stdvec(&notice) {
                        Ok(bytes) => {
                            self.drive(
                                topic,
                                topic::InEvent::Command(proto::Command::Broadcast(
                                    bytes.into(),
                                    proto::Scope::Swarm,
                                )),
                            );
                            Ok(())
                        }
                        Err(_) => Err(Error::InvalidMessage),
                    }
                };
                let _ = reply.send(result);
            }
            Input::Wire {
                peer,
                certificate,
                wire,
                reply,
            } => {
                let allowed = permitted(&self.policies, wire.topic, peer)
                    .is_some_and(|route| route.server_certificate_sha256 == certificate)
                    && valid_notice_payload(&wire.message)
                    && self.admit_frame(peer, &wire);
                if allowed {
                    self.drive(wire.topic, topic::InEvent::RecvMessage(peer, wire.message));
                }
                let _ = reply.send(allowed);
            }
            Input::Disconnected { peer, topic } => {
                self.drive(topic, topic::InEvent::PeerDisconnected(peer))
            }
            Input::Dropped { peer, wire } => {
                self.drive(wire.topic, topic::InEvent::SendDropped(peer, wire.message))
            }
        }
    }

    fn join(&mut self, topic: Topic, peers: Vec<ServerAddress>) -> Result<()> {
        if topic == [0; 32]
            || peers.len() > MAX_PEERS
            || (!self.topics.contains_key(&topic) && self.topics.len() >= MAX_TOPICS)
        {
            return Err(Error::TooLarge);
        }
        let mut roster = BTreeMap::new();
        for route in peers {
            if route.relay_urls.is_empty() && route.direct_addresses.is_empty() {
                if route.endpoint_id == [0; 32] || route.server_certificate_sha256 == [0; 32] {
                    return Err(Error::InvalidFields);
                }
            } else {
                route.validate()?;
            }
            if route.service != SERVICE || route.endpoint_id == self.me {
                return Err(Error::InvalidFields);
            }
            if roster.insert(route.endpoint_id, route).is_some() {
                return Err(Error::InvalidFields);
            }
        }
        {
            let current = self.policies.read().map_err(|_| Error::Closed)?;
            let mut all = std::collections::BTreeSet::new();
            for (id, peers) in current.iter() {
                if *id != topic {
                    all.extend(peers.keys().copied());
                }
            }
            all.extend(roster.keys().copied());
            if all.len() > MAX_PEERS {
                return Err(Error::TooLarge);
            }
        }
        let peers = roster.keys().copied().collect();
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).map_err(|_| Error::Randomness)?;
        self.next_epoch = self.next_epoch.checked_add(1).ok_or(Error::TooLarge)?;
        let state = topic::State::with_rng(
            self.me,
            Some(proto::PeerData::default()),
            proto::Config::default(),
            StdRng::from_seed(seed),
        );
        self.policies
            .write()
            .map_err(|_| Error::Closed)?
            .insert(topic, roster);
        self.topics.insert(
            topic,
            TopicState {
                epoch: self.next_epoch,
                state,
            },
        );
        self.timers.retain(|(_, id, _, _)| *id != topic);
        self.prune_outbound();
        self.drive(topic, topic::InEvent::Command(proto::Command::Join(peers)));
        Ok(())
    }

    fn prune_outbound(&mut self) {
        if let Ok(policies) = self.policies.read() {
            self.outbound
                .retain(|peer, _| policies.values().any(|roster| roster.contains_key(peer)));
            self.traffic
                .retain(|peer, _| policies.values().any(|roster| roster.contains_key(peer)));
        }
    }

    fn admit_frame(&mut self, peer: PeerId, wire: &Wire) -> bool {
        let Ok(bytes) = postcard::to_stdvec(wire) else {
            return false;
        };
        let now = Instant::now();
        let budget = self.traffic.entry(peer).or_insert((now, 0));
        if now.duration_since(budget.0) >= Duration::from_secs(1) {
            *budget = (now, 0);
        }
        // Bounds upstream's time-based message caches as well as input work.
        // Payloads are separately restricted to tiny typed notices.
        if bytes.len() > (16 * 1024usize).saturating_sub(budget.1) {
            return false;
        }
        budget.1 += bytes.len();
        true
    }

    fn drive(&mut self, topic: Topic, input: topic::InEvent<PeerId>) {
        let Some(state) = self.topics.get_mut(&topic) else {
            return;
        };
        let epoch = state.epoch;
        let output = state.state.handle(input, Instant::now()).collect();
        if !self.deliver_output(topic, epoch, output) {
            self.recover_topic_after_timer_overflow(topic);
        }
    }

    fn deliver_output(
        &mut self,
        topic: Topic,
        epoch: u64,
        mut output: VecDeque<topic::OutEvent<PeerId>>,
    ) -> bool {
        let mut topic_timers = self
            .timers
            .iter()
            .filter(|(_, id, _, _)| *id == topic)
            .count();
        while let Some(event) = output.pop_front() {
            match event {
                topic::OutEvent::SendMessage(peer, message) => {
                    if permitted(&self.policies, topic, peer).is_none() {
                        continue;
                    }
                    if !self.outbound.contains_key(&peer) {
                        let (sender, receiver) = mpsc::channel(PEER_QUEUE);
                        let worker = spawn(send_peer(
                            peer,
                            receiver,
                            self.endpoint.clone(),
                            self.policies.clone(),
                            self.input.clone(),
                            self.events.clone(),
                        ));
                        self.outbound.insert(peer, Outbound { sender, worker });
                    }
                    let wire = Wire { topic, message };
                    if let Err(error) = self.outbound[&peer].sender.try_send(wire) {
                        let wire = error.into_inner();
                        if let Some(state) = self.topics.get_mut(&topic) {
                            output.extend(state.state.handle(
                                topic::InEvent::SendDropped(peer, wire.message),
                                Instant::now(),
                            ));
                        }
                        let _ = self.events.send(Event::Lagged { topic });
                    }
                }
                topic::OutEvent::EmitEvent(event) => {
                    let event = match event {
                        proto::Event::NeighborUp(peer) => Some(Event::NeighborUp { topic, peer }),
                        proto::Event::NeighborDown(peer) => {
                            Some(Event::NeighborDown { topic, peer })
                        }
                        proto::Event::Received(event) => {
                            postcard::from_bytes::<Notice>(&event.content)
                                .ok()
                                .filter(|notice| notice.generation != 0)
                                .map(|notice| Event::Notice {
                                    topic,
                                    via: event.delivered_from,
                                    notice,
                                })
                        }
                        _ => None,
                    };
                    if let Some(event) = event {
                        let _ = self.events.send(event);
                    }
                }
                topic::OutEvent::ScheduleTimer(delay, timer) => {
                    if topic_timers < MAX_TIMERS_PER_TOPIC && self.timers.len() < MAX_TIMERS {
                        self.timers
                            .push((Instant::now() + delay, topic, epoch, timer));
                        topic_timers += 1;
                    } else {
                        // Upstream has already set its scheduled flags and
                        // retained state for this timer. Never leave that
                        // state alive with a silently discarded timer.
                        return false;
                    }
                }
                // These are protocol suggestions, never new policy or routes.
                topic::OutEvent::PeerData(_, _) | topic::OutEvent::DisconnectPeer(_) => {}
                _ => {}
            }
        }
        true
    }

    fn recover_topic_after_timer_overflow(&mut self, topic: Topic) {
        let _ = self.events.send(Event::Lagged { topic });
        self.topics.remove(&topic);
        self.timers.retain(|(_, id, _, _)| *id != topic);

        let restarted = (|| -> Result<bool> {
            let peers = self
                .policies
                .read()
                .map_err(|_| Error::Closed)?
                .get(&topic)
                .ok_or(Error::Closed)?
                .keys()
                .copied()
                .collect();
            let mut seed = [0; 32];
            getrandom::fill(&mut seed).map_err(|_| Error::Randomness)?;
            self.next_epoch = self.next_epoch.checked_add(1).ok_or(Error::TooLarge)?;
            let epoch = self.next_epoch;
            let mut state = topic::State::with_rng(
                self.me,
                Some(proto::PeerData::default()),
                proto::Config::default(),
                StdRng::from_seed(seed),
            );
            let output = state
                .handle(
                    topic::InEvent::Command(proto::Command::Join(peers)),
                    Instant::now(),
                )
                .collect();
            self.topics.insert(topic, TopicState { epoch, state });
            // Attempt recovery once, without recursively resetting if even
            // the bounded initial roster cannot fit. Existing queued notices
            // remain hints only and use the same unchanged admission policy.
            Ok(self.deliver_output(topic, epoch, output))
        })();
        if !matches!(restarted, Ok(true)) {
            self.topics.remove(&topic);
            self.timers.retain(|(_, id, _, _)| *id != topic);
            if let Ok(mut policies) = self.policies.write() {
                policies.remove(&topic);
            }
            self.prune_outbound();
        }
    }
}

fn permitted(policies: &Policies, topic: Topic, peer: PeerId) -> Option<ServerAddress> {
    policies.read().ok()?.get(&topic)?.get(&peer).cloned()
}

async fn send_peer(
    peer: PeerId,
    mut receiver: mpsc::Receiver<Wire>,
    endpoint: PqcEndpoint,
    policies: Policies,
    input: mpsc::Sender<Input>,
    events: broadcast::Sender<Event>,
) {
    let mut connection: Option<PqcConnection> = None;
    let mut active_certificate = None;
    loop {
        let wire = match timeout(Duration::from_secs(10), receiver.recv()).await {
            Ok(Some(wire)) => wire,
            Ok(None) => break,
            Err(_) => {
                if let Some(mut conn) = connection.take() {
                    conn.close().await;
                    let _ = events.send(Event::PeerStatus {
                        peer,
                        phase: Phase::Idle,
                        last_error: None,
                    });
                }
                continue;
            }
        };
        let Some(route) = permitted(&policies, wire.topic, peer) else {
            continue;
        };
        if active_certificate != Some(route.server_certificate_sha256) {
            if let Some(mut conn) = connection.take() {
                conn.abort();
            }
        }
        let result = async {
            if connection.as_ref().is_none_or(PqcConnection::is_closed) {
                let _ = events.send(Event::PeerStatus {
                    peer,
                    phase: Phase::Connecting,
                    last_error: None,
                });
                connection = Some(endpoint.connect_server(&route).await?);
                active_certificate = Some(route.server_certificate_sha256);
            }
            let conn = connection.as_mut().ok_or(Error::Closed)?;
            // Connecting can await for seconds. Recheck scope admission after
            // that wait, immediately before admitting this frame for sending.
            if permitted(&policies, wire.topic, peer).is_none_or(|current| {
                current.server_certificate_sha256 != route.server_certificate_sha256
            }) {
                return Err(Error::Authentication);
            }
            let bytes = postcard::to_stdvec(&wire).map_err(|_| Error::InvalidMessage)?;
            if bytes.len() > MAX_WIRE {
                return Err(Error::TooLarge);
            }
            conn.send_frame(&bytes).await?;
            let accepted: bool = conn.receive().await?;
            if accepted {
                let _ = events.send(Event::PeerStatus {
                    peer,
                    phase: Phase::Connected,
                    last_error: None,
                });
                Ok(())
            } else {
                Err(Error::Authentication)
            }
        }
        .await;
        if let Err(error) = result {
            let failure = match error {
                Error::Authentication => "peer_not_authorized",
                Error::Timeout => "peer_timeout",
                Error::TooLarge => "peer_limit",
                _ => "peer_unreachable",
            };
            let _ = events.send(Event::PeerStatus {
                peer,
                phase: Phase::Retrying,
                last_error: Some(failure.into()),
            });
            if let Some(mut conn) = connection.take() {
                conn.abort();
            }
            let topic = wire.topic;
            if input.send(Input::Dropped { peer, wire }).await.is_err() {
                break;
            }
            if input
                .send(Input::Disconnected { peer, topic })
                .await
                .is_err()
            {
                break;
            }
        }
    }
    if let Some(mut conn) = connection {
        conn.close().await;
    }
}

fn peer_channel_slot(
    limits: &mut BTreeMap<PeerId, Weak<Semaphore>>,
    peer: PeerId,
) -> Option<OwnedSemaphorePermit> {
    // Only active permits keep a limit alive. Completed/cancelled workers
    // cannot accumulate dead entries as the paired roster changes.
    limits.retain(|_, limit| limit.strong_count() > 0);
    let limit = limits
        .get(&peer)
        .and_then(Weak::upgrade)
        .unwrap_or_else(|| {
            let limit = Arc::new(Semaphore::new(MAX_CHANNELS_PER_PEER));
            limits.insert(peer, Arc::downgrade(&limit));
            limit
        });
    limit.try_acquire_owned().ok()
}

fn admitted_peer(policies: &Policies, peer: PeerId, certificate: Option<[u8; 32]>) -> bool {
    policies.read().is_ok_and(|topics| {
        topics.values().any(|roster| {
            roster.get(&peer).is_some_and(|route| {
                certificate.is_none_or(|pin| pin == route.server_certificate_sha256)
            })
        })
    })
}

async fn listen(endpoint: PqcEndpoint, input: mpsc::Sender<Input>, policies: Policies) {
    let semaphore = Arc::new(Semaphore::new(MAX_PEERS));
    let mut peer_limits = BTreeMap::new();
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            incoming = endpoint.incoming() => {
                let Ok(incoming) = incoming else { break; };
                // The outer key is only a cheap admission/rate-limit hint.
                // Full inner PQ authentication and each frame's topic policy
                // remain mandatory. Route probes use the sibling blob service
                // so discovery does not require joining a notification group.
                let peer = incoming.remote_endpoint_id();
                if !admitted_peer(&policies, peer, None) { incoming.refuse(); continue; }
                let Ok(slot) = semaphore.clone().try_acquire_owned() else { incoming.refuse(); continue; };
                let Some(peer_slot) = peer_channel_slot(&mut peer_limits, peer) else { incoming.refuse(); continue; };
                let input = input.clone();
                let policies = policies.clone();
                tasks.spawn(async move {
                    let _slot = slot;
                    let _peer_slot = peer_slot;
                    if let Ok(mut conn) = incoming.authenticate().await {
                        if let Some(device) = conn.peer_device() {
                            if admitted_peer(&policies, peer, Some(device.certificate_sha256())) {
                                let _ = receive_peer(&mut conn, input).await;
                            }
                        }
                        conn.abort();
                    }
                });
            }
            _ = tasks.join_next(), if !tasks.is_empty() => {}
        }
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
}

async fn receive_peer(conn: &mut PqcConnection, input: mpsc::Sender<Input>) -> Result<()> {
    let peer: iroh::EndpointId = conn
        .remote_endpoint()
        .parse()
        .map_err(|_| Error::Authentication)?;
    let certificate = conn
        .peer_device()
        .ok_or(Error::Authentication)?
        .certificate_sha256();
    loop {
        let bytes = conn.receive_frame().await?;
        if bytes.len() > MAX_WIRE {
            return Err(Error::TooLarge);
        }
        let wire = postcard::from_bytes(&bytes).map_err(|_| Error::InvalidMessage)?;
        let (reply, rx) = oneshot::channel();
        input
            .send(Input::Wire {
                peer: *peer.as_bytes(),
                certificate,
                wire,
                reply,
            })
            .await
            .map_err(|_| Error::Closed)?;
        let accepted = rx.await.map_err(|_| Error::Closed)?;
        conn.send(&accepted).await?;
        if !accepted {
            return Err(Error::Authentication);
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn one_peer_cannot_fill_inbound_channels_and_cancelled_slots_are_reusable() {
        let mut limits = BTreeMap::new();
        let first = peer_channel_slot(&mut limits, [1; 32]).unwrap();
        let second = peer_channel_slot(&mut limits, [1; 32]).unwrap();
        assert!(peer_channel_slot(&mut limits, [1; 32]).is_none());
        let unrelated = peer_channel_slot(&mut limits, [2; 32]).unwrap();
        drop(first);
        let replacement = peer_channel_slot(&mut limits, [1; 32]).unwrap();
        drop((second, replacement, unrelated));
        let _new = peer_channel_slot(&mut limits, [3; 32]).unwrap();
        assert_eq!(limits.len(), 1, "retired peer counters accumulated");
    }

    fn missing_notices(start: u32, count: u32) -> topic::Message<PeerId> {
        // Exercise upstream's actual public serde wire representation. Each
        // missing hash sets its internal graft_timer_scheduled flag.
        let announced: Vec<_> = (start..start + count)
            .map(|number| {
                let mut id = [0u8; 32];
                id[..4].copy_from_slice(&number.to_le_bytes());
                serde_json::json!({"id": id, "round": 0})
            })
            .collect();
        serde_json::from_value(serde_json::json!({"Gossip": {"IHave": announced}})).unwrap()
    }

    #[tokio::test]
    async fn timer_overflow_recovers_only_affected_topic_and_reschedules_missing_hashes() {
        let identity = DeviceIdentity::generate().unwrap();
        let endpoint = start_endpoint(&identity, "127.0.0.1:0".parse().unwrap(), vec![], SERVICE)
            .await
            .unwrap();
        let (input, receiver) = mpsc::channel(256);
        let (events, mut observed) = broadcast::channel(256);
        let mut actor = Actor {
            me: endpoint.endpoint_id(),
            endpoint,
            input,
            receiver,
            events,
            policies: Arc::new(RwLock::new(BTreeMap::new())),
            topics: BTreeMap::new(),
            outbound: BTreeMap::new(),
            timers: Vec::new(),
            next_epoch: 0,
            traffic: BTreeMap::new(),
        };
        let busy = [51; 32];
        let healthy = [52; 32];
        let peer = [53; 32];
        let certificate = [54; 32];
        actor
            .join(
                busy,
                vec![ServerAddress {
                    endpoint_id: peer,
                    server_certificate_sha256: certificate,
                    relay_urls: vec![],
                    direct_addresses: vec![],
                    service: SERVICE.into(),
                }],
            )
            .unwrap();
        actor.join(healthy, vec![]).unwrap();
        actor.drive(
            busy,
            topic::InEvent::RecvMessage(
                peer,
                serde_json::from_value(serde_json::json!({"Swarm": {"Join": null}})).unwrap(),
            ),
        );
        assert!(actor.topics[&busy].state.has_active_peers());
        actor.drive(
            healthy,
            topic::InEvent::Command(proto::Command::Broadcast(
                postcard::to_stdvec(&Notice {
                    generation: 1,
                    change: Change::Connections,
                })
                .unwrap()
                .into(),
                proto::Scope::Swarm,
            )),
        );
        let busy_epoch = actor.topics[&busy].epoch;
        let healthy_epoch = actor.topics[&healthy].epoch;
        let healthy_timers: Vec<_> = actor
            .timers
            .iter()
            .filter(|(_, id, _, _)| *id == healthy)
            .cloned()
            .collect();
        assert!(!healthy_timers.is_empty());

        // Three legal-size frames fit the peer traffic budget but request more
        // timers than one topic's share of the global bounded scheduler.
        for batch in 0..3 {
            let (reply, accepted) = oneshot::channel();
            actor.input(Input::Wire {
                peer,
                certificate,
                wire: Wire {
                    topic: busy,
                    message: missing_notices(1 + batch * 96, 96),
                },
                reply,
            });
            assert!(accepted.await.unwrap());
        }

        let recovered_epoch = actor.topics[&busy].epoch;
        assert_ne!(
            recovered_epoch, busy_epoch,
            "upstream state kept lost timers"
        );
        assert_eq!(actor.topics[&healthy].epoch, healthy_epoch);
        assert_eq!(
            actor
                .timers
                .iter()
                .filter(|(_, id, _, _)| *id == healthy)
                .cloned()
                .collect::<Vec<_>>(),
            healthy_timers,
            "one topic's overload changed another topic's expiry and repair"
        );
        assert!(
            actor
                .timers
                .iter()
                .all(|(_, id, epoch, _)| { *id != busy || *epoch == recovered_epoch })
        );
        assert!(actor.timers.len() <= MAX_TIMERS);
        assert!(permitted(&actor.policies, busy, peer).is_some());
        assert!(
            std::iter::from_fn(|| observed.try_recv().ok())
                .any(|event| matches!(event, Event::Lagged { topic } if topic == busy))
        );

        actor.drive(
            busy,
            topic::InEvent::RecvMessage(
                peer,
                serde_json::from_value(serde_json::json!({"Swarm": {"Join": null}})).unwrap(),
            ),
        );
        assert!(actor.topics[&busy].state.has_active_peers());
        let before = actor.timers.len();
        actor.drive(
            busy,
            topic::InEvent::RecvMessage(peer, missing_notices(1, 1)),
        );
        assert_eq!(
            actor.timers.len(),
            before + 1,
            "the recovered state still believed a missing hash had a timer"
        );
        actor.endpoint.close().await;
    }

    async fn neighbor(events: &mut broadcast::Receiver<Event>, peer: PeerId) {
        timeout(Duration::from_secs(15), async {
            loop { if matches!(events.recv().await.unwrap(), Event::NeighborUp { peer: p, .. } if p == peer) { break; } }
        }).await.unwrap();
    }

    #[tokio::test]
    async fn three_pq_peers_forward_hints_without_granting_resources() {
        let a = GossipNode::start(
            &DeviceIdentity::generate().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let b = GossipNode::start(
            &DeviceIdentity::generate().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let c = GossipNode::start(
            &DeviceIdentity::generate().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let topic = [3; 32];
        let mut ae = a.subscribe();
        let mut be = b.subscribe();
        let mut ce = c.subscribe();
        // An explicit A-B-C roster. Discovery cannot add A-C permissions.
        b.join(topic, vec![a.address().unwrap(), c.address().unwrap()])
            .await
            .unwrap();
        a.join(topic, vec![b.address().unwrap()]).await.unwrap();
        c.join(topic, vec![b.address().unwrap()]).await.unwrap();
        neighbor(&mut ae, b.address().unwrap().endpoint_id).await;
        neighbor(&mut ce, b.address().unwrap().endpoint_id).await;
        // Receiving B's Join makes A/C emit NeighborUp before their reply has
        // reached B. Require B's complete local view before this publication;
        // gossip intentionally does not replay old hints to new neighbors.
        let mut missing = std::collections::BTreeSet::from([
            a.address().unwrap().endpoint_id,
            c.address().unwrap().endpoint_id,
        ]);
        timeout(Duration::from_secs(15), async {
            while !missing.is_empty() {
                if let Event::NeighborUp { peer, .. } = be.recv().await.unwrap() {
                    missing.remove(&peer);
                }
            }
        })
        .await
        .unwrap();
        let notice = Notice {
            generation: 17,
            change: Change::Catalog,
        };
        a.notify(topic, notice).await.unwrap();
        timeout(Duration::from_secs(15), async {
            loop { if matches!(ce.recv().await.unwrap(), Event::Notice { notice: n, .. } if n == notice) { break; } }
        }).await.unwrap();
        c.leave(topic).await.unwrap();
        assert!(c.notify(topic, notice).await.is_err());
        a.shutdown().await;
        b.shutdown().await;
        c.shutdown().await;
    }

    #[tokio::test]
    async fn denied_scope_does_not_disconnect_a_different_approved_scope() {
        let a = GossipNode::start(
            &DeviceIdentity::generate().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let b = GossipNode::start(
            &DeviceIdentity::generate().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let mut ae = a.subscribe();
        let mut be = b.subscribe();
        let good = [21; 32];
        let bad = [22; 32];
        a.join(good, vec![b.address().unwrap()]).await.unwrap();
        b.join(good, vec![a.address().unwrap()]).await.unwrap();
        neighbor(&mut ae, b.address().unwrap().endpoint_id).await;
        neighbor(&mut be, a.address().unwrap().endpoint_id).await;
        a.join(bad, vec![b.address().unwrap()]).await.unwrap();
        timeout(Duration::from_secs(5), async {
            loop {
                match ae.recv().await.unwrap() {
                    Event::NeighborDown { topic, .. } if topic == good => {
                        panic!("one denied scope disconnected an unrelated approved scope")
                    }
                    Event::PeerStatus {
                        phase: Phase::Retrying,
                        ..
                    } => break,
                    _ => {}
                }
            }
            // The failure indication precedes the actor's disconnect input.
            // A local notify command is queued afterwards to cross that fence.
            a.notify(
                good,
                Notice {
                    generation: 99,
                    change: Change::Connections,
                },
            )
            .await
            .unwrap();
            while let Ok(event) = ae.try_recv() {
                assert!(
                    !matches!(event,Event::NeighborDown {topic,..} if topic==good),
                    "one denied scope disconnected an unrelated approved scope"
                );
            }
            loop {
                if matches!(
                    be.recv().await.unwrap(),
                    Event::Notice {
                        notice: Notice { generation: 99, .. },
                        ..
                    }
                ) {
                    break;
                }
            }
        })
        .await
        .unwrap();
        a.shutdown().await;
        b.shutdown().await;
    }

    #[tokio::test]
    async fn unknown_peer_cannot_join_a_known_topic() {
        let owner = GossipNode::start(
            &DeviceIdentity::generate().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
        )
        .await
        .unwrap();
        let intruder_identity = DeviceIdentity::generate().unwrap();
        let intruder =
            GossipNode::start(&intruder_identity, "127.0.0.1:0".parse().unwrap(), vec![])
                .await
                .unwrap();
        owner.join([9; 32], vec![]).await.unwrap();
        let mut events = owner.subscribe();
        intruder
            .join([9; 32], vec![owner.address().unwrap()])
            .await
            .unwrap();
        assert!(
            timeout(Duration::from_millis(300), events.recv())
                .await
                .is_err()
        );
        owner.shutdown().await;
        intruder.shutdown().await;
    }
}
