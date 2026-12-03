//! A single socket and relay registration for each live installation identity.
//!
//! Protocol handlers receive independent leases. Closing a lease retires its
//! listener and channels without closing another protocol or client. The router
//! completes only outer QUIC; application handlers still require inner PQ mTLS.

use super::{Endpoint, RelayPolicy, quic_transport};
use crate::{Error, Result};
use iroh::endpoint::Connection;
#[cfg(target_arch = "wasm32")]
use n0_future::{
    task::{AbortHandle, JoinSet, spawn},
    time::timeout,
};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
    net::SocketAddr,
    sync::{Arc, Mutex, Weak},
    task::Poll,
};
use tokio::sync::{Mutex as AsyncMutex, mpsc};
#[cfg(not(target_arch = "wasm32"))]
use tokio::{
    runtime::{Handle, Id},
    task::{AbortHandle, JoinSet, spawn},
    time::timeout,
};
#[cfg(target_arch = "wasm32")]
type Id = ();

fn runtime_id() -> Id {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Handle::current().id()
    }
}

const MAX_INSTALLATIONS: usize = 128;
const MAX_SERVICES: usize = 64;
const MAX_LEASES: usize = 1024;
const MAX_OUTER_HANDSHAKES: usize = 128;
const MAX_PENDING_PER_SERVICE: usize = 32;
const MAX_CHANNELS_PER_LEASE: usize = 256;

type Registry = HashMap<[u8; 32], Weak<Installation>>;
#[cfg(not(target_arch = "wasm32"))]
fn registry() -> Arc<AsyncMutex<Registry>> {
    static INSTALLATIONS: OnceLock<Arc<AsyncMutex<Registry>>> = OnceLock::new();
    INSTALLATIONS
        .get_or_init(|| Arc::new(AsyncMutex::new(HashMap::new())))
        .clone()
}
#[cfg(target_arch = "wasm32")]
fn registry() -> Arc<AsyncMutex<Registry>> {
    thread_local! {
        static INSTALLATIONS: Arc<AsyncMutex<Registry>> = Arc::new(AsyncMutex::new(HashMap::new()));
    }
    INSTALLATIONS.with(Arc::clone)
}

struct State {
    leases: usize,
    closing: bool,
    services: BTreeMap<String, Weak<Lease>>,
}

pub(super) struct Installation {
    endpoint: Endpoint,
    policy: RelayPolicy,
    relay_only: bool,
    runtime: Id,
    state: Mutex<State>,
    router: Mutex<Option<AbortHandle>>,
}

pub(super) struct Lease {
    installation: Arc<Installation>,
    service: Option<String>,
    state: Mutex<LeaseState>,
    incoming: AsyncMutex<mpsc::Receiver<Connection>>,
}

struct LeaseState {
    closed: bool,
    sender: Option<mpsc::Sender<Connection>>,
    channels: HashMap<usize, Connection>,
}

/// Keeps retirement ownership attached to a channel, including while inner
/// TLS is in progress. A dropped/cancelled handshake cannot leak its transport.
pub(super) struct ChannelOwner {
    lease: Arc<Lease>,
    connection: Connection,
}

impl Drop for ChannelOwner {
    fn drop(&mut self) {
        if let Ok(mut state) = self.lease.state.lock() {
            state.channels.remove(&self.connection.stable_id());
        }
        self.connection.close(0u32.into(), b"channel owner retired");
    }
}

impl Lease {
    pub(super) fn endpoint(&self) -> Endpoint {
        self.installation.endpoint.clone()
    }

    pub(super) fn is_closed(&self) -> bool {
        self.installation.endpoint.is_closed()
            || self.state.lock().map_or(true, |state| state.closed)
    }

    pub(super) fn track(self: &Arc<Self>, connection: &Connection) -> Result<ChannelOwner> {
        let mut state = self.state.lock().map_err(|_| Error::Closed)?;
        state
            .channels
            .retain(|_, channel| channel.close_reason().is_none());
        if state.closed || state.channels.len() >= MAX_CHANNELS_PER_LEASE {
            connection.close(1u32.into(), b"channel admission refused");
            return Err(if state.closed {
                Error::Closed
            } else {
                Error::TooLarge
            });
        }
        state
            .channels
            .insert(connection.stable_id(), connection.clone());
        Ok(ChannelOwner {
            lease: self.clone(),
            connection: connection.clone(),
        })
    }

    pub(super) async fn incoming(self: &Arc<Self>) -> Result<(Connection, ChannelOwner)> {
        if self.is_closed() || self.service.is_none() {
            return Err(Error::Closed);
        }
        let connection = self
            .incoming
            .lock()
            .await
            .recv()
            .await
            .ok_or(Error::Closed)?;
        let owner = self.track(&connection)?;
        Ok((connection, owner))
    }

    pub(super) async fn close(&self) {
        let last = self.retire();
        // Drop queued outer handshakes too. Retiring the sender wakes a pending
        // incoming() call before we take this lock.
        let mut pending = self.incoming.lock().await;
        while let Ok(connection) = pending.try_recv() {
            connection.close(0u32.into(), b"service retired");
        }
        drop(pending);
        if last {
            self.installation.endpoint.close().await;
        }
    }

    fn retire(&self) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if state.closed {
            return false;
        }
        state.closed = true;
        state.sender.take();
        for (_, connection) in state.channels.drain() {
            connection.close(0u32.into(), b"lease retired");
        }
        drop(state);
        let Ok(mut state) = self.installation.state.lock() else {
            return false;
        };
        if let Some(service) = &self.service {
            state.services.remove(service);
            self.installation.endpoint.set_alpns(
                state
                    .services
                    .keys()
                    .map(|service| service.as_bytes().to_vec())
                    .collect(),
            );
        }
        state.leases = state.leases.saturating_sub(1);
        if state.leases == 0 {
            state.closing = true;
            true
        } else {
            false
        }
    }

    fn deliver(&self, connection: Connection) {
        let Ok(state) = self.state.lock() else {
            connection.close(1u32.into(), b"service unavailable");
            return;
        };
        if !state.closed {
            if let Some(sender) = &state.sender {
                match sender.try_send(connection) {
                    Ok(()) => return,
                    Err(error) => {
                        error.into_inner().close(1u32.into(), b"service queue full");
                        return;
                    }
                }
            }
        }
        connection.close(0u32.into(), b"service retired");
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.retire() {
            #[cfg(not(target_arch = "wasm32"))]
            if let Ok(runtime) = Handle::try_current() {
                let endpoint = self.installation.endpoint.clone();
                runtime.spawn(async move {
                    endpoint.close().await;
                });
            }
            #[cfg(target_arch = "wasm32")]
            {
                let endpoint = self.installation.endpoint.clone();
                spawn(async move {
                    endpoint.close().await;
                });
            }
        }
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        if let Ok(router) = self.router.get_mut() {
            if let Some(router) = router.take() {
                router.abort();
            }
        }
    }
}

/// The first owner selects actual transport policy and binding. A later client
/// may restrict admitted relay hints, but cannot widen transport policy. Service
/// owners require identical relay policy and a compatible listening address.
pub(super) async fn acquire(
    routing_key: iroh::SecretKey,
    policy: &RelayPolicy,
    bind: Option<SocketAddr>,
    relay_only: bool,
    service: Option<&str>,
) -> Result<Arc<Lease>> {
    let key = *routing_key.public().as_bytes();
    let registry = registry();
    let mut registry = registry.lock().await;
    registry.retain(|_, installation| installation.strong_count() != 0);
    let existing = registry.get(&key).and_then(Weak::upgrade);
    let installation = if let Some(existing) = existing.filter(|i| !i.endpoint.is_closed()) {
        let state = existing.state.lock().map_err(|_| Error::Closed)?;
        if state.closing {
            return Err(Error::Closed);
        }
        drop(state);
        if existing.runtime != runtime_id()
            || existing.relay_only != relay_only
            || (service.is_some() && existing.policy != *policy)
            || !policy.allowed.is_subset(&existing.policy.allowed)
            || bind.is_some_and(|requested| !compatible_bind(&existing.endpoint, requested))
        {
            return Err(Error::TransportConflict);
        }
        existing
    } else {
        if registry.len() >= MAX_INSTALLATIONS && !registry.contains_key(&key) {
            return Err(Error::TooLarge);
        }
        let builder = Endpoint::builder(iroh::endpoint::presets::Minimal)
            .clear_address_lookup()
            .clear_relay_transports()
            .secret_key(routing_key)
            .relay_mode(policy.mode()?)
            .transport_config(quic_transport());
        #[cfg(not(target_arch = "wasm32"))]
        let mut builder = builder.portmapper_config(iroh::endpoint::PortmapperConfig::Disabled);
        #[cfg(not(target_arch = "wasm32"))]
        if relay_only {
            builder = builder.clear_ip_transports();
        } else if let Some(bind) = bind {
            builder = builder
                .clear_ip_transports()
                .bind_addr(bind)
                .map_err(|_| Error::InvalidFields)?;
        }
        #[cfg(target_arch = "wasm32")]
        if bind.is_some() || !relay_only {
            return Err(Error::TransportConflict);
        }
        let endpoint = builder.bind().await.map_err(|_| Error::Network)?;
        let installation = Arc::new(Installation {
            endpoint: endpoint.clone(),
            policy: policy.clone(),
            relay_only,
            runtime: runtime_id(),
            state: Mutex::new(State {
                leases: 0,
                closing: false,
                services: BTreeMap::new(),
            }),
            router: Mutex::new(None),
        });
        let task = spawn(route(endpoint, Arc::downgrade(&installation)));
        *installation.router.lock().map_err(|_| Error::Closed)? = Some(task.abort_handle());
        registry.insert(key, Arc::downgrade(&installation));
        installation
    };
    let mut state = installation.state.lock().map_err(|_| Error::Closed)?;
    if state.closing {
        return Err(Error::Closed);
    }
    if state.leases >= MAX_LEASES || service.is_some() && state.services.len() >= MAX_SERVICES {
        return Err(Error::TooLarge);
    }
    if let Some(service) = service {
        if state
            .services
            .get(service)
            .and_then(Weak::upgrade)
            .is_some()
        {
            return Err(Error::ServiceInUse);
        }
    }
    let (sender, incoming) = mpsc::channel(MAX_PENDING_PER_SERVICE);
    let lease = Arc::new(Lease {
        installation: installation.clone(),
        service: service.map(str::to_owned),
        state: Mutex::new(LeaseState {
            closed: false,
            sender: service.map(|_| sender),
            channels: HashMap::new(),
        }),
        incoming: AsyncMutex::new(incoming),
    });
    state.leases += 1;
    if let Some(service) = service {
        state
            .services
            .insert(service.to_owned(), Arc::downgrade(&lease));
        installation.endpoint.set_alpns(
            state
                .services
                .keys()
                .map(|service| service.as_bytes().to_vec())
                .collect(),
        );
    }
    drop(state);
    Ok(lease)
}

pub(super) fn compatible_bind(endpoint: &Endpoint, requested: SocketAddr) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        endpoint.bound_sockets().iter().any(|bound| {
            (requested.port() == 0 || requested.port() == bound.port())
                && requested.ip() == bound.ip()
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (endpoint, requested);
        false
    }
}

async fn route(endpoint: Endpoint, installation: Weak<Installation>) {
    let mut handshakes = JoinSet::new();
    enum Event {
        Incoming(Option<iroh::endpoint::Incoming>),
        Completed,
    }
    loop {
        let incoming = endpoint.accept();
        let mut incoming = std::pin::pin!(incoming);
        let event = std::future::poll_fn(|cx| {
            if !handshakes.is_empty() {
                let completed = handshakes.join_next();
                let mut completed = std::pin::pin!(completed);
                if completed.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Event::Completed);
                }
            }
            incoming.as_mut().poll(cx).map(Event::Incoming)
        })
        .await;
        match event {
            Event::Completed => (),
            Event::Incoming(None) => break,
            Event::Incoming(Some(incoming)) => {
                if handshakes.len() >= MAX_OUTER_HANDSHAKES {
                    incoming.refuse();
                    continue;
                }
                let installation = installation.clone();
                handshakes.spawn(async move {
                    let Ok(Ok(connection)) = timeout(super::HANDSHAKE_TIMEOUT, incoming).await
                    else {
                        return;
                    };
                    let lease = installation.upgrade().and_then(|installation| {
                        let state = installation.state.lock().ok()?;
                        if state.closing {
                            return None;
                        }
                        let service = std::str::from_utf8(connection.alpn()).ok()?;
                        state.services.get(service).and_then(Weak::upgrade)
                    });
                    match lease {
                        Some(lease) => lease.deliver(connection),
                        None => connection.close(0u32.into(), b"service unavailable"),
                    }
                });
            }
        }
    }
    handshakes.shutdown().await;
}
