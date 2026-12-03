//! One process owns an atomic native account journal. Windows custody uses DPAPI.
use crate::protocol::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zeroize::{Zeroize, Zeroizing};
const MAX_BYTES: usize = 128 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    revision: u64,
    journal: Value,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Installation {
    version: u8,
    device_seed: String,
}
fn checked_seed(seed: &str) -> Result<Zeroizing<String>> {
    if seed.len() != 64
        || !seed
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("The protected Bluefin installation key is invalid.".into());
    }
    let mut bytes = Zeroizing::new([0; 32]);
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&seed[i * 2..i * 2 + 2], 16)
            .map_err(|_| "The protected Bluefin installation key is invalid.")?;
    }
    mesh_connect::native::DeviceIdentity::from_seed(*bytes)
        .map_err(|_| "The protected Bluefin installation key is invalid.")?;
    Ok(Zeroizing::new(seed.to_owned()))
}
pub(crate) trait Store {
    fn journal(&self) -> &Value;
    fn commit(&mut self, next: Value) -> Result<()>;
}
pub(crate) struct Vault {
    directory: PathBuf,
    _lease: File,
    revision: u64,
    committed: Option<Vec<u8>>,
    journal: Value,
}
#[cfg(all(target_os = "linux", feature = "vega-device-links"))]
fn directory() -> Result<PathBuf> {
    // Vega maps /data into this application's private durable filesystem.
    // Never fall back to a desktop HOME/XDG path inside a native TV process.
    let root = Path::new("/data");
    let metadata =
        fs::symlink_metadata(root).map_err(|_| "Vega private account storage is unavailable.")?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("Vega private account storage is unavailable.".into());
    }
    Ok(root.join("bluefin-native-account"))
}
#[cfg(not(all(target_os = "linux", feature = "vega-device-links")))]
fn directory() -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base =
        std::env::var_os("HOME").map(|v| PathBuf::from(v).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|v| PathBuf::from(v).join(".config")));
    Ok(base
        .ok_or("Bluefin private account storage is unavailable.")?
        .join("Bluefin/NativeAccount"))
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
fn private_directory(path: &Path) -> Result<()> {
    fs::create_dir_all(path.parent().ok_or("Invalid account directory.")?)
        .map_err(|_| "Cannot create the Bluefin account directory.")?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err("Cannot create private Bluefin account storage.".into()),
    }
    let meta = fs::symlink_metadata(path).map_err(|_| "Account storage is unavailable.")?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err("Account storage must be a private directory.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err("Account storage must be accessible only to this user.".into());
        }
    }
    Ok(())
}
fn regular(path: &Path, file: &File) -> Result<()> {
    let named = fs::symlink_metadata(path).map_err(|_| "The account journal changed.")?;
    let opened = file
        .metadata()
        .map_err(|_| "The account journal is unavailable.")?;
    if !named.is_file() || named.file_type().is_symlink() || !opened.is_file() {
        return Err("The account journal must be a private regular file.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if named.dev() != opened.dev()
            || named.ino() != opened.ino()
            || opened.nlink() != 1
            || opened.permissions().mode() & 0o077 != 0
        {
            return Err("The account journal permissions or owner changed.".into());
        }
    }
    Ok(())
}
fn records(directory: &Path) -> Result<Vec<(u64, PathBuf)>> {
    let mut values = Vec::new();
    for entry in fs::read_dir(directory).map_err(|_| "The account journal is unavailable.")? {
        let entry = entry.map_err(|_| "The account journal is unavailable.")?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("journal-") || !name.ends_with(".bin") {
            continue;
        }
        let revision = name
            .get(8..28)
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n > 0)
            .ok_or("Invalid saved account revision.")?;
        if name != format!("journal-{revision:020}.bin") {
            return Err("Invalid saved account revision.".into());
        }
        values.push((revision, entry.path()));
        if values.len() > 8 {
            return Err("The account journal has too many unfinished records.".into());
        }
    }
    values.sort_by_key(|v| v.0);
    Ok(values)
}
fn read(path: &Path, revision: u64) -> Result<(Record, Vec<u8>)> {
    let mut file = File::open(path).map_err(|_| "Cannot read the protected account journal.")?;
    regular(path, &file)?;
    if file
        .metadata()
        .map_err(|_| "Account storage is unavailable.")?
        .len()
        > MAX_BYTES as u64
    {
        return Err("The account journal exceeds its limit.".into());
    }
    let mut encoded = Vec::new();
    (&mut file)
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut encoded)
        .map_err(|_| "Cannot read the account journal.")?;
    if encoded.len() > MAX_BYTES {
        return Err("The account journal exceeds its limit.".into());
    }
    let mut plain = unprotect(&encoded)?;
    let decoded = serde_json::from_slice::<Record>(&plain);
    plain.zeroize();
    let record=decoded.map_err(|_|"The saved account format is invalid. Legacy HTTP accounts must reconnect with Bluefin Connect.")?;
    if record.version != 1
        || record.revision != revision
        || (!record.journal.is_null() && !record.journal.is_object())
    {
        return Err("The saved account revision is invalid. It has not been replaced.".into());
    }
    Ok((record, encoded))
}
#[cfg(not(target_os = "windows"))]
fn commit_file(temporary: &Path, target: &Path) -> Result<()> {
    fs::rename(temporary, target).map_err(|_| "Cannot commit the account journal.".to_owned())
}
#[cfg(target_os = "windows")]
fn commit_file(temporary: &Path, target: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
    let encode = |path: &Path| -> Result<Vec<u16>> {
        let value: Vec<_> = path.as_os_str().encode_wide().collect();
        if value.is_empty() || value.contains(&0) {
            return Err("Invalid account storage path.".into());
        }
        Ok(value.into_iter().chain(Some(0)).collect())
    };
    let from = encode(temporary)?;
    let to = encode(target)?;
    // Same-directory immutable revisions. No replacement, cross-volume copy or
    // deferred reboot flag is permitted. Return only after the OS's durable move.
    let moved = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if moved == 0 {
        Err("Cannot durably commit the protected account journal.".into())
    } else {
        Ok(())
    }
}
impl Vault {
    /// Installation authority survives account sign-out and journal retirement.
    /// The existing process lease protects this independent durable record.
    pub(crate) fn installation_seed(&mut self) -> Result<Zeroizing<String>> {
        let path = self.directory.join("installation.bin");
        match fs::symlink_metadata(&path) {
            Ok(_) => return Self::read_installation(&path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("The protected Bluefin installation key is unavailable.".into()),
        }
        let seed = if let Some(seed) = self.journal.get("deviceSeed").and_then(Value::as_str) {
            checked_seed(seed)?
        } else {
            let identity = mesh_connect::native::DeviceIdentity::generate()
                .map_err(|_| "Bluefin could not create its installation key.")?;
            let seed = identity.export_seed();
            use std::fmt::Write;
            Zeroizing::new(
                seed.iter()
                    .fold(String::with_capacity(64), |mut out, byte| {
                        let _ = write!(out, "{byte:02x}");
                        out
                    }),
            )
        };
        let mut value = Installation {
            version: 1,
            device_seed: seed.to_string(),
        };
        let serialized = serde_json::to_vec(&value);
        value.device_seed.zeroize();
        let plain = Zeroizing::new(serialized.map_err(|_| "Cannot encode the installation key.")?);
        let encoded = Zeroizing::new(protect(&plain)?);
        if encoded.len() > MAX_BYTES {
            return Err("Installation key storage limit.".into());
        }
        let temporary = self
            .directory
            .join(format!("installation-pending-{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            let mut file = options()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|_| "Cannot prepare the protected installation key.")?;
            file.write_all(&encoded)
                .and_then(|_| file.sync_all())
                .map_err(|_| "Cannot save the protected installation key.")?;
            drop(file);
            if fs::symlink_metadata(&path).is_ok() {
                return Err(
                    "The protected installation key changed. No key was replaced.".to_owned(),
                );
            }
            commit_file(&temporary, &path)?;
            #[cfg(unix)]
            File::open(&self.directory)
                .and_then(|f| f.sync_all())
                .map_err(|_| "Cannot save the installation key directory.")?;
            let restored = Self::read_installation(&path)?;
            if *restored != *seed {
                return Err("The saved installation key changed.".to_owned());
            }
            Ok(restored)
        })();
        let _ = fs::remove_file(&temporary);
        result
    }
    fn read_installation(path: &Path) -> Result<Zeroizing<String>> {
        let mut file =
            File::open(path).map_err(|_| "Cannot read the protected installation key.")?;
        regular(path, &file)?;
        let mut encoded = Zeroizing::new(Vec::new());
        (&mut file)
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut encoded)
            .map_err(|_| "Cannot read the protected installation key.")?;
        if encoded.len() > MAX_BYTES {
            return Err("Installation key storage limit.".into());
        }
        let plain = Zeroizing::new(unprotect(&encoded)?);
        let mut value: Installation = serde_json::from_slice(&plain)
            .map_err(|_| "The protected installation key is invalid. It has not been replaced.")?;
        let result = if value.version == 1 {
            checked_seed(&value.device_seed)
        } else {
            Err("The protected installation key version is unsupported.".into())
        };
        value.device_seed.zeroize();
        result
    }
    pub fn has_saved() -> bool {
        let Ok(directory) = directory() else {
            return false;
        };
        let Ok(records) = records(&directory) else {
            return directory.exists();
        };
        records.last().is_some_and(|(revision, path)| {
            read(path, *revision)
                .map(|(record, _)| !record.journal.is_null())
                .unwrap_or(true)
        })
    }
    pub fn open() -> Result<Self> {
        Self::open_at(directory()?)
    }
    fn open_at(directory: PathBuf) -> Result<Self> {
        private_directory(&directory)?;
        let lock = directory.join("owner.lock");
        if fs::symlink_metadata(&lock).is_ok_and(|m| !m.is_file() || m.file_type().is_symlink()) {
            return Err("Invalid account ownership file.".into());
        }
        let lease = options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock)
            .map_err(|_| "Cannot acquire account storage.")?;
        regular(&lock, &lease)?;
        lease.try_lock().map_err(
            |_| "Another Bluefin process owns this account. Close that process and resume here.",
        )?;
        let saved = records(&directory)?;
        let (revision, journal, committed) = if let Some((revision, path)) = saved.last() {
            let (record, encoded) = read(path, *revision)?;
            (*revision, record.journal, Some(encoded))
        } else {
            (0, Value::Null, None)
        };
        Ok(Self {
            directory,
            _lease: lease,
            revision,
            journal,
            committed,
        })
    }
}
impl Store for Vault {
    fn journal(&self) -> &Value {
        &self.journal
    }
    fn commit(&mut self, next: Value) -> Result<()> {
        let existing = records(&self.directory)?;
        match (existing.last(), self.committed.as_ref()) {
            (None, None) if self.revision == 0 => {}
            (Some((revision, path)), Some(saved)) if *revision == self.revision => {
                let (_, mut bytes) = read(path, *revision)?;
                let matches = &bytes == saved;
                bytes.zeroize();
                if !matches {
                    return Err(
                        "The saved account changed outside its owner. No request was replaced."
                            .into(),
                    );
                }
            }
            _ => {
                return Err(
                    "The account journal revision changed. No request was replaced.".into(),
                );
            }
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("Account journal revision limit.")?;
        let record = Record {
            version: 1,
            revision,
            journal: next,
        };
        let mut plain =
            serde_json::to_vec(&record).map_err(|_| "Cannot encode the account journal.")?;
        if plain.len() > 64 * 1024 {
            plain.zeroize();
            return Err("The account journal exceeds its limit.".into());
        }
        let protected = protect(&plain);
        plain.zeroize();
        let mut encoded = protected?;
        if encoded.len() > MAX_BYTES {
            encoded.zeroize();
            return Err("The protected account journal exceeds its limit.".into());
        }
        let temporary = self
            .directory
            .join(format!("pending-{}.tmp", uuid::Uuid::new_v4()));
        let target = self.directory.join(format!("journal-{revision:020}.bin"));
        let result = (|| {
            let mut file = options()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|_| "Cannot prepare the account journal.")?;
            file.write_all(&encoded)
                .and_then(|_| file.sync_all())
                .map_err(|_| "Cannot save the account journal.")?;
            drop(file);
            if target.exists() {
                return Err("The account journal revision already exists.".to_owned());
            }
            commit_file(&temporary, &target)?;
            #[cfg(unix)]
            File::open(&self.directory)
                .and_then(|file| file.sync_all())
                .map_err(|_| "Cannot save the account directory.")?;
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
        self.committed = Some(encoded);
        self.revision = revision;
        erase(&mut self.journal);
        self.journal = record.journal;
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
        if let Some(bytes) = &mut self.committed {
            bytes.zeroize();
        }
        erase(&mut self.journal);
    }
}
pub(crate) fn erase(value: &mut Value) {
    match value {
        Value::String(s) => s.zeroize(),
        Value::Array(values) => values.iter_mut().for_each(erase),
        Value::Object(values) => values.values_mut().for_each(erase),
        _ => {}
    }
    *value = Value::Null;
}
#[cfg(not(target_os = "windows"))]
fn protect(bytes: &[u8]) -> Result<Vec<u8>> {
    Ok(bytes.to_vec())
}
#[cfg(not(target_os = "windows"))]
fn unprotect(bytes: &[u8]) -> Result<Vec<u8>> {
    Ok(bytes.to_vec())
}
#[cfg(target_os = "windows")]
fn crypt(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    if bytes.len() > MAX_BYTES {
        return Err("Account custody size limit.".into());
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let entropy = b"bluefin-native-account-v1";
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: bounded input buffers outlive the OS call. DPAPI uses the current
    // Windows user, with no machine-wide key or prompt. Its output is copied and freed.
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 {
        return Err("Windows protected account storage is unavailable.".into());
    }
    let result = if output.pbData.is_null() || output.cbData as usize > MAX_BYTES {
        Err("Windows returned invalid protected account data.".into())
    } else {
        Ok(unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec())
    };
    if !output.pbData.is_null() {
        if !encrypt {
            unsafe {
                std::ptr::write_bytes(output.pbData, 0, output.cbData as usize);
            }
        }
        unsafe {
            LocalFree(output.pbData.cast());
        }
    }
    result
}
#[cfg(target_os = "windows")]
fn protect(bytes: &[u8]) -> Result<Vec<u8>> {
    crypt(bytes, true)
}
#[cfg(target_os = "windows")]
fn unprotect(bytes: &[u8]) -> Result<Vec<u8>> {
    crypt(bytes, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            Self(
                std::env::temp_dir()
                    .join(format!("bluefin-account-vault-{}", uuid::Uuid::new_v4())),
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn custody_reopens_exact_finish_and_refuses_second_owner() {
        let dir = Fixture::new();
        let mut first = Vault::open_at(dir.0.clone()).unwrap();
        let journal = json!({"finish":{"id":"exact-original","credential":"original-proof"}});
        first.commit(journal.clone()).unwrap();
        assert!(Vault::open_at(dir.0.clone()).is_err());
        drop(first);
        let reopened = Vault::open_at(dir.0.clone()).unwrap();
        assert_eq!(reopened.journal(), &journal);
    }
    #[test]
    fn outside_revision_change_cannot_advance_or_clear_authority() {
        let dir = Fixture::new();
        let mut owner = Vault::open_at(dir.0.clone()).unwrap();
        owner.commit(json!({"finish":"original"})).unwrap();
        let path = dir.0.join("journal-00000000000000000002.bin");
        let bytes = protect(br#"{"version":1,"revision":2,"journal":{"finish":"other"}}"#).unwrap();
        let mut file = options().write(true).create_new(true).open(path).unwrap();
        file.write_all(&bytes).unwrap();
        assert!(owner.commit(Value::Null).is_err());
        assert_eq!(owner.journal()["finish"], "original");
    }
    #[test]
    #[cfg(target_os = "windows")]
    fn windows_durable_move_never_replaces_an_existing_revision() {
        let dir = Fixture::new();
        private_directory(&dir.0).unwrap();
        let pending = dir.0.join("pending.bin");
        let target = dir.0.join("journal-00000000000000000001.bin");
        fs::write(&pending, b"new").unwrap();
        fs::write(&target, b"original").unwrap();
        assert!(commit_file(&pending, &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"original");
        assert_eq!(fs::read(&pending).unwrap(), b"new");
    }
    #[test]
    fn legacy_bearer_journal_cannot_restore_native_account() {
        let dir = Fixture::new();
        let mut owner = Vault::open_at(dir.0.clone()).unwrap();
        owner
            .commit(json!({"AccessToken":"old-bearer","ServerAddress":"https://old-nas.example"}))
            .unwrap();
        drop(owner);
        let saved = Vault::open_at(dir.0.clone()).unwrap();
        let result = mesh_connect::account::call(
            &json!({"operation":"meshNativeInspect","journal":saved.journal()}),
        );
        assert!(result.is_err());
        assert_eq!(
            saved.journal()["AccessToken"],
            "old-bearer",
            "migration refusal must not erase old custody"
        );
    }
    #[test]
    fn partial_record_is_not_a_committed_transition() {
        let dir = Fixture::new();
        let mut owner = Vault::open_at(dir.0.clone()).unwrap();
        owner.commit(json!({"finish":"saved"})).unwrap();
        fs::write(dir.0.join("pending-abandoned.tmp"), b"partial").unwrap();
        drop(owner);
        assert_eq!(
            Vault::open_at(dir.0.clone()).unwrap().journal()["finish"],
            "saved"
        );
    }
    #[test]
    fn installation_key_survives_sign_out_and_process_reopen() {
        let dir = Fixture::new();
        let mut first = Vault::open_at(dir.0.clone()).unwrap();
        let seed = first.installation_seed().unwrap();
        first
            .commit(json!({"deviceSeed":seed.as_str(),"finish":"exact"}))
            .unwrap();
        first.commit(Value::Null).unwrap();
        assert_eq!(*first.installation_seed().unwrap(), *seed);
        drop(first);
        let mut reopened = Vault::open_at(dir.0.clone()).unwrap();
        assert!(reopened.journal().is_null());
        assert_eq!(*reopened.installation_seed().unwrap(), *seed);
    }
    #[test]
    fn an_existing_journal_key_is_adopted_without_replacing_its_request() {
        let dir = Fixture::new();
        let mut owner = Vault::open_at(dir.0.clone()).unwrap();
        let old = json!({"deviceSeed":"4d".repeat(32),"finish":{"id":"unchanged"}});
        owner.commit(old.clone()).unwrap();
        assert_eq!(owner.installation_seed().unwrap().as_str(), "4d".repeat(32));
        assert_eq!(owner.journal(), &old);
    }
    #[test]
    fn a_corrupt_installation_key_never_creates_a_replacement() {
        let dir = Fixture::new();
        let mut owner = Vault::open_at(dir.0.clone()).unwrap();
        let path = dir.0.join("installation.bin");
        let original = protect(br#"{"version":1,"deviceSeed":"invalid"}"#).unwrap();
        let mut file = options().write(true).create_new(true).open(&path).unwrap();
        file.write_all(&original).unwrap();
        file.sync_all().unwrap();
        drop(file);
        assert!(owner.installation_seed().is_err());
        assert_eq!(fs::read(path).unwrap(), original);
    }
}
