//! Process-exclusive, bounded desktop device identity storage, separate from accounts.
use crate::{
    device_link_journal::{MAX_BYTES, Profile},
    protocol::Result,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroize;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    revision: u64,
    profile: Profile,
}

pub(crate) struct Vault {
    directory: PathBuf,
    _lease: File,
    revision: u64,
    committed: Option<String>,
    pub profile: Profile,
}

fn directory() -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|value| PathBuf::from(value).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|value| PathBuf::from(value).join(".config")));
    Ok(base
        .ok_or("This device's private settings directory is unavailable.")?
        .join("Bluefin/DeviceLinks"))
}
fn private_directory(path: &Path) -> Result<()> {
    let parent = path.parent().ok_or("Invalid device storage directory.")?;
    fs::create_dir_all(parent).map_err(|_| "The private device directory could not be created.")?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => (),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(_) => return Err("The private device directory could not be created.".into()),
    }
    let meta = fs::symlink_metadata(path).map_err(|_| "Device storage is unavailable.")?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err("Device storage must be a private directory.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err("Device storage permissions must allow only this user.".into());
        }
    }
    Ok(())
}
fn regular(path: &Path, file: &File) -> Result<()> {
    let named = fs::symlink_metadata(path).map_err(|_| "Device storage changed.")?;
    let opened = file
        .metadata()
        .map_err(|_| "Device storage is unavailable.")?;
    if !named.is_file() || named.file_type().is_symlink() || !opened.is_file() {
        return Err("Device storage must be a regular private file.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if named.dev() != opened.dev()
            || named.ino() != opened.ino()
            || opened.nlink() != 1
            || opened.permissions().mode() & 0o077 != 0
        {
            return Err("Device storage permissions or identity changed.".into());
        }
    }
    Ok(())
}
fn options() -> OpenOptions {
    let mut value = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        value.mode(0o600);
    }
    value
}
fn records(directory: &Path) -> Result<Vec<(u64, PathBuf)>> {
    let mut values = Vec::new();
    for entry in fs::read_dir(directory).map_err(|_| "Device journal is unavailable.")? {
        let entry = entry.map_err(|_| "Device journal is unavailable.")?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("journal-") || !name.ends_with(".json") {
            continue;
        }
        if name.len() != 33 {
            return Err("Device journal has an invalid record.".into());
        }
        let revision = name
            .get(8..28)
            .filter(|value| value.bytes().all(|b| b.is_ascii_digit()))
            .ok_or("Device journal has an invalid revision.")?
            .parse::<u64>()
            .map_err(|_| "Device journal has an invalid revision.")?;
        if revision == 0 || name != format!("journal-{revision:020}.json") {
            return Err("Device journal has an invalid revision.".into());
        }
        values.push((revision, entry.path()));
        if values.len() > 8 {
            return Err("Device journal has too many unfinished records.".into());
        }
    }
    values.sort_by_key(|(revision, _)| *revision);
    Ok(values)
}
fn read_record(path: &Path, expected: u64) -> Result<(Record, String)> {
    let mut file = File::open(path).map_err(|_| "The saved device identity could not be read.")?;
    regular(path, &file)?;
    if file
        .metadata()
        .map_err(|_| "Device journal is unavailable.")?
        .len()
        > MAX_BYTES as u64
    {
        return Err("Device journal size limit.".into());
    }
    let mut text = String::new();
    (&mut file)
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| "Invalid device journal encoding.")?;
    if text.len() > MAX_BYTES {
        return Err("Device journal size limit.".into());
    }
    let value: Record = serde_json::from_str(&text)
        .map_err(|_| "The saved device journal is damaged. It has not been replaced.")?;
    if value.version != 1 || value.revision != expected {
        return Err("The saved device revision is invalid.".into());
    }
    value.profile.validate()?;
    Ok((value, text))
}
impl Vault {
    pub fn audio_directory(&self) -> Result<PathBuf> {
        let directory = self.directory.join("OwnedAudio");
        private_directory(&directory)?;
        crate::desktop_peer_audio::recover_imports(&directory)?;
        Ok(directory)
    }
    pub fn open() -> Result<Self> {
        Self::open_at(directory()?)
    }
    pub(crate) fn open_at(directory: PathBuf) -> Result<Self> {
        private_directory(&directory)?;
        let path = directory.join("owner.lock");
        if fs::symlink_metadata(&path)
            .is_ok_and(|meta| !meta.is_file() || meta.file_type().is_symlink())
        {
            return Err("The device identity lease must be a regular private file.".into());
        }
        let lease = options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|_| "The device identity lease could not be opened.")?;
        regular(&path, &lease)?;
        lease.try_lock().map_err(|_|"Another Bluefin process owns this device identity. Close its Connect window and quit that process before retrying.")?;
        let saved = records(&directory)?;
        let (revision, profile, committed) = if let Some((revision, path)) = saved.last() {
            let (value, text) = read_record(path, *revision)?;
            (*revision, value.profile, Some(text))
        } else {
            let identity = mesh_connect::native::DeviceIdentity::generate()
                .map_err(|_| "A private device identity could not be created.")?;
            (0, Profile::new(*identity.export_seed()), None)
        };
        let mut vault = Self {
            directory,
            _lease: lease,
            revision,
            committed,
            profile,
        };
        if revision == 0 {
            vault.commit(vault.profile.clone())?;
        }
        Ok(vault)
    }
    pub fn commit(&mut self, next: Profile) -> Result<()> {
        next.validate()?;
        let existing = records(&self.directory)?;
        match (existing.last(), self.committed.as_ref()) {
            (None, None) if self.revision == 0 => (),
            (Some((revision, path)), Some(saved)) if *revision == self.revision => {
                let (_, current) = read_record(path, *revision)?;
                if &current != saved {
                    return Err(
                        "The device journal changed outside its owner. No request was replaced."
                            .into(),
                    );
                }
            }
            _ => {
                return Err("The device journal revision changed. No request was replaced.".into());
            }
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("Device journal revision limit.")?;
        let record = Record {
            version: 1,
            revision,
            profile: next,
        };
        let mut encoded =
            serde_json::to_vec(&record).map_err(|_| "The device journal could not be encoded.")?;
        if encoded.len() > MAX_BYTES {
            encoded.zeroize();
            return Err("Device journal size limit.".into());
        }
        let temporary = self
            .directory
            .join(format!("pending-{}.tmp", uuid::Uuid::new_v4()));
        let target = self.directory.join(format!("journal-{revision:020}.json"));
        // Each final name is new. Rename therefore stays atomic on Windows too;
        // the previous committed record remains readable until this one exists.
        let result = (|| -> Result<()> {
            let mut file = options()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|_| "The device journal could not be prepared.")?;
            file.write_all(&encoded)
                .and_then(|_| file.sync_all())
                .map_err(|_| "The device journal could not be saved.")?;
            drop(file);
            if target.exists() {
                return Err("The device journal revision already exists.".into());
            }
            fs::rename(&temporary, &target)
                .map_err(|_| "The device journal could not be committed.")?;
            #[cfg(unix)]
            File::open(&self.directory)
                .and_then(|file| file.sync_all())
                .map_err(|_| "The device journal directory could not be saved.")?;
            Ok(())
        })();
        let _ = fs::remove_file(&temporary);
        if let Err(error) = result {
            encoded.zeroize();
            return Err(error);
        }
        if let Some(old) = &mut self.committed {
            old.zeroize();
        }
        self.committed =
            Some(String::from_utf8(encoded).map_err(|_| "Invalid device journal encoding.")?);
        self.profile = record.profile;
        self.revision = revision;
        // Keep one previous committed record. Stale records cannot acquire any
        // authority; only the highest complete revision is ever opened.
        for (old, path) in existing {
            if old < revision.saturating_sub(1) {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }
}
impl Drop for Vault {
    fn drop(&mut self) {
        if let Some(text) = &mut self.committed {
            text.zeroize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            Self(
                std::env::temp_dir().join(format!("bluefin-device-vault-{}", uuid::Uuid::new_v4())),
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn desktop_device_identity_has_one_process_owner_and_survives_reopen() {
        let fixture = Fixture::new();
        let mut first = Vault::open_at(fixture.0.clone()).unwrap();
        let seed = first.profile.seed;
        assert!(Vault::open_at(fixture.0.clone()).is_err());
        let peer = mesh_connect::device_link::Peer {
            endpoint_id: [4; 32],
            certificate_sha256: [5; 32],
        };
        let mut next = first.profile.clone();
        next.remember(peer).unwrap();
        first.commit(next).unwrap();
        drop(first);
        let second = Vault::open_at(fixture.0.clone()).unwrap();
        assert_eq!(second.profile.seed, seed);
        assert_eq!(second.profile.peers, vec![peer]);
    }
    #[test]
    fn desktop_journal_corruption_cannot_silently_reset_or_overwrite_identity() {
        let fixture = Fixture::new();
        let mut vault = Vault::open_at(fixture.0.clone()).unwrap();
        let path = records(&fixture.0).unwrap().pop().unwrap().1;
        fs::write(&path, b"{}").unwrap();
        let mut next = vault.profile.clone();
        next.issue = Some([9; 16]);
        assert!(vault.commit(next).is_err());
        assert!(vault.profile.issue.is_none());
        drop(vault);
        assert!(Vault::open_at(fixture.0.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{}");
    }
    #[test]
    fn desktop_journal_keeps_only_current_and_previous_committed_records() {
        let fixture = Fixture::new();
        let mut vault = Vault::open_at(fixture.0.clone()).unwrap();
        for value in 1..8 {
            let mut next = vault.profile.clone();
            next.issue = Some([value; 16]);
            vault.commit(next).unwrap();
        }
        assert_eq!(records(&fixture.0).unwrap().len(), 2);
        drop(vault);
        assert_eq!(
            Vault::open_at(fixture.0.clone()).unwrap().profile.issue,
            Some([7; 16])
        );
    }
    #[cfg(unix)]
    #[test]
    fn desktop_device_vault_refuses_symlinked_journal_or_shared_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let fixture = Fixture::new();
        let vault = Vault::open_at(fixture.0.clone()).unwrap();
        let record = records(&fixture.0).unwrap().pop().unwrap().1;
        drop(vault);
        let other = fixture.0.join("not-a-journal");
        fs::rename(&record, &other).unwrap();
        symlink(&other, &record).unwrap();
        assert!(Vault::open_at(fixture.0.clone()).is_err());
        fs::remove_file(&record).unwrap();
        fs::rename(&other, &record).unwrap();
        fs::set_permissions(&record, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(Vault::open_at(fixture.0.clone()).is_err());
    }
}
