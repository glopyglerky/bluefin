//! Native adapter for reading one selected, independently imported track over
//! the standalone peer-media ALPN. No NAS identity, URL or media cache is used.

use super::{expected, load, recover, stamp, verify};
use crate::{err, mesh_connection, offline::Dir, text, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use bluefin_mesh_connect::native::peer_media::{PeerMediaHost, PeerMediaReader, Recipient, Share};
use serde_json::{json, Value};
use std::{
    io::{Error, ErrorKind},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

struct Hosted {
    root: PathBuf,
    item: String,
    host: PeerMediaHost,
}
static HOSTED: Mutex<Option<Hosted>> = Mutex::new(None);
static READING: Mutex<Option<(String, PeerMediaReader)>> = Mutex::new(None);

fn busy() -> String {
    err("Private peer media is unavailable.")
}

pub(super) fn revoke_removed(root: &Path, item: &str) -> Result<()> {
    let mut state = HOSTED.lock().map_err(|_| busy())?;
    if state
        .as_ref()
        .is_some_and(|s| s.root == root && s.item == item)
    {
        let runtime = mesh_connection::runtime()?;
        if let Some(session) = state.take() {
            runtime.block_on(session.host.revoke());
        }
    }
    Ok(())
}

fn start(v: &Value) -> Result<Value> {
    let identity = mesh_connection::identity(v)?;
    let recipient: Recipient =
        serde_json::from_value(v["recipient"].clone()).map_err(|_| busy())?;
    let seconds = v["durationSeconds"]
        .as_u64()
        .filter(|s| (1..=1800).contains(s))
        .ok_or_else(|| err("Select a sharing duration of up to 30 minutes."))?;
    let runtime = mesh_connection::runtime()?;
    let mut relays: Vec<&str> = Vec::new();
    let allowed = match v.get("relayAllowlist") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(values)) if values.len() <= 2 => values.as_slice(),
        _ => return Err(busy()),
    };
    for value in allowed {
        relays.push(value.as_str().ok_or_else(busy)?);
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

    let mut state = HOSTED.lock().map_err(|_| busy())?;
    if state.as_ref().is_some_and(|s| s.host.is_active()) {
        return Err(err("Stop the current track share first."));
    }
    if let Some(old) = state.take() {
        runtime.block_on(old.host.revoke());
    }
    let bind = ([0, 0, 0, 0], 0).into();
    let host = runtime
        .block_on(PeerMediaHost::start(
            &identity,
            bind,
            relays.into_iter().map(str::to_owned).collect(),
            recipient,
            resource,
            Duration::from_secs(seconds),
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
        ))
        .map_err(|_| busy())?;
    let response = json!({"share":host.share(),"item":track});
    *state = Some(Hosted {
        root: root.path().into(),
        item: track.id.clone(),
        host,
    });
    Ok(response)
}

pub(crate) fn call(v: &Value, operation: &str) -> Result<Value> {
    match operation {
        "peerMediaRecipient" => {
            let identity = mesh_connection::identity(v)?;
            let recipient = Recipient::from_device(&identity).map_err(|_| busy())?;
            serde_json::to_value(recipient).map_err(|_| busy())
        }
        "peerMediaShare" => start(v),
        "peerMediaRevoke" => {
            let grant =
                serde_json::from_value::<[u8; 32]>(v["grantId"].clone()).map_err(|_| busy())?;
            let runtime = mesh_connection::runtime()?;
            let mut state = HOSTED.lock().map_err(|_| busy())?;
            if state.as_ref().is_some_and(|s| s.host.matches_grant(&grant)) {
                if let Some(session) = state.take() {
                    runtime.block_on(session.host.revoke());
                }
            }
            Ok(json!({}))
        }
        "peerMediaOpen" => {
            let identity = mesh_connection::identity(v)?;
            let policy = mesh_connection::policy(v)?;
            let share: Share = serde_json::from_value(v["share"].clone()).map_err(|_| busy())?;
            let runtime = mesh_connection::runtime()?;
            let mut cursor = READING.lock().map_err(|_| busy())?;
            if cursor.is_some() {
                return Err(err("Close the current track before opening another."));
            }
            let mut handle = [0; 32];
            getrandom::fill(&mut handle).map_err(|_| busy())?;
            let handle = STANDARD.encode(handle);
            let reader = runtime
                .block_on(PeerMediaReader::connect(&identity, policy, &share))
                .map_err(|_| busy())?;
            *cursor = Some((handle.clone(), reader));
            Ok(json!({"handle":handle}))
        }
        "peerMediaRead" => {
            let offset = v["offset"].as_u64().ok_or_else(busy)?;
            let count = v["count"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(busy)?;
            let handle = text(v, "handle")?;
            let runtime = mesh_connection::runtime()?;
            let mut cursor = READING.lock().map_err(|_| busy())?;
            let (_, reader) = cursor
                .as_mut()
                .filter(|(id, _)| id == handle)
                .ok_or_else(busy)?;
            let result = runtime.block_on(reader.read(offset, count));
            match result {
                Ok(bytes) => Ok(json!({"bytes": STANDARD.encode(bytes)})),
                Err(_) => {
                    if let Some((_, reader)) = cursor.take() {
                        runtime.block_on(reader.close());
                    }
                    Err(busy())
                }
            }
        }
        "peerMediaClose" => {
            let handle = text(v, "handle")?;
            let runtime = mesh_connection::runtime()?;
            let mut cursor = READING.lock().map_err(|_| busy())?;
            if cursor.as_ref().is_some_and(|(id, _)| id == handle) {
                if let Some((_, reader)) = cursor.take() {
                    runtime.block_on(reader.close());
                }
            }
            Ok(json!({}))
        }
        _ => Err(busy()),
    }
}
