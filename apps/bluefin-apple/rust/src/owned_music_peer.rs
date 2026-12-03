//! Native adapters for independently authorized, locally imported peer media.
//! Each grant and reader has its own lifecycle. No NAS identity, URL or media
//! cache is used, and stopping one peer does not stop another peer's playback.

use super::{expected, load, recover, stamp, verify};
use crate::{err, mesh_connection, offline::Dir, text, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use bluefin_mesh_connect::{
    device_link::Peer,
    native::{
        peer_media::{PeerMediaHost, PeerMediaReader, Recipient, Share},
        DeviceIdentity,
    },
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{Error, ErrorKind},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::sync::watch;

// Match the existing linked-device limit while bounding pending setup too.
const MAX_SHARES: usize = 64;
const MAX_READERS: usize = 64;

struct RunningShare {
    host: PeerMediaHost,
    deadline: Instant,
}

struct Hosted {
    owner: Peer,
    recipient: Peer,
    root: PathBuf,
    item: String,
    cancelled: AtomicBool,
    running: Mutex<Option<RunningShare>>,
}

impl Hosted {
    fn finished(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
            || self.running.lock().map_or(true, |slot| {
                slot.as_ref().is_some_and(|s| !s.host.is_active())
            })
    }

    fn matches_grant(&self, grant: &[u8; 32]) -> bool {
        self.running
            .lock()
            .is_ok_and(|slot| slot.as_ref().is_some_and(|s| s.host.matches_grant(grant)))
    }

    fn retire(&self) -> Result<()> {
        self.cancelled.store(true, Ordering::Release);
        let running = self.running.lock().map_err(|_| busy())?.take();
        if let Some(running) = running {
            mesh_connection::runtime()?.block_on(running.host.revoke());
        }
        Ok(())
    }
}

struct Reading {
    owner: Peer,
    provider: Peer,
    reader: Mutex<Option<PeerMediaReader>>,
    cancelled: watch::Sender<bool>,
}

impl Reading {
    fn cancel(&self) {
        self.cancelled.send_replace(true);
    }

    fn close(&self) -> Result<()> {
        self.cancel();
        let reader = self.reader.lock().map_err(|_| busy())?.take();
        if let Some(reader) = reader {
            mesh_connection::runtime()?.block_on(reader.close());
        }
        Ok(())
    }

    fn read(&self, offset: u64, count: usize) -> Result<Value> {
        // Only this reader is serialized. Slow or interrupted peers never hold
        // the registry lock or another peer's read lock.
        let mut slot = self.reader.lock().map_err(|_| busy())?;
        let mut cancelled = self.cancelled.subscribe();
        if *cancelled.borrow() {
            return Err(busy());
        }
        let reader = slot.as_mut().ok_or_else(busy)?;
        let runtime = mesh_connection::runtime()?;
        let result = runtime.block_on(async {
            tokio::select! {
                biased;
                _ = cancelled.changed() => Err(bluefin_mesh_connect::Error::Closed),
                result = reader.read(offset, count) => result,
            }
        });
        match result {
            Ok(bytes) if !*cancelled.borrow() => Ok(json!({"bytes": STANDARD.encode(bytes)})),
            _ => {
                self.cancel();
                if let Some(reader) = slot.take() {
                    runtime.block_on(reader.close());
                }
                Err(busy())
            }
        }
    }
}

struct MediaState {
    hosted: Vec<Arc<Hosted>>,
    reading: BTreeMap<String, Arc<Reading>>,
}

static MEDIA: Mutex<MediaState> = Mutex::new(MediaState {
    hosted: Vec::new(),
    reading: BTreeMap::new(),
});

fn busy() -> String {
    err("Private peer media is unavailable.")
}

fn owner(identity: &DeviceIdentity) -> Result<Peer> {
    Ok(Peer {
        endpoint_id: identity.listener_endpoint_id().map_err(|_| busy())?,
        certificate_sha256: identity.certificate_sha256(),
    })
}

fn optional_owner(v: &Value) -> Result<Option<Peer>> {
    // Existing local cleanup calls use an unguessable exact grant/handle.
    // Profile-aware callers may also bind cleanup to their identity.
    v.get("deviceSeed")
        .map(|_| mesh_connection::identity(v).and_then(|identity| owner(&identity)))
        .transpose()
}

fn remove_hosts(matches: impl Fn(&Hosted) -> bool) -> Result<Vec<Arc<Hosted>>> {
    let mut state = MEDIA.lock().map_err(|_| busy())?;
    let mut removed = Vec::new();
    state.hosted.retain(|slot| {
        if matches(slot) {
            // Pending starts see this fence before publishing their host.
            slot.cancelled.store(true, Ordering::Release);
            removed.push(Arc::clone(slot));
            false
        } else {
            true
        }
    });
    Ok(removed)
}

fn retire_hosts(hosts: Vec<Arc<Hosted>>) -> Result<()> {
    let mut result = Ok(());
    for host in hosts {
        if let Err(error) = host.retire() {
            result = Err(error);
        }
    }
    result
}

pub(super) fn revoke_removed(root: &Path, item: &str) -> Result<()> {
    retire_hosts(remove_hosts(|s| s.root == root && s.item == item)?)
}

fn start(v: &Value) -> Result<Value> {
    let identity = mesh_connection::identity(v)?;
    let owner = owner(&identity)?;
    let peer: Peer = serde_json::from_value(v["recipient"].clone()).map_err(|_| busy())?;
    let recipient = Recipient::from_linked_peer(peer).map_err(|_| busy())?;
    let seconds = v["durationSeconds"]
        .as_u64()
        .filter(|s| (1..=1800).contains(s))
        .ok_or_else(|| err("Select a sharing duration of up to 30 minutes."))?;
    let runtime = mesh_connection::runtime()?;
    let mut relays: Vec<String> = Vec::new();
    let allowed = match v.get("relayAllowlist") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(values)) if values.len() <= 2 => values.as_slice(),
        _ => return Err(busy()),
    };
    for value in allowed {
        relays.push(value.as_str().ok_or_else(busy)?.to_owned());
    }
    let root = Dir::root(text(v, "libraryRoot")?)?;
    root.lock()?;
    let media = root.child("media", false)?;
    let mut disk = load(&root)?;
    recover(&root, &media, &mut disk)?;
    expected(v, &disk)?;
    let track = disk
        .catalog
        .track(text(v, "itemId")?)
        .ok_or_else(|| err("This local audio is unavailable."))?;
    let file = media.open(&track.file_name(), false)?;
    let fingerprint = stamp(&file)?;
    verify(&file, track)?;
    let resource = mesh_connection::bytes32(&track.id)?;

    retire_hosts(remove_hosts(Hosted::finished)?)?;
    let slot = Arc::new(Hosted {
        owner,
        recipient: peer,
        root: root.path().into(),
        item: track.id.clone(),
        cancelled: AtomicBool::new(false),
        running: Mutex::new(None),
    });
    {
        let mut state = MEDIA.lock().map_err(|_| busy())?;
        if state.hosted.len() >= MAX_SHARES {
            return Err(err(
                "Too many active shared songs. Stop a share and try again.",
            ));
        }
        state.hosted.push(Arc::clone(&slot));
    }
    let lifetime = Duration::from_secs(seconds);
    // Bridge conformance uses a real loopback listener. Some build sandboxes
    // deny interface enumeration, so they cannot advertise a wildcard route;
    // physical LAN/relay readiness is qualified separately on the native host.
    #[cfg(test)]
    let bind = ([127, 0, 0, 1], 0).into();
    #[cfg(not(test))]
    let bind = ([0, 0, 0, 0], 0).into();
    let result = runtime.block_on(PeerMediaHost::start(
        &identity,
        bind,
        relays,
        recipient,
        resource,
        lifetime,
        move |offset, buffer| {
            let current = || stamp(&file).ok() == Some(fingerprint);
            if !current() {
                return Err(Error::from(ErrorKind::PermissionDenied));
            }
            let count = file.read_at(buffer, offset)?;
            if !current() {
                return Err(Error::from(ErrorKind::PermissionDenied));
            }
            Ok(count)
        },
    ));
    let host = match result {
        Ok(host) => host,
        Err(_) => {
            retire_hosts(remove_hosts(|s| std::ptr::eq(s, slot.as_ref()))?)?;
            return Err(busy());
        }
    };
    let response = json!({"share":host.share(),"item":track});
    let mut running = slot.running.lock().map_err(|_| busy())?;
    if slot.cancelled.load(Ordering::Acquire) {
        drop(running);
        runtime.block_on(host.revoke());
        return Err(busy());
    }
    *running = Some(RunningShare {
        host,
        deadline: Instant::now() + lifetime,
    });
    Ok(response)
}

fn open(v: &Value) -> Result<Value> {
    let identity = mesh_connection::identity(v)?;
    let owner = owner(&identity)?;
    let policy = mesh_connection::policy(v)?;
    let share: Share = serde_json::from_value(v["share"].clone()).map_err(|_| busy())?;
    share.validate().map_err(|_| busy())?;
    let runtime = mesh_connection::runtime()?;
    let (cancelled, _) = watch::channel(false);
    let slot = Arc::new(Reading {
        owner,
        provider: Peer {
            endpoint_id: share.address.endpoint_id,
            certificate_sha256: share.address.server_certificate_sha256,
        },
        reader: Mutex::new(None),
        cancelled,
    });
    let mut handle = [0; 32];
    getrandom::fill(&mut handle).map_err(|_| busy())?;
    let handle = STANDARD.encode(handle);
    {
        let mut state = MEDIA.lock().map_err(|_| busy())?;
        if state.reading.len() >= MAX_READERS {
            return Err(err("Too many open shared songs. Close one and try again."));
        }
        if state.reading.contains_key(&handle) {
            return Err(busy());
        }
        state.reading.insert(handle.clone(), Arc::clone(&slot));
    }
    let reader = match runtime.block_on(PeerMediaReader::connect(&identity, policy, &share)) {
        Ok(reader) => reader,
        Err(_) => {
            remove_reader(&handle, &slot)?;
            return Err(busy());
        }
    };
    let mut state = slot.reader.lock().map_err(|_| busy())?;
    if *slot.cancelled.borrow() {
        drop(state);
        runtime.block_on(reader.close());
        return Err(busy());
    }
    *state = Some(reader);
    Ok(json!({"handle":handle}))
}

fn remove_reader(handle: &str, slot: &Arc<Reading>) -> Result<()> {
    let mut state = MEDIA.lock().map_err(|_| busy())?;
    if state
        .reading
        .get(handle)
        .is_some_and(|current| Arc::ptr_eq(current, slot))
    {
        state.reading.remove(handle);
    }
    Ok(())
}

fn revoke_peer(v: &Value) -> Result<Value> {
    let owner = owner(&mesh_connection::identity(v)?)?;
    let peer: Peer = serde_json::from_value(v["peer"].clone()).map_err(|_| busy())?;
    Recipient::from_linked_peer(peer).map_err(|_| busy())?;
    let (hosts, readers) = {
        let mut state = MEDIA.lock().map_err(|_| busy())?;
        let mut hosts = Vec::new();
        state.hosted.retain(|slot| {
            if slot.owner == owner && slot.recipient == peer {
                slot.cancelled.store(true, Ordering::Release);
                hosts.push(Arc::clone(slot));
                false
            } else {
                true
            }
        });
        let mut readers = Vec::new();
        state.reading.retain(|_, slot| {
            if slot.owner == owner && slot.provider == peer {
                slot.cancel();
                readers.push(Arc::clone(slot));
                false
            } else {
                true
            }
        });
        (hosts, readers)
    };
    // Fence every selected slot before waiting on any network cleanup.
    let mut result = retire_hosts(hosts);
    for reader in readers {
        if let Err(error) = reader.close() {
            result = Err(error);
        }
    }
    result?;
    Ok(json!({}))
}

pub(crate) fn call(v: &Value, operation: &str) -> Result<Value> {
    match operation {
        "peerMediaRecipient" => {
            let identity = mesh_connection::identity(v)?;
            let recipient = Recipient::from_device(&identity).map_err(|_| busy())?;
            serde_json::to_value(recipient).map_err(|_| busy())
        }
        "peerMediaShare" => start(v),
        "peerMediaShares" => {
            let owner = owner(&mesh_connection::identity(v)?)?;
            retire_hosts(remove_hosts(Hosted::finished)?)?;
            let state = MEDIA.lock().map_err(|_| busy())?;
            let mut shares = Vec::new();
            for slot in state.hosted.iter().filter(|s| s.owner == owner) {
                let running = slot.running.lock().map_err(|_| busy())?;
                if let Some(running) = running.as_ref().filter(|s| s.host.is_active()) {
                    shares.push(json!({
                        "share": running.host.share(),
                        "itemId": slot.item,
                        "recipient": slot.recipient,
                        "remainingMilliseconds": running.deadline.saturating_duration_since(Instant::now()).as_millis() as u64,
                    }));
                }
            }
            Ok(json!({"shares":shares,"maximumShares":MAX_SHARES}))
        }
        "peerMediaRevoke" => {
            let grant =
                serde_json::from_value::<[u8; 32]>(v["grantId"].clone()).map_err(|_| busy())?;
            let owner = optional_owner(v)?;
            retire_hosts(remove_hosts(|s| {
                owner.is_none_or(|owner| s.owner == owner) && s.matches_grant(&grant)
            })?)?;
            Ok(json!({}))
        }
        "peerMediaRevokePeer" => revoke_peer(v),
        "peerMediaOpen" => open(v),
        "peerMediaRead" => {
            let offset = v["offset"].as_u64().ok_or_else(busy)?;
            let count = v["count"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(busy)?;
            let handle = text(v, "handle")?;
            let owner = optional_owner(v)?;
            let slot = MEDIA
                .lock()
                .map_err(|_| busy())?
                .reading
                .get(handle)
                .filter(|s| owner.is_none_or(|owner| s.owner == owner))
                .cloned()
                .ok_or_else(busy)?;
            let result = slot.read(offset, count);
            if result.is_err() {
                remove_reader(handle, &slot)?;
            }
            result
        }
        "peerMediaClose" => {
            let handle = text(v, "handle")?;
            let owner = optional_owner(v)?;
            let slot = {
                let mut state = MEDIA.lock().map_err(|_| busy())?;
                if state
                    .reading
                    .get(handle)
                    .is_some_and(|s| owner.is_none_or(|owner| s.owner == owner))
                {
                    state.reading.remove(handle)
                } else {
                    None
                }
            };
            if let Some(slot) = slot {
                slot.close()?;
            }
            Ok(json!({}))
        }
        _ => Err(busy()),
    }
}
