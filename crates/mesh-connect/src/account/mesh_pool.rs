//! Process-owned endpoints and bounded, exclusively leased PQ application channels.
//! A request returns a channel only after consuming the complete framed response.
use super::{err, runtime};
use crate::{
    Error, ServerAddress,
    native::{DeviceIdentity, PqcConnection, PqcEndpoint, RelayPolicy},
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Mutex as AsyncMutex, Notify, OwnedSemaphorePermit, Semaphore};

const MAX_DEVICES: usize = 4;
const MAX_ACCOUNT_OWNERS: usize = 1024;
const MAX_CHANNELS: usize = 12;
const MAX_IDLE: usize = 4;
// The server bounds a pending frame at 30 seconds. Never reuse a channel whose
// last complete response is already close to that deadline.
const IDLE_REUSE: Duration = Duration::from_secs(20);
const SLOT_WAIT: Duration = Duration::from_secs(8);

#[derive(Debug)]
pub(crate) enum Failure {
    Transport(Error),
    Retired,
    Busy,
    Local(String),
}
impl Failure {
    pub(crate) fn retryable(&self) -> bool {
        matches!(
            self,
            Self::Transport(Error::Network | Error::Timeout | Error::Closed) | Self::Busy
        )
    }
    pub(crate) fn transport_retry(&self) -> bool {
        matches!(
            self,
            Self::Transport(Error::Network | Error::Timeout | Error::Closed)
        )
    }
    pub(crate) fn reason(&self) -> &'static str {
        match self {
            Self::Transport(
                Error::Authentication
                | Error::InvalidIdentity
                | Error::ServiceMismatch
                | Error::Crypto,
            ) => "authentication",
            Self::Transport(Error::RelayNotAllowed) => "relay_policy",
            Self::Transport(Error::Closed) | Self::Retired => "closed",
            Self::Transport(Error::Network | Error::Timeout) => "network",
            Self::Busy => "busy",
            _ => "invalid",
        }
    }
    pub(crate) fn message(self) -> String {
        match self {
            Self::Transport(
                Error::Authentication
                | Error::InvalidIdentity
                | Error::ServiceMismatch
                | Error::Crypto,
            ) => err("The server did not prove the saved Bluefin identity."),
            Self::Transport(Error::RelayNotAllowed) => {
                err("The saved server has no route permitted by this app.")
            }
            Self::Retired => err("This connection attempt belongs to a closed app session."),
            Self::Busy => err("The secure connection is busy. Try again in a moment."),
            Self::Local(message) => message,
            _ => {
                err("The secure Bluefin connection ended before the server confirmed the request.")
            }
        }
    }
}
impl From<Error> for Failure {
    fn from(value: Error) -> Self {
        Self::Transport(value)
    }
}

struct AccountOwner {
    binding: [u8; 32],
    stamp: [u8; 32],
    generation: u64,
}
struct Registry {
    generation: u64,
    closing: bool,
    // Keep retired grants until process exit. Evicting a tombstone would let a
    // queued copy of its protected credential admit itself as a new account.
    accounts: HashMap<[u8; 32], AccountOwner>,
    devices: HashMap<[u8; 32], Arc<Device>>,
    retiring: HashMap<[u8; 32], Arc<Device>>,
}
static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
static CLEANUP: OnceLock<AsyncMutex<()>> = OnceLock::new();
fn registry() -> &'static Mutex<Registry> {
    REGISTRY.get_or_init(|| {
        Mutex::new(Registry {
            generation: 1,
            closing: false,
            accounts: HashMap::new(),
            devices: HashMap::new(),
            retiring: HashMap::new(),
        })
    })
}
pub(crate) fn generation() -> u64 {
    registry().lock().map(|state| state.generation).unwrap_or(0)
}

impl Registry {
    fn admit_account(&mut self, grant: [u8; 32], binding: [u8; 32]) -> Result<[u8; 32], Failure> {
        if self.closing || self.generation == 0 {
            return Err(Failure::Retired);
        }
        if let Some(owner) = self.accounts.get(&grant) {
            return if owner.binding == binding && owner.generation == self.generation {
                Ok(owner.stamp)
            } else {
                Err(Failure::Retired)
            };
        }
        if self.accounts.len() >= MAX_ACCOUNT_OWNERS {
            return Err(Failure::Local(err(
                "This app has retired too many account connections. Restart Bluefin before connecting again.",
            )));
        }
        let mut stamp = [0; 32];
        getrandom::fill(&mut stamp)
            .map_err(|_| Failure::Local(err("The account owner could not be created.")))?;
        if stamp == [0; 32] {
            return Err(Failure::Local(err(
                "The account owner could not be created.",
            )));
        }
        self.accounts.insert(
            grant,
            AccountOwner {
                binding,
                stamp,
                generation: self.generation,
            },
        );
        Ok(stamp)
    }
    fn account(&self, grant: &[u8; 32], binding: &[u8; 32]) -> Result<&AccountOwner, Failure> {
        self.accounts
            .get(grant)
            .filter(|owner| {
                !self.closing && owner.binding == *binding && owner.generation == self.generation
            })
            .ok_or(Failure::Retired)
    }
}

// These operations do no network or endpoint work. The app calls admit only
// while restoring/adopting a checked active credential, and captures its stamp
// before any capacity wait or deferred dispatch. Caller-chosen generations and
// stamps from another process never establish ownership.
pub(crate) fn admit_account(grant: [u8; 32], binding: [u8; 32]) -> Result<[u8; 32], Failure> {
    registry()
        .lock()
        .map_err(|_| Failure::Retired)?
        .admit_account(grant, binding)
}
pub(crate) fn account_stamp(grant: &[u8; 32], binding: &[u8; 32]) -> Result<[u8; 32], Failure> {
    Ok(registry()
        .lock()
        .map_err(|_| Failure::Retired)?
        .account(grant, binding)?
        .stamp)
}
pub(crate) fn account_generation(
    grant: &[u8; 32],
    binding: &[u8; 32],
    stamp: &[u8; 32],
) -> Result<u64, Failure> {
    let state = registry().lock().map_err(|_| Failure::Retired)?;
    let owner = state.account(grant, binding)?;
    if owner.stamp != *stamp {
        return Err(Failure::Retired);
    }
    Ok(owner.generation)
}

struct Device {
    generation: u64,
    policy: RelayPolicy,
    retired: AtomicBool,
    closure_complete: AtomicBool,
    closed: Notify,
    #[cfg(test)]
    close_pause: Mutex<Option<(Arc<Notify>, Arc<Notify>)>>,
    #[cfg(test)]
    retirement_wait: Mutex<Option<Arc<Notify>>>,
    endpoint: AsyncMutex<Option<PqcEndpoint>>,
    idle: Mutex<Vec<Idle>>,
    last_used: Mutex<Instant>,
    slots: Arc<Semaphore>,
}
impl Device {
    fn current(&self) -> bool {
        !self.retired.load(Ordering::Acquire) && self.generation == generation()
    }
    async fn endpoint(self: &Arc<Self>, identity: &DeviceIdentity) -> Result<PqcEndpoint, Failure> {
        // Spawn on the process runtime, including calls made by a media proxy's
        // shorter-lived runtime. Creation owns its lock even if a caller cancels,
        // so two endpoints with the same identity cannot register simultaneously.
        let owner = self.clone();
        let identity = identity.clone();
        runtime()
            .map_err(Failure::Local)?
            .spawn(async move {
                let mut stored = owner.endpoint.lock().await;
                if !owner.current() {
                    return Err(Failure::Retired);
                }
                if let Some(endpoint) = stored.as_ref().filter(|endpoint| !endpoint.is_closed()) {
                    return Ok(endpoint.clone());
                }
                if let Some(old) = stored.take() {
                    old.close().await;
                }
                // The caller's request budget bounds its wait, not the owned bind.
                // Keep custody through creation if that caller is cancelled.
                let endpoint =
                    PqcEndpoint::client_with_policy(&identity, owner.policy.clone()).await?;
                if !owner.current() {
                    endpoint.close().await;
                    return Err(Failure::Retired);
                }
                *stored = Some(endpoint.clone());
                Ok(endpoint)
            })
            .await
            .map_err(|_| Failure::Retired)?
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Peer {
    endpoint_id: [u8; 32],
    certificate: [u8; 32],
    service: String,
    scope: String,
}
impl Peer {
    fn new(address: &ServerAddress, scope: &str) -> Self {
        Self {
            endpoint_id: address.endpoint_id,
            certificate: address.server_certificate_sha256,
            service: address.service.clone(),
            scope: scope.to_owned(),
        }
    }
}
struct Idle {
    peer: Peer,
    completed: Instant,
    channel: Option<PqcConnection>,
}
impl Drop for Idle {
    fn drop(&mut self) {
        if let Some(channel) = &mut self.channel {
            channel.abort();
        }
    }
}

enum OwnerStep {
    Ready(Arc<Device>),
    Closing(Arc<Device>),
    Retire([u8; 32], Arc<Device>),
}

async fn owner(
    identity: &DeviceIdentity,
    policy: &RelayPolicy,
    expected: u64,
) -> Result<Arc<Device>, Failure> {
    let key = identity.listener_endpoint_id()?;
    loop {
        let next = {
            let mut state = registry().lock().map_err(|_| Failure::Retired)?;
            if expected == 0 || expected != state.generation {
                return Err(Failure::Retired);
            }
            if state.closing {
                return Err(Failure::Busy);
            }
            if let Some(retiring) = state.retiring.get(&key) {
                OwnerStep::Closing(retiring.clone())
            } else if let Some(owner) = state.devices.get(&key) {
                if owner.policy != *policy {
                    return Err(Failure::Transport(Error::RelayNotAllowed));
                }
                OwnerStep::Ready(owner.clone())
            } else if state.devices.len() + state.retiring.len() < MAX_DEVICES {
                let owner = Arc::new(Device {
                    generation: expected,
                    policy: policy.clone(),
                    retired: AtomicBool::new(false),
                    closure_complete: AtomicBool::new(false),
                    closed: Notify::new(),
                    #[cfg(test)]
                    close_pause: Mutex::new(None),
                    #[cfg(test)]
                    retirement_wait: Mutex::new(None),
                    endpoint: AsyncMutex::new(None),
                    idle: Mutex::new(Vec::new()),
                    last_used: Mutex::new(Instant::now()),
                    slots: Arc::new(Semaphore::new(MAX_CHANNELS)),
                });
                state.devices.insert(key, owner.clone());
                OwnerStep::Ready(owner)
            } else {
                // Only the registry may own an eviction candidate. A caller,
                // pending creation or live channel all retain another Arc.
                let oldest = state
                    .devices
                    .iter()
                    .filter(|(_, owner)| {
                        Arc::strong_count(owner) == 1
                            && owner.slots.available_permits() == MAX_CHANNELS
                    })
                    .min_by_key(|(_, owner)| owner.last_used.lock().ok().map(|time| *time))
                    .map(|(key, _)| *key)
                    .ok_or(Failure::Busy)?;
                let retiring = state.devices.remove(&oldest).ok_or(Failure::Retired)?;
                retiring.retired.store(true, Ordering::Release);
                retiring.slots.close();
                if let Ok(mut idle) = retiring.idle.lock() {
                    idle.clear();
                }
                state.retiring.insert(oldest, retiring.clone());
                OwnerStep::Retire(oldest, retiring)
            }
        };
        match next {
            OwnerStep::Ready(owner) => {
                if let Ok(mut used) = owner.last_used.lock() {
                    *used = Instant::now();
                }
                return Ok(owner);
            }
            OwnerStep::Closing(retiring) => {
                // No request has been sent. An idle suspension can finish while
                // this same-generation caller waits, then reopen the stable ID.
                let closed = retiring.closed.notified();
                tokio::pin!(closed);
                closed.as_mut().enable();
                #[cfg(test)]
                if let Some(waiting) = retiring.retirement_wait.lock().unwrap().as_ref() {
                    waiting.notify_one();
                }
                if !retiring.closure_complete.load(Ordering::Acquire) {
                    tokio::time::timeout(SLOT_WAIT, closed)
                        .await
                        .map_err(|_| Failure::Busy)?;
                }
            }
            OwnerStep::Retire(key, retiring) => close_owner(key, retiring).await?,
        }
    }
}

/// Retaining the endpoint in its owner until close completes keeps failed or
/// cancelled cleanup from permitting a second live registration of its identity.
async fn close_owner(key: [u8; 32], owner: Arc<Device>) -> Result<(), Failure> {
    let mut closer = runtime().map_err(Failure::Local)?.spawn(async move {
        #[cfg(test)]
        {
            let pause = owner.close_pause.lock().unwrap().take();
            if let Some((started, release)) = pause {
                started.notify_one();
                release.notified().await;
            }
        }
        let mut stored = owner.endpoint.lock().await;
        if let Some(endpoint) = stored.as_ref() {
            // Iroh close is not cancellation safe: a later close can return as
            // soon as the first started, before its actors actually stopped.
            // The owning task must finish this future even if its caller leaves.
            endpoint.close().await;
        }
        *stored = None;
        drop(stored);
        let mut state = registry().lock().map_err(|_| Failure::Retired)?;
        if state
            .retiring
            .get(&key)
            .is_some_and(|retiring| Arc::ptr_eq(retiring, &owner))
        {
            state.retiring.remove(&key);
        }
        if state.retiring.is_empty() {
            state.closing = false;
        }
        owner.closure_complete.store(true, Ordering::Release);
        owner.closed.notify_waiters();
        Ok(())
    });
    // Only the wait is bounded. Dropping a JoinHandle detaches the owner task;
    // it never cancels endpoint cleanup or discards custody of the stable key.
    tokio::time::timeout(Duration::from_secs(5), &mut closer)
        .await
        .map_err(|_| Failure::Transport(Error::Timeout))?
        .map_err(|_| Failure::Retired)?
}

/// An incomplete exchange is poisoned on cancellation, timeout, parse failure or
/// early return. Only release() after a full response can return it to the pool.
pub(crate) struct Lease {
    owner: Arc<Device>,
    peer: Peer,
    channel: Option<PqcConnection>,
    _permit: OwnedSemaphorePermit,
}
impl Lease {
    pub(crate) fn channel(&mut self) -> &mut PqcConnection {
        self.channel
            .as_mut()
            .expect("leased channel is present until release")
    }
    pub(crate) fn release(mut self) {
        let Some(channel) = self.channel.take() else {
            return;
        };
        let mut completed = Idle {
            peer: self.peer.clone(),
            completed: Instant::now(),
            channel: Some(channel),
        };
        if !self.owner.current()
            || completed
                .channel
                .as_ref()
                .is_none_or(PqcConnection::is_closed)
        {
            return;
        }
        if let Ok(mut idle) = self.owner.idle.lock() {
            idle.retain(|entry| {
                entry
                    .channel
                    .as_ref()
                    .is_some_and(|channel| !channel.is_closed())
                    && entry.completed.elapsed() < IDLE_REUSE
            });
            if !self.owner.retired.load(Ordering::Acquire) && idle.len() < MAX_IDLE {
                idle.push(completed);
                return;
            }
        }
        if let Some(channel) = &mut completed.channel {
            channel.abort();
        }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(channel) = &mut self.channel {
            channel.abort();
        }
    }
}

pub(crate) async fn acquire(
    identity: &DeviceIdentity,
    policy: &RelayPolicy,
    address: &ServerAddress,
    scope: &str,
    generation: u64,
    reuse: bool,
) -> Result<Lease, Failure> {
    policy.validate_server_address(address)?;
    let owner = owner(identity, policy, generation).await?;
    let permit = tokio::time::timeout(SLOT_WAIT, owner.slots.clone().acquire_owned())
        .await
        .map_err(|_| Failure::Busy)?
        .map_err(|_| Failure::Retired)?;
    if !owner.current() {
        return Err(Failure::Retired);
    }
    let peer = Peer::new(address, scope);
    if reuse {
        let mut idle = owner.idle.lock().map_err(|_| Failure::Retired)?;
        idle.retain(|entry| {
            entry
                .channel
                .as_ref()
                .is_some_and(|channel| !channel.is_closed())
                && entry.completed.elapsed() < IDLE_REUSE
        });
        if let Some(index) = idle.iter().rposition(|entry| entry.peer == peer) {
            // Idle has a Drop guard; move the channel using a temporary Option
            // wrapper rather than copying an authenticated stream.
            let entry = idle.swap_remove(index);
            drop(idle);
            return Ok(Lease {
                owner,
                peer,
                channel: Some(take_idle(entry)),
                _permit: permit,
            });
        }
    }
    let endpoint = owner.endpoint(identity).await?;
    if !owner.current() {
        return Err(Failure::Retired);
    }
    // Noq starts a per-connection driver on the runtime that polls connect.
    // Media adapters have a short-lived runtime, so owning only endpoint.bind
    // here is insufficient: a completed cached channel would lose its driver
    // when its download/loopback proxy exits.
    let address = address.clone();
    let mut establishing = tokio::task::JoinSet::new();
    establishing.spawn_on(
        async move {
            if !owner.current() {
                return Err(Failure::Retired);
            }
            let mut channel = endpoint.connect_server(&address).await?;
            if !owner.current() {
                channel.abort();
                return Err(Failure::Retired);
            }
            Ok(Lease {
                owner,
                peer,
                channel: Some(channel),
                _permit: permit,
            })
        },
        runtime().map_err(Failure::Local)?.handle(),
    );
    // JoinSet aborts unfinished establishment on caller cancellation. Its
    // completed output is a Lease, so an unclaimed channel is poisoned too;
    // neither the permit nor an authenticated stream can escape custody.
    establishing
        .join_next()
        .await
        .ok_or(Failure::Retired)?
        .map_err(|_| Failure::Retired)?
}

// Moving a field out of a Drop type requires an Option. Kept separate below so
// no unsafe move or aliased channel can enter the pool.
fn take_idle(mut entry: Idle) -> PqcConnection {
    entry
        .channel
        .take()
        .expect("idle channel is present until leased")
}

pub(crate) async fn network_changed() -> usize {
    let owners: Vec<_> = registry()
        .lock()
        .map(|state| state.devices.values().cloned().collect())
        .unwrap_or_default();
    let mut notified = 0;
    for owner in owners {
        if !owner.current() {
            continue;
        }
        // A bind/close in progress has no ready endpoint to notify. Never let
        // such work queue an OS path event behind a stalled request.
        let endpoint = owner
            .endpoint
            .try_lock()
            .ok()
            .and_then(|stored| stored.as_ref().cloned());
        if let Some(endpoint) = endpoint
            && owner.current()
        {
            endpoint.network_change().await;
            notified += 1;
        }
    }
    notified
}

pub(crate) async fn close_all() -> Result<(), Failure> {
    // The owning task survives cancellation of a UI cleanup call. Retiring
    // owners remain in the registry after a timeout and are retried by cleanup.
    runtime()
        .map_err(Failure::Local)?
        .spawn(async {
            let _cleanup = CLEANUP.get_or_init(|| AsyncMutex::new(())).lock().await;
            let owners: Vec<_> = {
                let mut state = registry().lock().map_err(|_| Failure::Retired)?;
                state.generation = state.generation.checked_add(1).ok_or(Failure::Retired)?;
                state.closing = true;
                let active: Vec<_> = state.devices.drain().collect();
                for (key, owner) in active {
                    owner.retired.store(true, Ordering::Release);
                    owner.slots.close();
                    if let Ok(mut idle) = owner.idle.lock() {
                        idle.clear();
                    }
                    state.retiring.insert(key, owner);
                }
                state
                    .retiring
                    .iter()
                    .map(|(key, owner)| (*key, owner.clone()))
                    .collect()
            };
            let mut closers = Vec::new();
            for (key, owner) in owners {
                closers.push(
                    runtime()
                        .map_err(Failure::Local)?
                        .spawn(close_owner(key, owner)),
                );
            }
            let mut result = Ok(());
            for closer in closers {
                match closer.await {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => result = Err(error),
                    Err(_) => result = Err(Failure::Retired),
                }
            }
            let mut state = registry().lock().map_err(|_| Failure::Retired)?;
            state.closing = !state.retiring.is_empty();
            result
        })
        .await
        .map_err(|_| Failure::Retired)?
}

/// Background suspension must preserve active downloads and their Configs.
/// Unlike sign-out this neither advances the generation nor retires a lease.
pub(crate) async fn suspend_idle() -> Result<usize, Failure> {
    runtime()
        .map_err(Failure::Local)?
        .spawn(async {
            let _cleanup = CLEANUP.get_or_init(|| AsyncMutex::new(())).lock().await;
            let owners: Vec<_> = {
                let mut state = registry().lock().map_err(|_| Failure::Retired)?;
                if state.closing {
                    return Err(Failure::Busy);
                }
                let keys: Vec<_> = state
                    .devices
                    .iter()
                    .filter(|(_, owner)| {
                        Arc::strong_count(owner) == 1
                            && owner.slots.available_permits() == MAX_CHANNELS
                    })
                    .map(|(key, _)| *key)
                    .collect();
                for key in keys {
                    let owner = state.devices.remove(&key).ok_or(Failure::Retired)?;
                    owner.retired.store(true, Ordering::Release);
                    owner.slots.close();
                    if let Ok(mut idle) = owner.idle.lock() {
                        idle.clear();
                    }
                    state.retiring.insert(key, owner);
                }
                state
                    .retiring
                    .iter()
                    .map(|(key, owner)| (*key, owner.clone()))
                    .collect()
            };
            let count = owners.len();
            let mut closers = Vec::new();
            for (key, owner) in owners {
                closers.push(
                    runtime()
                        .map_err(Failure::Local)?
                        .spawn(close_owner(key, owner)),
                );
            }
            for closer in closers {
                closer.await.map_err(|_| Failure::Retired)??;
            }
            Ok(count)
        })
        .await
        .map_err(|_| Failure::Retired)?
}

#[cfg(test)]
pub(crate) async fn hold_endpoint_for_test(
    identity: &DeviceIdentity,
    locked: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
) {
    let key = identity.listener_endpoint_id().unwrap();
    let owner = registry()
        .lock()
        .unwrap()
        .devices
        .get(&key)
        .unwrap()
        .clone();
    let _guard = owner.endpoint.lock().await;
    locked.notify_one();
    release.notified().await;
}

#[cfg(test)]
pub(crate) fn pause_retirement_for_test(
    identity: &DeviceIdentity,
    started: Arc<Notify>,
    release: Arc<Notify>,
    waiting: Arc<Notify>,
) {
    let key = identity.listener_endpoint_id().unwrap();
    let owner = registry()
        .lock()
        .unwrap()
        .devices
        .get(&key)
        .unwrap()
        .clone();
    *owner.close_pause.lock().unwrap() = Some((started, release));
    *owner.retirement_wait.lock().unwrap() = Some(waiting);
}

#[cfg(test)]
mod account_owner_tests {
    use super::*;

    #[test]
    fn bounded_owner_registry_never_evicts_retired_grants() {
        let mut state = Registry {
            generation: 1,
            closing: false,
            accounts: HashMap::new(),
            devices: HashMap::new(),
            retiring: HashMap::new(),
        };
        let grant = [255; 32];
        let binding = [254; 32];
        let stamp = state.admit_account(grant, binding).unwrap();
        assert_eq!(state.admit_account(grant, binding).unwrap(), stamp);
        assert!(state.admit_account(grant, [253; 32]).is_err());
        state.generation += 1;
        assert!(matches!(
            state.admit_account(grant, binding),
            Err(Failure::Retired)
        ));
        for index in 1..MAX_ACCOUNT_OWNERS {
            let mut key = [0; 32];
            key[..8].copy_from_slice(&(index as u64).to_be_bytes());
            state.admit_account(key, key).unwrap();
        }
        assert_eq!(state.accounts.len(), MAX_ACCOUNT_OWNERS);
        let failure = state.admit_account([42; 32], [43; 32]).unwrap_err();
        assert!(!failure.retryable());
        assert_eq!(state.accounts.len(), MAX_ACCOUNT_OWNERS);
        assert_eq!(state.accounts[&grant].stamp, stamp);
        assert_eq!(state.accounts[&grant].generation, 1);
        assert!(matches!(
            state.admit_account(grant, binding),
            Err(Failure::Retired)
        ));
    }

    #[test]
    fn closing_refuses_admission_without_inserting_an_owner() {
        let mut state = Registry {
            generation: 1,
            closing: true,
            accounts: HashMap::new(),
            devices: HashMap::new(),
            retiring: HashMap::new(),
        };
        assert!(matches!(
            state.admit_account([1; 32], [2; 32]),
            Err(Failure::Retired)
        ));
        assert!(state.accounts.is_empty());
        state.closing = false;
        let stamp = state.admit_account([1; 32], [2; 32]).unwrap();
        assert_ne!(stamp, [0; 32]);
        assert_eq!(state.account(&[1; 32], &[2; 32]).unwrap().stamp, stamp);
    }
}
