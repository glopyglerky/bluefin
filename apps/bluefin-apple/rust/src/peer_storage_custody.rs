//! A private native custody directory for opaque, independently encrypted blocks.
//! The caller owns the durable consent UI and derives subjects from live peer proof.

use crate::{err, offline::Dir, Result};
use bluefin_mesh_connect::{
    native::peer_storage::{Operation, Reply, Request, MAX_BLOCK_BYTES},
    resource_grant::{Grant, Liveness, Scope, Subject},
    storage_capacity::{permits, Quota, Usage},
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
};

type Id = [u8; 32];
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_LEASES: usize = 32;
const MAX_ALIASES: u32 = 512;
const DISK_FLOOR: u64 = 256 * 1024 * 1024;
const DEVICE_QUOTA: Quota = Quota {
    bytes: 16 * 1024 * 1024,
    entries: MAX_ALIASES,
};

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Principal {
    account: Id,
    endpoint: Id,
}

impl From<Subject> for Principal {
    fn from(subject: Subject) -> Self {
        Self {
            account: subject.account,
            endpoint: subject.endpoint,
        }
    }
}

impl From<Principal> for Subject {
    fn from(principal: Principal) -> Self {
        Self {
            account: principal.account,
            endpoint: principal.endpoint,
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Block {
    digest: Id,
    len: u64,
}

impl Block {
    fn identify(bytes: &[u8]) -> Self {
        Self {
            digest: Sha256::digest(bytes).into(),
            len: bytes.len() as u64,
        }
    }

    fn path(self) -> String {
        use std::fmt::Write;
        self.digest
            .iter()
            .fold(String::from("block-"), |mut name, byte| {
                let _ = write!(name, "{byte:02x}");
                name
            })
    }

    fn valid(self) -> bool {
        (1..=MAX_BLOCK_BYTES as u64).contains(&self.len)
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Alias {
    id: Id,
    /// Deletion retains a charged tombstone until the grant is retired.
    block: Option<Block>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Lease {
    id: Id,
    peer: Principal,
    generation: u64,
    starts_ms: u64,
    expires_ms: u64,
    bytes: u64,
    aliases: u32,
    objects: Vec<Alias>,
}

impl Lease {
    fn quota(&self) -> Quota {
        Quota {
            bytes: self.bytes,
            entries: self.aliases,
        }
    }

    fn usage(&self) -> Option<Usage> {
        let bytes = self
            .objects
            .iter()
            .filter_map(|entry| entry.block)
            .try_fold(0_u64, |sum, block| sum.checked_add(block.len))?;
        Some(Usage {
            bytes,
            entries: self.objects.len().try_into().ok()?,
        })
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    owner: Principal,
    resource: Id,
    observed_ms: u64,
    leases: Vec<Lease>,
}

impl Manifest {
    fn validate(&self, owner: Subject) -> Result<()> {
        use std::collections::BTreeSet;
        if self.version != 1
            || self.owner != owner.into()
            || self.resource == [0; 32]
            || self.leases.len() > MAX_LEASES
        {
            return Err(unavailable());
        }

        let mut leases = BTreeSet::new();
        let mut reserved = 0_u32;
        for lease in &self.leases {
            let Some(usage) = lease.usage() else {
                return Err(unavailable());
            };
            reserved = reserved
                .checked_add(lease.aliases)
                .ok_or_else(unavailable)?;
            if reserved > MAX_ALIASES
                || !leases.insert(lease.id)
                || lease.id == [0; 32]
                || lease.peer.account == [0; 32]
                || lease.peer.endpoint == [0; 32]
                || lease.generation == 0
                || lease.starts_ms >= lease.expires_ms
                || lease.aliases == 0
                || lease.bytes == 0
                || usage.bytes > lease.bytes
                || usage.entries > lease.aliases
            {
                return Err(unavailable());
            }
            let mut aliases = BTreeSet::new();
            if !lease.objects.iter().all(|alias| {
                alias.id != [0; 32]
                    && aliases.insert(alias.id)
                    && alias.block.is_none_or(Block::valid)
            }) {
                return Err(unavailable());
            }
        }
        self.blocks()?;
        Ok(())
    }

    fn blocks(&self) -> Result<BTreeMap<Id, u64>> {
        let mut blocks = BTreeMap::new();
        for block in self
            .leases
            .iter()
            .flat_map(|lease| lease.objects.iter())
            .filter_map(|entry| entry.block)
        {
            if blocks
                .insert(block.digest, block.len)
                .is_some_and(|len| len != block.len)
            {
                return Err(unavailable());
            }
        }
        Ok(blocks)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    blocks: Vec<Block>,
}

/// Open on the app-owned, descriptor-pinned directory. Its exclusive lock is
/// held for this handle's lifetime; the service must serialize calls and bound
/// concurrent network transfers separately.
pub(crate) struct Custody {
    dir: Dir,
    manifest: Manifest,
    healthy: bool,
}

impl Custody {
    pub(crate) fn open(dir: Dir, owner: Subject) -> Result<Self> {
        if owner.account == [0; 32] || owner.endpoint == [0; 32] {
            return Err(unavailable());
        }
        dir.lock()?;
        let manifest = match read_json(&dir, "index.json")? {
            Some(manifest) => manifest,
            None => {
                if read_json::<Journal>(&dir, "journal.json")?.is_some() {
                    return Err(unavailable());
                }
                dir.remove("index.json.tmp")?;
                let manifest = Manifest {
                    version: 1,
                    owner: owner.into(),
                    resource: random_id()?,
                    observed_ms: 0,
                    leases: Vec::new(),
                };
                write_json(&dir, "index.json", &manifest)?;
                manifest
            }
        };
        manifest.validate(owner)?;
        let store = Self {
            dir,
            manifest,
            healthy: true,
        };
        store.recover()?;
        Ok(store)
    }

    /// An explicit local storage grant. Free space must come from the owner's
    /// current filesystem observation, never a request field from a remote peer.
    pub(crate) fn issue(
        &mut self,
        recipient: Subject,
        quota: Quota,
        policy: Quota,
        free_bytes: u64,
        floor_bytes: u64,
        now_ms: u64,
        expires_ms: u64,
    ) -> Result<Id> {
        self.check_time(now_ms)?;
        let mut next = self.manifest.clone();
        if next.leases.len() == MAX_LEASES
            || now_ms >= expires_ms
            || recipient.account == [0; 32]
            || recipient.endpoint == [0; 32]
        {
            return Err(unavailable());
        }

        let reserved = next
            .leases
            .iter()
            .try_fold(
                Quota {
                    bytes: 0,
                    entries: 0,
                },
                |sum, lease| {
                    Some(Quota {
                        bytes: sum.bytes.checked_add(lease.bytes)?,
                        entries: sum.entries.checked_add(lease.aliases)?,
                    })
                },
            )
            .ok_or_else(unavailable)?;
        let physical = next
            .blocks()?
            .into_values()
            .try_fold(0_u64, u64::checked_add)
            .ok_or_else(unavailable)?;
        let policy = Quota {
            bytes: policy.bytes,
            entries: policy.entries.min(MAX_ALIASES),
        };
        if !policy.can_reserve(reserved, quota, free_bytes, physical, floor_bytes) {
            return Err(unavailable());
        }
        let id = random_id()?;
        if next.leases.iter().any(|lease| lease.id == id) {
            return Err(unavailable());
        }
        next.leases.push(Lease {
            id,
            peer: recipient.into(),
            generation: 1,
            starts_ms: now_ms,
            expires_ms,
            bytes: quota.bytes,
            aliases: quota.entries,
            objects: Vec::new(),
        });
        next.observed_ms = now_ms;
        self.commit(next, &[], None)?;
        Ok(id)
    }

    pub(crate) fn issue_local(
        &mut self,
        recipient: Subject,
        quota: Quota,
        now_ms: u64,
        expires_ms: u64,
    ) -> Result<Id> {
        self.reap(now_ms)?;
        let free = self.dir.available_bytes()?;
        self.issue(
            recipient,
            quota,
            DEVICE_QUOTA,
            free,
            DISK_FLOOR,
            now_ms,
            expires_ms,
        )
    }

    pub(crate) fn offers(&mut self, peer: Subject, now_ms: u64) -> Result<Vec<(Id, u64)>> {
        self.reap(now_ms)?;
        Ok(self
            .manifest
            .leases
            .iter()
            .filter(|lease| lease.peer == peer.into() && lease.expires_ms > now_ms)
            .map(|lease| (lease.id, lease.generation))
            .collect())
    }

    pub(crate) fn revoke_peer(&mut self, peer: Subject) -> Result<()> {
        self.remove_leases(|lease| lease.peer == peer.into(), None)
    }

    fn reap(&mut self, now_ms: u64) -> Result<()> {
        self.check_time(now_ms)?;
        self.remove_leases(|lease| lease.expires_ms <= now_ms, Some(now_ms))
    }

    fn remove_leases(
        &mut self,
        matches: impl Fn(&Lease) -> bool,
        now_ms: Option<u64>,
    ) -> Result<()> {
        if !self.healthy {
            return Err(unavailable());
        }
        let mut next = self.manifest.clone();
        let mut affected = Vec::new();
        next.leases.retain(|lease| {
            if !matches(lease) {
                return true;
            }
            affected.extend(lease.objects.iter().filter_map(|entry| entry.block));
            false
        });
        if next.leases.len() == self.manifest.leases.len() {
            return Ok(());
        }
        if let Some(now_ms) = now_ms {
            next.observed_ms = now_ms;
        }
        self.commit(next, &affected, None)
    }

    pub(crate) fn apply(
        &mut self,
        peer: Subject,
        now_ms: u64,
        request: Request,
        bytes: &[u8],
    ) -> bluefin_mesh_connect::Result<Reply> {
        use bluefin_mesh_connect::Error;
        self.reap(now_ms).map_err(|_| Error::Authentication)?;
        let index = self
            .authorized(request.grant_id, request.generation, peer, now_ms)
            .map_err(|_| Error::Authentication)?;
        let expires_ms = self.manifest.leases[index].expires_ms;
        let Request {
            grant_id,
            generation,
            alias,
            operation,
        } = request;
        let data = match operation {
            Operation::Put => {
                // Account for the maximum transient metadata and full ingest
                // regardless of whether the ciphertext matches an old block.
                let required = DISK_FLOOR + bytes.len() as u64 + 2 * MAX_MANIFEST_BYTES as u64;
                if self
                    .dir
                    .available_bytes()
                    .map_err(|_| Error::Authentication)?
                    < required
                {
                    return Err(Error::Authentication);
                }
                self.put(grant_id, generation, peer, now_ms, alias, bytes)
                    .map(|()| Vec::new())
            }
            Operation::Get => self.get(grant_id, generation, peer, now_ms, alias),
            Operation::Remove => self
                .remove(grant_id, generation, peer, now_ms, alias)
                .map(|()| Vec::new()),
        }
        .map_err(|_| Error::Authentication)?;
        Ok(Reply { data, expires_ms })
    }

    /// Store the complete block received on this operation. There is no short
    /// write, hash query, or conditional receipt exposing a deduplication hit.
    pub(crate) fn put(
        &mut self,
        grant: Id,
        generation: u64,
        peer: Subject,
        now_ms: u64,
        alias: Id,
        ciphertext: &[u8],
    ) -> Result<()> {
        let index = self.authorized(grant, generation, peer, now_ms)?;
        let mut next = self.manifest.clone();
        let lease = &mut next.leases[index];
        if alias == [0; 32] || !(1..=MAX_BLOCK_BYTES).contains(&ciphertext.len()) {
            return Err(unavailable());
        }
        let block = Block::identify(ciphertext);
        if let Some(existing) = lease.objects.iter().find(|entry| entry.id == alias) {
            if existing.block != Some(block) {
                return Err(unavailable());
            }
            self.read_block(block)?;
            return self.observe(now_ms);
        }
        if lease
            .quota()
            .admit(lease.usage().ok_or_else(unavailable)?, block.len)
            .is_none()
        {
            return Err(unavailable());
        }
        lease.objects.push(Alias {
            id: alias,
            block: Some(block),
        });
        next.observed_ms = now_ms;
        self.commit(next, &[block], Some((block, ciphertext)))
    }

    pub(crate) fn get(
        &mut self,
        grant: Id,
        generation: u64,
        peer: Subject,
        now_ms: u64,
        alias: Id,
    ) -> Result<Vec<u8>> {
        let index = self.authorized(grant, generation, peer, now_ms)?;
        let block = self.manifest.leases[index]
            .objects
            .iter()
            .find(|entry| entry.id == alias)
            .and_then(|entry| entry.block)
            .ok_or_else(unavailable)?;
        let bytes = self.read_block(block)?;
        self.observe(now_ms)?;
        Ok(bytes)
    }

    pub(crate) fn remove(
        &mut self,
        grant: Id,
        generation: u64,
        peer: Subject,
        now_ms: u64,
        alias: Id,
    ) -> Result<()> {
        let index = self.authorized(grant, generation, peer, now_ms)?;
        let mut next = self.manifest.clone();
        let entry = next.leases[index]
            .objects
            .iter_mut()
            .find(|entry| entry.id == alias)
            .ok_or_else(unavailable)?;
        let Some(block) = entry.block.take() else {
            return self.observe(now_ms);
        };
        next.observed_ms = now_ms;
        self.commit(next, &[block], None)
    }

    /// Called only through the local owner interface. Commit the removal of
    /// authority before deleting the unreferenced bytes.
    #[cfg(test)]
    fn revoke(&mut self, id: Id) -> Result<()> {
        self.remove_leases(|lease| lease.id == id, None)
    }

    fn check_time(&self, now_ms: u64) -> Result<()> {
        if self.healthy && now_ms >= self.manifest.observed_ms {
            Ok(())
        } else {
            Err(unavailable())
        }
    }

    fn observe(&mut self, now_ms: u64) -> Result<()> {
        if now_ms > self.manifest.observed_ms {
            let mut next = self.manifest.clone();
            next.observed_ms = now_ms;
            self.commit(next, &[], None)?;
        }
        Ok(())
    }

    fn authorized(&self, id: Id, generation: u64, peer: Subject, now_ms: u64) -> Result<usize> {
        self.check_time(now_ms)?;
        let index = self
            .manifest
            .leases
            .iter()
            .position(|lease| lease.id == id)
            .ok_or_else(unavailable)?;
        let lease = &self.manifest.leases[index];
        let owner = self.manifest.owner.into();
        let resource = self.manifest.resource;
        let grant = Grant {
            id,
            issuer: owner,
            subject: lease.peer.into(),
            resource,
            scope: Scope::StorageCapacity,
            generation: lease.generation,
            not_before_ms: lease.starts_ms,
            expires_ms: lease.expires_ms,
        };
        if !permits(
            &grant,
            owner,
            peer,
            resource,
            generation,
            now_ms,
            Liveness::Active {
                generation: lease.generation,
            },
        ) {
            return Err(unavailable());
        }
        Ok(index)
    }

    fn read_block(&self, block: Block) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(block.len as usize);
        self.dir
            .open(&block.path(), false)?
            .take(block.len + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unavailable())?;
        if Block::identify(&bytes) != block {
            return Err(unavailable());
        }
        Ok(bytes)
    }

    fn commit(
        &mut self,
        next: Manifest,
        affected: &[Block],
        write: Option<(Block, &[u8])>,
    ) -> Result<()> {
        // A failed write or directory fsync can be ambiguous. Only reopening
        // and replaying the journal may make the store usable again.
        self.healthy = false;
        if !affected.is_empty() {
            write_json(
                &self.dir,
                "journal.json",
                &Journal {
                    blocks: affected.to_vec(),
                },
            )?;
        }
        if let Some((block, bytes)) = write {
            let old = self.manifest.blocks()?;
            write_bytes(&self.dir, "ingest", bytes)?;
            if old.get(&block.digest) == Some(&block.len) {
                self.read_block(block)?;
                self.dir.remove("ingest")?;
            } else if old.contains_key(&block.digest) {
                return Err(unavailable());
            } else {
                self.dir.rename("ingest", &block.path())?;
            }
        }
        write_json(&self.dir, "index.json", &next)?;
        self.manifest = next;
        self.recover()?;
        self.healthy = true;
        Ok(())
    }

    fn recover(&self) -> Result<()> {
        self.dir.remove("ingest")?;
        for temporary in ["index.json.tmp", "journal.json.tmp", "ingest.tmp"] {
            self.dir.remove(temporary)?;
        }
        if let Some(journal) = read_json::<Journal>(&self.dir, "journal.json")? {
            if journal.blocks.len() > MAX_ALIASES as usize
                || !journal.blocks.iter().all(|block| block.valid())
            {
                return Err(unavailable());
            }
            let live = self.manifest.blocks()?;
            for block in journal.blocks {
                if !live.contains_key(&block.digest) {
                    self.dir.remove(&block.path())?;
                }
            }
            self.dir.sync()?;
            self.dir.remove("journal.json")?;
        }
        self.dir.sync()
    }
}

fn random_id() -> Result<Id> {
    let mut id = [0; 32];
    getrandom::fill(&mut id).map_err(|_| unavailable())?;
    if id == [0; 32] {
        Err(unavailable())
    } else {
        Ok(id)
    }
}

fn read_json<T: DeserializeOwned>(dir: &Dir, name: &str) -> Result<Option<T>> {
    let Some(file) = dir.open_existing(name, false)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take((MAX_MANIFEST_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| unavailable())?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(unavailable());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| unavailable())
}

fn write_json<T: Serialize>(dir: &Dir, name: &str, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec(value).map_err(|_| unavailable())?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(unavailable());
    }
    write_bytes(dir, name, &bytes)
}

fn write_bytes(dir: &Dir, name: &str, bytes: &[u8]) -> Result<()> {
    let temp = format!("{name}.tmp");
    let mut file = dir.open(&temp, true)?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| unavailable())?;
    dir.rename(&temp, name)
}

fn unavailable() -> String {
    err("Private block custody is unavailable.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().canonicalize().unwrap();
            let name = format!(
                "m0-{}",
                Block {
                    digest: random_id().unwrap(),
                    len: 1
                }
                .path()
            );
            let path = root.join(name);
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn dir(&self) -> Dir {
            Dir::root(self.0.to_str().unwrap()).unwrap()
        }

        fn open(&self) -> Custody {
            Custody::open(self.dir(), subject(1)).unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn subject(n: u8) -> Subject {
        Subject {
            account: [n; 32],
            endpoint: [n + 10; 32],
        }
    }

    fn issue(store: &mut Custody, who: Subject) -> Id {
        let quota = Quota {
            bytes: 64,
            entries: 2,
        };
        let budget = Quota {
            bytes: 256,
            entries: 8,
        };
        store.issue(who, quota, budget, 4096, 128, 10, 100).unwrap()
    }

    #[test]
    fn block_retry_and_duplicate_custody_do_not_share_authority() {
        let fixture = Fixture::new();
        let alice = subject(2);
        let bob = subject(3);
        let alias = [12; 32];
        let bytes = b"opaque block fixture";
        let path = fixture.0.join(Block::identify(bytes).path());
        let mut store = fixture.open();
        let first = issue(&mut store, alice);
        let second = issue(&mut store, bob);
        store.put(first, 1, alice, 11, alias, bytes).unwrap();
        store.put(first, 1, alice, 11, alias, bytes).unwrap();
        assert_eq!(store.manifest.leases[0].objects.len(), 1);
        assert!(store.get(first, 1, bob, 11, alias).is_err());
        assert!(store.get(second, 1, bob, 11, alias).is_err());
        store.put(second, 1, bob, 11, alias, bytes).unwrap();
        assert_eq!(store.manifest.blocks().unwrap().len(), 1);
        assert_eq!(
            store.manifest.leases[0].usage().unwrap().bytes,
            bytes.len() as u64
        );
        assert_eq!(
            store.manifest.leases[1].usage().unwrap().bytes,
            bytes.len() as u64
        );
        drop(store);

        let mut store = fixture.open();
        assert!(store.get(first, 1, alice, 10, alias).is_err());
        assert_eq!(store.get(first, 1, alice, 12, alias).unwrap(), bytes);
        store.revoke(first).unwrap();
        assert!(path.is_file());
        assert!(store.get(first, 1, alice, 12, alias).is_err());
        assert_eq!(store.get(second, 1, bob, 12, alias).unwrap(), bytes);
        store.remove(second, 1, bob, 13, alias).unwrap();
        assert!(!path.exists());
        assert!(store.put(second, 1, bob, 13, alias, bytes).is_err());
    }

    #[test]
    fn opening_reclaims_an_uncommitted_block_and_keeps_a_referenced_duplicate() {
        let fixture = Fixture::new();
        let mut store = fixture.open();
        let peer = subject(2);
        let grant = issue(&mut store, peer);
        let alias = [43; 32];
        let kept = b"retained block";
        store.put(grant, 1, peer, 12, alias, kept).unwrap();
        drop(store);
        let orphan = b"uncommitted block";
        let lost = Block::identify(orphan);
        let retained = Block::identify(kept);
        let dir = fixture.dir();
        dir.lock().unwrap();
        write_json(
            &dir,
            "journal.json",
            &Journal {
                blocks: vec![retained, lost],
            },
        )
        .unwrap();
        write_bytes(&dir, &lost.path(), orphan).unwrap();
        drop(dir);

        let mut store = fixture.open();
        assert!(!fixture.0.join(lost.path()).exists());
        assert_eq!(store.get(grant, 1, peer, 13, alias).unwrap(), kept);
        assert!(store.get(grant, 1, peer, 100, alias).is_err());
    }

    #[tokio::test]
    async fn peer_storage_over_authenticated_transport_enforces_revoke_and_restart() {
        use bluefin_mesh_connect::{
            device_link::Peer,
            native::{
                peer_storage::{self, Host},
                DeviceIdentity, PqcEndpoint,
            },
        };
        let fixture = Fixture::new();
        let host = DeviceIdentity::from_seed([70; 32]).unwrap();
        let client = DeviceIdentity::from_seed([71; 32]).unwrap();
        let stranger = DeviceIdentity::from_seed([72; 32]).unwrap();
        let host_principal = peer_storage::local_subject(&host).unwrap();
        let client_principal = peer_storage::local_subject(&client).unwrap();
        let host_pin = Peer {
            endpoint_id: host_principal.endpoint,
            certificate_sha256: host.certificate_sha256(),
        };
        let mut store = Custody::open(fixture.dir(), host_principal).unwrap();
        let now = peer_storage::now_ms().unwrap();
        let quota = Quota {
            bytes: 64,
            entries: 2,
        };
        let grant = store
            .issue(
                client_principal,
                quota,
                DEVICE_QUOTA,
                4096,
                0,
                now,
                now + 60_000,
            )
            .unwrap();
        let bind = ([127, 0, 0, 1], 0).into();
        let server = Host::start(&host, bind, Vec::new(), store, Custody::apply)
            .await
            .unwrap();
        let offer = server.offer(grant, 1);
        assert_ne!(offer.address.endpoint_id, host_principal.endpoint);
        let sender = PqcEndpoint::client(&client).await.unwrap();
        let other = PqcEndpoint::client(&stranger).await.unwrap();
        let alias = [9; 32];
        peer_storage::exchange(&sender, host_pin, &offer, Operation::Put, alias, b"sealed")
            .await
            .unwrap();
        assert!(
            peer_storage::exchange(&other, host_pin, &offer, Operation::Get, alias, &[])
                .await
                .is_err()
        );
        server.close().await;

        let store = Custody::open(fixture.dir(), host_principal).unwrap();
        let server = Host::start(&host, bind, Vec::new(), store, Custody::apply)
            .await
            .unwrap();
        let reopened = server.offer(grant, 1);
        assert_eq!(offer.address.endpoint_id, reopened.address.endpoint_id);
        let result =
            peer_storage::exchange(&sender, host_pin, &reopened, Operation::Get, alias, &[])
                .await
                .unwrap();
        assert_eq!(result, b"sealed");
        server
            .control(|store| store.revoke_peer(client_principal))
            .await
            .unwrap();
        assert!(
            peer_storage::exchange(&sender, host_pin, &reopened, Operation::Get, alias, &[])
                .await
                .is_err()
        );
        server.close().await;
        sender.close().await;
        other.close().await;
    }
}
