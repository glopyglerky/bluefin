//! Application owner for consenting linked-device storage.

use crate::{err, mesh_connection, offline::Dir, peer_storage_custody::Custody, text, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use bluefin_mesh_connect::{
    account::storage_exchange,
    device_link::Peer,
    native::{
        peer_storage::{self, Host, Offer, Operation},
        DeviceIdentity,
    },
    resource_grant::Subject,
    storage_capacity::Quota,
};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Mutex};

struct Owner {
    subject: Subject,
    root: PathBuf,
    host: Host<Custody>,
}

static OWNER: Mutex<Option<Owner>> = Mutex::new(None);
const MAX_QUOTA: u64 = 8 * 1024 * 1024;

pub(crate) fn call(v: &Value, operation: &str) -> Result<Value> {
    if operation == "peerStorageStop" {
        let runtime = mesh_connection::runtime()?;
        let mut owner = OWNER.lock().map_err(|_| unavailable())?;
        if let Some(owner) = owner.take() {
            runtime.block_on(owner.host.close());
        }
        return Ok(json!({}));
    }
    let identity = mesh_connection::identity(v)?;
    let peer: Peer = field(v, "peer")?;
    let runtime = mesh_connection::runtime()?;
    if operation == "peerStorageExchange" {
        let offer: Offer = field(v, "offer")?;
        let action: Operation = field(v, "action")?;
        let alias = field(v, "alias")?;
        let bytes = match v.get("ciphertext") {
            None => Vec::new(),
            Some(value) => {
                let encoded = value.as_str().ok_or_else(unavailable)?;
                if encoded.len() > 4 * peer_storage::MAX_BLOCK_BYTES.div_ceil(3) {
                    return Err(unavailable());
                }
                STANDARD.decode(encoded).map_err(|_| unavailable())?
            }
        };
        let policy = mesh_connection::policy(v)?;
        let bytes = runtime.block_on(storage_exchange(
            &identity, &policy, peer, &offer, action, alias, &bytes,
        ))?;
        return Ok(json!({ "ciphertext": STANDARD.encode(bytes) }));
    }

    let root = Dir::root(text(v, "storageRoot")?)?;
    let subject = peer_storage::local_subject(&identity).map_err(|_| unavailable())?;
    let recipient = peer_storage::linked_subject(peer).map_err(|_| unavailable())?;
    let mut slot = OWNER.lock().map_err(|_| unavailable())?;
    if slot
        .as_ref()
        .is_some_and(|owner| owner.root != root.path() || owner.subject != subject)
    {
        return Err(unavailable());
    }
    if operation == "peerStorageRevokePeer" {
        // Revocation is local and available even when serving is stopped.
        if let Some(owner) = slot.as_ref() {
            runtime.block_on(owner.host.control(|store| store.revoke_peer(recipient)))?;
        } else {
            Custody::open(root.child("custody-v1", true)?, subject)?.revoke_peer(recipient)?;
            root.sync()?;
        }
        return Ok(json!({}));
    }
    if !matches!(operation, "peerStorageIssue" | "peerStorageOffers") {
        return Err(unavailable());
    }
    let quota = if operation == "peerStorageIssue" {
        let bytes = v["quotaBytes"]
            .as_u64()
            .filter(|n| (1..=MAX_QUOTA).contains(n))
            .ok_or_else(unavailable)?;
        Some(Quota {
            bytes,
            entries: u32::try_from(bytes.div_ceil(32 * 1024) + 1).map_err(|_| unavailable())?,
        })
    } else {
        None
    };
    if slot.is_none() {
        *slot = Some(start(v, identity, root, subject)?);
    }
    let owner = slot.as_ref().ok_or_else(unavailable)?;
    let now = peer_storage::now_ms().map_err(|_| unavailable())?;
    if let Some(quota) = quota {
        let expires = now
            .checked_add(7 * 24 * 60 * 60 * 1000)
            .ok_or_else(unavailable)?;
        let grant = runtime.block_on(
            owner
                .host
                .control(|store| store.issue_local(recipient, quota, now, expires)),
        )?;
        Ok(json!({ "offer": owner.host.offer(grant, 1) }))
    } else {
        let grants = runtime.block_on(owner.host.control(|store| store.offers(recipient, now)))?;
        let offers: Vec<_> = grants
            .into_iter()
            .map(|(id, generation)| owner.host.offer(id, generation))
            .collect();
        Ok(json!({ "offers": offers }))
    }
}

fn start(v: &Value, identity: DeviceIdentity, root: Dir, subject: Subject) -> Result<Owner> {
    let relays: Vec<String> = field(v, "relayAllowlist")?;
    if relays.len() > 2 {
        return Err(unavailable());
    }
    let store = Custody::open(root.child("custody-v1", true)?, subject)?;
    root.sync()?;
    let host = mesh_connection::runtime()?
        .block_on(Host::start(
            &identity,
            ([0, 0, 0, 0], 0).into(),
            relays,
            store,
            Custody::apply,
        ))
        .map_err(|_| unavailable())?;
    Ok(Owner {
        subject,
        root: root.path().into(),
        host,
    })
}

fn field<T: DeserializeOwned>(v: &Value, name: &str) -> Result<T> {
    serde_json::from_value(v[name].clone()).map_err(|_| unavailable())
}

fn unavailable() -> String {
    err("Private linked-device storage is unavailable.")
}
