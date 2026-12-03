//! One authenticated media listener dispatches exact grants to their owners.
//! The global registry contains only weak references. Each share retains its
//! own expiry, recipient, resource and revocation fence.

use super::super::{PendingConnection, RelayPolicy, installation};
use super::{
    Authority, DeviceIdentity, Error, PqcEndpoint, Read, Result, SEND_TIMEOUT, SERVICE, serve_reads,
};
#[cfg(target_arch = "wasm32")]
use n0_future::{
    task::{AbortHandle, JoinSet, spawn},
    time::{sleep_until, timeout},
};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
use std::{
    collections::BTreeMap,
    future::Future,
    net::SocketAddr,
    sync::{Arc, Mutex, Weak},
    task::Poll,
};
use tokio::sync::Mutex as AsyncMutex;
#[cfg(not(target_arch = "wasm32"))]
use tokio::{
    runtime::{Handle, Id},
    task::{AbortHandle, JoinSet, spawn},
    time::{sleep_until, timeout},
};
#[cfg(target_arch = "wasm32")]
type Id = ();
fn runtime_id() -> Id {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Handle::current().id()
    }
}

const MAX_GRANTS: usize = 1024;
const MAX_CONNECTIONS: usize = 128;
type Registry = BTreeMap<[u8; 32], Weak<Group>>;
#[cfg(not(target_arch = "wasm32"))]
fn registry() -> Arc<AsyncMutex<Registry>> {
    static GROUPS: OnceLock<Arc<AsyncMutex<Registry>>> = OnceLock::new();
    GROUPS
        .get_or_init(|| Arc::new(AsyncMutex::new(BTreeMap::new())))
        .clone()
}
#[cfg(target_arch = "wasm32")]
fn registry() -> Arc<AsyncMutex<Registry>> {
    thread_local! { static GROUPS: Arc<AsyncMutex<Registry>> = Arc::new(AsyncMutex::new(BTreeMap::new())); }
    GROUPS.with(Arc::clone)
}

pub(super) struct Group {
    pub(super) endpoint: PqcEndpoint,
    grants: Mutex<BTreeMap<[u8; 32], Weak<Authority>>>,
    runtime: Id,
    worker: Mutex<Option<AbortHandle>>,
}

impl Group {
    pub(super) fn remove(&self, id: &[u8; 32]) {
        if let Ok(mut grants) = self.grants.lock() {
            grants.remove(id);
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if let Ok(worker) = self.worker.get_mut() {
            if let Some(worker) = worker.take() {
                worker.abort();
            }
        }
    }
}

pub(super) async fn register(
    identity: &DeviceIdentity,
    bind: Option<SocketAddr>,
    relays: Vec<String>,
    authority: &Arc<Authority>,
) -> Result<Arc<Group>> {
    let key = identity.listener_endpoint_id()?;
    if relays.len() > 2 {
        return Err(Error::InvalidFields);
    }
    let policy = RelayPolicy::allowlist(relays.clone())?;
    let registry = registry();
    let mut registry = registry.lock().await;
    registry.retain(|_, group| group.strong_count() > 0);
    let group = registry
        .get(&key)
        .and_then(Weak::upgrade)
        .filter(|group| !group.endpoint.is_closed());
    let group = if let Some(group) = group {
        if group.runtime != runtime_id()
            || group.endpoint.relay_policy != policy
            || bind
                .is_some_and(|bind| !installation::compatible_bind(&group.endpoint.endpoint, bind))
        {
            return Err(Error::TransportConflict);
        }
        group
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        let endpoint =
            PqcEndpoint::bind_server(identity, bind.ok_or(Error::InvalidFields)?, relays, SERVICE)
                .await?;
        #[cfg(target_arch = "wasm32")]
        let endpoint = PqcEndpoint::device_server(identity, relays, SERVICE).await?;
        // An unreachable relay must not prevent an available direct route.
        // Preparing this address can wait briefly, once for the shared service.
        if let Err(error) = endpoint.ready_peer_address().await {
            endpoint.close().await;
            return Err(error);
        }
        let group = Arc::new(Group {
            endpoint: endpoint.clone(),
            grants: Mutex::new(BTreeMap::new()),
            runtime: runtime_id(),
            worker: Mutex::new(None),
        });
        let worker = spawn(serve(endpoint, Arc::downgrade(&group)));
        *group.worker.lock().map_err(|_| Error::Closed)? = Some(worker.abort_handle());
        registry.insert(key, Arc::downgrade(&group));
        group
    };
    let mut grants = group.grants.lock().map_err(|_| Error::Closed)?;
    grants.retain(|_, authority| authority.upgrade().is_some_and(|a| !a.retired()));
    if grants.len() >= MAX_GRANTS {
        return Err(Error::TooLarge);
    }
    grants.insert(authority.grant.id, Arc::downgrade(authority));
    drop(grants);
    Ok(group)
}

pub(super) async fn retire(group: &Arc<Group>, id: &[u8; 32]) {
    let registry = registry();
    let mut registry = registry.lock().await;
    let empty = if let Ok(mut grants) = group.grants.lock() {
        grants.remove(id);
        grants.retain(|_, authority| authority.upgrade().is_some_and(|a| !a.retired()));
        grants.is_empty()
    } else {
        true
    };
    if empty {
        let key = group.endpoint.endpoint_id();
        if registry
            .get(&key)
            .and_then(Weak::upgrade)
            .is_some_and(|current| Arc::ptr_eq(&current, group))
        {
            registry.remove(&key);
        }
        group.endpoint.close().await;
    }
}

async fn serve(endpoint: PqcEndpoint, group: Weak<Group>) {
    let mut tasks = JoinSet::new();
    enum Event {
        Incoming(Result<PendingConnection>),
        Completed,
    }
    loop {
        let incoming = endpoint.incoming();
        let mut incoming = std::pin::pin!(incoming);
        let event = std::future::poll_fn(|cx| {
            if !tasks.is_empty() {
                let complete = tasks.join_next();
                let mut complete = std::pin::pin!(complete);
                if complete.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Event::Completed);
                }
            }
            incoming.as_mut().poll(cx).map(Event::Incoming)
        })
        .await;
        match event {
            Event::Completed => (),
            Event::Incoming(Err(_)) => break,
            Event::Incoming(Ok(incoming)) => {
                if tasks.len() >= MAX_CONNECTIONS {
                    incoming.refuse();
                    continue;
                }
                let group = group.clone();
                tasks.spawn(async move {
                    let Ok(mut channel) = incoming.authenticate().await else {
                        return;
                    };
                    let result = async {
                        let request: Read = channel.receive().await?;
                        let authority = group.upgrade().and_then(|group| {
                            group.grants.lock().ok()?.get(&request.grant_id)?.upgrade()
                        });
                        let Some(authority) = authority else {
                            channel.send_frame(&[0]).await?;
                            let _ = timeout(SEND_TIMEOUT, channel.receive::<Read>()).await;
                            return Err(Error::Authentication);
                        };
                        let _permit = authority
                            .channels
                            .clone()
                            .try_acquire_owned()
                            .map_err(|_| Error::TooLarge)?;
                        let mut retired = authority.retirement.subscribe();
                        if *retired.borrow() {
                            return Err(Error::Closed);
                        }
                        let retirement = retired.changed();
                        let mut retirement = std::pin::pin!(retirement);
                        let deadline = sleep_until(authority.deadline);
                        let mut deadline = std::pin::pin!(deadline);
                        let reads = serve_reads(&mut channel, &authority, Some(request));
                        let mut reads = std::pin::pin!(reads);
                        std::future::poll_fn(|cx| {
                            if retirement.as_mut().poll(cx).is_ready() {
                                return Poll::Ready(Err(Error::Closed));
                            }
                            if deadline.as_mut().poll(cx).is_ready() {
                                return Poll::Ready(Err(Error::Expired));
                            }
                            reads.as_mut().poll(cx)
                        })
                        .await
                    }
                    .await;
                    if result.is_err() {
                        channel.abort();
                    } else {
                        channel.close().await;
                    }
                });
            }
        }
    }
    tasks.shutdown().await;
}
