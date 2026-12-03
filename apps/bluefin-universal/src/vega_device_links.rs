//! Narrow native Vega adapter. The desktop controller owns the vault,
//! transport, claim transitions and the completion of shutdown.
use crate::{
    desktop_device_links::{Command, Controller, Snapshot, now_ms},
    device_link_journal::{Phase, hex},
    protocol::Result,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mesh_connect::{QrTheme, qr_png};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ffi::{CString, c_char},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    sync::Mutex,
};

// A 32 KiB explicit import needs 43,692 bytes of base64 plus its envelope.
const MAX_INPUT: usize = 64 * 1024;
const VEGA_DATA: &str = "/data";
const VEGA_JOURNAL: &str = "bluefin-device-connect";
static SESSION: Mutex<Session> = Mutex::new(Session {
    controller: None,
    visible: false,
    wanted: false,
    closing: false,
    light: false,
    image: None,
    saved_blob: None,
    retire_presentation: false,
});

#[derive(Clone)]
struct Image {
    code: String,
    expires: u64,
    light: bool,
    png: String,
}

struct Session {
    controller: Option<Controller>,
    visible: bool,
    wanted: bool,
    closing: bool,
    light: bool,
    image: Option<Image>,
    saved_blob: Option<SavedBlob>,
    retire_presentation: bool,
}

#[derive(Clone, Serialize)]
struct SavedBlob {
    hash: String,
    filename: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportBlob {
    filename: String,
    label: String,
}

impl Session {
    fn start(&mut self) -> Result<()> {
        let root = Path::new(VEGA_DATA);
        if !std::fs::symlink_metadata(root).is_ok_and(|metadata| metadata.is_dir()) {
            return Err("Vega private application storage is unavailable.".into());
        }
        self.controller = Some(Controller::start_at(root.join(VEGA_JOURNAL))?);
        Ok(())
    }

    fn apply(&mut self, action: &str, input: &str) -> Result<Value> {
        self.finish_presentation_retirement()?;
        let command = match action {
            "start" if matches!(input, "light" | "dark") => {
                self.wanted = true;
                self.light = input == "light";
                if !self.closing && self.controller.as_ref().is_none_or(Controller::closed) {
                    self.start()?;
                }
                None
            }
            "open" if matches!(input, "light" | "dark") => {
                self.wanted = true;
                self.visible = true;
                self.light = input == "light";
                if !self.closing && self.controller.as_ref().is_none_or(Controller::closed) {
                    self.start()?;
                }
                None
            }
            "close" if input.is_empty() => {
                self.wanted = false;
                self.visible = false;
                self.image = None;
                self.saved_blob = None;
                self.retire_presentation = false;
                self.closing = self.controller.is_some();
                if let Some(owner) = &self.controller {
                    owner.request_shutdown();
                }
                None
            }
            "hide" if input.is_empty() => {
                self.visible = false;
                self.image = None;
                self.saved_blob = None;
                self.retire_presentation = true;
                if let Some(owner) = self.controller.as_ref().filter(|_| !self.closing) {
                    // Only presentation-owned pairing and playback retire.
                    // Outgoing resources and mesh listeners keep their owner.
                    if let Some(output) = owner.snapshot().song_output {
                        output.stop();
                    }
                    owner.cancel_audio();
                }
                None
            }
            "snapshot" if input.is_empty() => None,
            "issue" => {
                let value = if input.is_empty() {
                    None
                } else {
                    let seconds: u64 = input.parse().map_err(|_| "Invalid code duration.")?;
                    Some(seconds.into())
                };
                let lifetime_seconds = mesh_connect::connect_window_seconds(value.as_ref())
                    .map_err(|_| "Choose a connection code duration between 30 seconds and 2 hours.")?;
                Some(Command::Issue { lifetime_seconds })
            }
            "retire" if input.is_empty() => Some(Command::Retire),
            "claim" if !input.is_empty() => Some(Command::Claim(input.to_owned())),
            "resume" if input.is_empty() => Some(Command::Resume),
            "clearExpired" if input.is_empty() => Some(Command::ClearExpired),
            "forget" => Some(Command::Forget(peer_id(input)?)),
            "protocols" => Some(Command::Protocols(
                serde_json::from_str(input).map_err(|_| "Invalid mesh operation.")?,
            )),
            "importBlob" => {
                if !self.visible || self.closing {
                    return Err("Open Connect before importing a file.".into());
                }
                let input: ImportBlob = serde_json::from_str(input)
                    .map_err(|_| "Choose a Bluefin imported file and label.")?;
                let data = read_import(Path::new(VEGA_DATA), &input.filename)?;
                Some(Command::Protocols(crate::mesh_protocols::Command::Import {
                    label: input.label,
                    data: STANDARD.encode(data),
                }))
            }
            "saveBlob" => {
                let hash = peer_id(input)?;
                if !self.visible || self.closing {
                    return Err("Open Connect before saving a received file.".into());
                }
                let received = self
                    .controller
                    .as_ref()
                    .and_then(|owner| owner.snapshot().protocols.received)
                    .filter(|received| received.hash == hex(&hash))
                    .ok_or("Receive and verify this blob before saving it.")?;
                self.saved_blob = Some(save_received(Path::new(VEGA_DATA), &received)?);
                None
            }
            "previewAudio" if !input.is_empty() => Some(Command::PreviewSong(input.to_owned())),
            "playAudio" if input.is_empty() => Some(Command::PlaySong),
            "revokeAudio"
                if input.len() == 32 && input.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                Some(Command::RevokeSong(input.to_owned()))
            }
            "shareAudio" => {
                let (recipient, filename) = input
                    .split_once(':')
                    .ok_or("Choose a linked device and file.")?;
                let recipient = peer_id(recipient)?;
                let peer = self
                    .controller
                    .as_ref()
                    .and_then(|owner| {
                        owner
                            .snapshot()
                            .peers
                            .into_iter()
                            .find(|peer| peer.endpoint_id == recipient)
                    })
                    .ok_or("Choose a directly linked recipient.")?;
                Some(Command::ShareSong {
                    path: imported_wav(filename)?,
                    peer,
                })
            }
            "stopAudio" if input.is_empty() => {
                if let Some(owner) = self
                    .controller
                    .as_ref()
                    .filter(|_| self.visible && !self.closing)
                {
                    if let Some(output) = owner.snapshot().song_output {
                        output.stop();
                    }
                    owner.send(Command::StopSong)?;
                }
                None
            }
            _ => return Err("Invalid standalone Connect operation.".into()),
        };
        if self.closing && self.controller.as_ref().is_none_or(Controller::closed) {
            self.controller = None;
            self.closing = false;
            if self.wanted {
                self.start()?;
            }
        }
        self.finish_presentation_retirement()?;
        if let Some(command) = command {
            if !self.visible || self.closing {
                return Err("Wait for the previous Connect session to close.".into());
            }
            self.controller
                .as_ref()
                .ok_or("Open Connect before using a device code.")?
                .send(command)?;
        }
        self.snapshot()
    }

    fn finish_presentation_retirement(&mut self) -> Result<()> {
        if self.retire_presentation && !self.closing {
            if let Some(owner) = self
                .controller
                .as_ref()
                .filter(|owner| !owner.snapshot().busy)
            {
                owner.send(Command::Retire)?;
                self.retire_presentation = false;
            }
        }
        Ok(())
    }

    fn snapshot(&mut self) -> Result<Value> {
        if !self.visible || self.closing {
            return Ok(public_view(&Snapshot::default(), None, self.closing));
        }
        let mut state = self
            .controller
            .as_ref()
            .map(Controller::snapshot)
            .unwrap_or_default();
        let rendered = state
            .invitation
            .as_ref()
            .filter(|value| now_ms().is_ok_and(|now| value.expires_at_unix_ms > now))
            .map(|invitation| {
                let code = invitation
                    .to_code()
                    .map_err(|_| "The device code is unavailable.")?;
                if let Some(image) = &self.image {
                    if image.code == code && image.light == self.light {
                        return Ok(image.clone());
                    }
                }
                let theme = if self.light {
                    QrTheme::bluefin_light()
                } else {
                    QrTheme::bluefin_dark()
                };
                let png = qr_png(invitation, &theme)
                    .map_err(|_| "The device QR could not be rendered.")?;
                Ok::<_, &str>(Image {
                    code,
                    expires: invitation.expires_at_unix_ms,
                    light: self.light,
                    png: STANDARD.encode(png),
                })
            })
            .transpose();
        match rendered {
            Ok(image) => self.image = image,
            Err(error) => {
                self.image = None;
                state.error = error.into();
            }
        }
        let mut view = public_view(&state, self.image.as_ref(), false);
        view["savedBlob"] = self
            .saved_blob
            .as_ref()
            .filter(|saved| {
                state
                    .protocols
                    .received
                    .as_ref()
                    .is_some_and(|received| received.hash == saved.hash)
            })
            .map(|saved| json!(saved))
            .unwrap_or(Value::Null);
        Ok(view)
    }
}

fn import_name(value: &str) -> Result<&str> {
    let suffix = value
        .strip_prefix("bluefin-import-")
        .filter(|name| (1..=100).contains(&name.len()))
        .filter(|name| name.as_bytes()[0].is_ascii_alphanumeric())
        .filter(|name| {
            name.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        })
        .filter(|name| !name.contains(".."))
        .ok_or("Use an imported bluefin-import-* file from this TV's Bluefin storage.")?;
    debug_assert!(!suffix.is_empty());
    Ok(value)
}

fn read_import(root: &Path, filename: &str) -> Result<Vec<u8>> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.join(import_name(filename)?))
        .map_err(|_| "The imported file is unavailable.")?;
    let metadata = file
        .metadata()
        .map_err(|_| "The imported file is unavailable.")?;
    if !metadata.is_file()
        || metadata.len() == 0
        || metadata.len() > crate::mesh_protocols::MAX_IMPORT_BYTES as u64
    {
        return Err("Choose a regular imported file from 1 to 32,768 bytes.".into());
    }
    let mut data = Vec::new();
    file.take(crate::mesh_protocols::MAX_IMPORT_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "The imported file could not be read.")?;
    if data.is_empty() || data.len() > crate::mesh_protocols::MAX_IMPORT_BYTES {
        return Err("The imported file exceeds the 32 KiB limit.".into());
    }
    Ok(data)
}

fn save_received(root: &Path, received: &crate::mesh_protocols::Received) -> Result<SavedBlob> {
    peer_id(&received.hash)?;
    if received.bytes > 4 * 1024 * 1024 || received.data.len() > (4 * 1024 * 1024 + 2) / 3 * 4 {
        return Err("The received file exceeds the mesh limit.".into());
    }
    let bytes = STANDARD
        .decode(&received.data)
        .map_err(|_| "Invalid received file.")?;
    // This descriptor is obtained only from the native manager's already
    // verified result, never accepted from the caller as an import argument.
    if bytes.len() != received.bytes {
        return Err("The received file no longer matches its verified length.".into());
    }
    let filename = format!("bluefin-received-{}.bin", received.hash);
    let path = root.join(&filename);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|_| "The received file could not be saved, or is already present.")?;
    if file
        .write_all(&bytes)
        .and_then(|()| file.sync_all())
        .is_err()
    {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err("The received file could not be saved.".into());
    }
    Ok(SavedBlob {
        hash: received.hash.clone(),
        filename,
    })
}

fn imported_wav(value: &str) -> Result<std::path::PathBuf> {
    let stem = value
        .strip_prefix("bluefin-import-")
        .and_then(|name| name.strip_suffix(".wav"))
        .filter(|stem| (1..=80).contains(&stem.len()))
        .filter(|stem| {
            stem.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
        .ok_or("Use the exact filename of an imported bluefin-import-*.wav file.")?;
    Ok(Path::new(VEGA_DATA).join(format!("bluefin-import-{stem}.wav")))
}

fn peer_id(input: &str) -> Result<[u8; 32]> {
    if input.len() != 64
        || !input
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("Invalid linked device fingerprint.".into());
    }
    let mut id = [0; 32];
    for (index, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&input[index * 2..index * 2 + 2], 16)
            .map_err(|_| "Invalid linked device fingerprint.")?;
    }
    Ok(id)
}

fn public_view(state: &Snapshot, image: Option<&Image>, closing: bool) -> Value {
    let invitation = image.map(|image| {
        json!({
            "code": image.code, "expires": image.expires, "png": image.png,
            "appearance": if image.light { "light" } else { "dark" },
        })
    });
    let claim = state.pending.map(|(phase, expires)| {
        let phase = match phase {
            Phase::Preparing => "prepare",
            Phase::Confirming => "confirm",
            Phase::Acknowledging => "acknowledge",
        };
        json!({ "phase": phase, "expires": expires })
    });
    json!({
        "ready": state.loaded,
        "busy": state.busy || closing,
        "issuer": state.waiting_for_receipt || state.invitation.is_some(),
        "peers": state.peers.iter().map(|peer| hex(&peer.endpoint_id)).collect::<Vec<_>>(),
        "invitation": invitation,
        "claim": claim,
        "receivedAudio": state.song_preview.as_ref().map(|(item, _)| json!({"title": item.title})),
        "sharedAudio": state.shared_songs.iter().map(|song| json!({
            "id": song.id, "title": song.item.title, "code": song.code, "expires": song.expires,
            "recipient": hex(&song.recipient.endpoint_id)
        })).collect::<Vec<_>>(),
        "audioOutput": state.song_output.as_ref().filter(|output| output.active()).map(|output| json!({
            "id": output.id(), "title": output.item.title, "url": output.url
        })),
        "protocols": state.protocols,
        "savedBlob": null,
        "message": if closing { "Finishing Connect shutdown." } else { &state.error },
    })
}

unsafe fn input<'a>(pointer: *const u8, length: usize, limit: usize) -> Result<&'a str> {
    if length > limit || (length != 0 && pointer.is_null()) {
        return Err("Invalid standalone Connect input size.".into());
    }
    if length == 0 {
        return Ok("");
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(pointer, length) })
        .map_err(|_| "Invalid standalone Connect text.".into())
}

/// # Safety
/// Each nonempty input must be readable for its specified byte length. Each
/// returned pointer must be freed exactly once with bluefin_vega_connect_free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bluefin_vega_connect_call(
    action: *const u8,
    action_length: usize,
    text: *const u8,
    text_length: usize,
) -> *mut c_char {
    let result = std::panic::catch_unwind(|| -> Result<Value> {
        let action = unsafe { input(action, action_length, 32) }?;
        let limit = if matches!(action, "protocols" | "account") {
            MAX_INPUT
        } else {
            crate::peer_audio::MAX_CODE
        };
        let text = unsafe { input(text, text_length, limit) }?;
        if matches!(action, "account" | "accountPoll" | "accountCancel") {
            return crate::vega_account::dispatch(action, text);
        }
        SESSION
            .lock()
            .map_err(|_| "Bluefin Connect state is unavailable.")?
            .apply(action, text)
    })
    .unwrap_or_else(|_| Err("Bluefin Connect could not finish this request.".into()));
    let reply = match result {
        Ok(value) => json!({"ok": true, "value": value}),
        Err(error) => json!({"ok": false, "error": error}),
    };
    CString::new(reply.to_string())
        .unwrap_or_default()
        .into_raw()
}

/// # Safety
/// The pointer must be null or an unfreed pointer from bluefin_vega_connect_call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bluefin_vega_connect_free(pointer: *mut c_char) {
    if !pointer.is_null() {
        drop(unsafe { CString::from_raw(pointer) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mesh_connect::device_link::Peer;

    #[test]
    fn only_an_explicit_owned_import_name_is_admitted() {
        assert_eq!(
            imported_wav("bluefin-import-Song_123.wav").unwrap(),
            Path::new("/data/bluefin-import-Song_123.wav")
        );
        for invalid in [
            "../bluefin-import-Song.wav",
            "bluefin-import-../x.wav",
            "bluefin-import-.wav",
            "song.wav",
        ] {
            assert!(imported_wav(invalid).is_err());
        }
    }

    #[test]
    fn public_vega_snapshot_has_only_peer_fingerprints_and_resumable_claim_state() {
        let state = Snapshot {
            loaded: true,
            peers: vec![Peer {
                endpoint_id: [1; 32],
                certificate_sha256: [9; 32],
            }],
            pending: Some((Phase::Acknowledging, 6000)),
            ..Snapshot::default()
        };
        assert_eq!(
            public_view(&state, None, false),
            json!({
                "ready":true, "busy":false, "issuer":false, "peers":["01".repeat(32)],
                "invitation":null, "claim":{"phase":"acknowledge","expires":6000}, "message":"",
                "receivedAudio":null, "sharedAudio":[], "audioOutput":null,
                "protocols": crate::mesh_protocols::View::default(), "savedBlob":null,
            })
        );
    }

    #[test]
    fn mesh_imports_and_exports_stay_in_owned_storage_with_bounded_files() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root =
            std::env::temp_dir().join(format!("bluefin-vega-blobs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let filename = "bluefin-import-notice.txt";
        std::fs::write(root.join(filename), b"A locally imported notice").unwrap();
        assert_eq!(
            read_import(&root, filename).unwrap(),
            b"A locally imported notice"
        );
        assert!(read_import(&root, "../bluefin-import-notice.txt").is_err());
        assert!(read_import(&root, "bluefin-import-../notice.txt").is_err());
        symlink(root.join(filename), root.join("bluefin-import-link.txt")).unwrap();
        assert!(read_import(&root, "bluefin-import-link.txt").is_err());
        std::fs::write(root.join("bluefin-import-large.bin"), vec![0; 32769]).unwrap();
        assert!(read_import(&root, "bluefin-import-large.bin").is_err());
        let received = crate::mesh_protocols::Received {
            hash: "01".repeat(32),
            sender: "02".repeat(32),
            data: STANDARD.encode(b"verified"),
            bytes: 8,
        };
        let saved = save_received(&root, &received).unwrap();
        assert_eq!(
            std::fs::read(root.join(&saved.filename)).unwrap(),
            b"verified"
        );
        assert_eq!(
            std::fs::metadata(root.join(&saved.filename))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert!(
            save_received(&root, &received).is_err(),
            "exports never overwrite an existing file"
        );
        let empty = crate::mesh_protocols::Received {
            hash: "03".repeat(32),
            data: String::new(),
            bytes: 0,
            ..received
        };
        assert_eq!(
            std::fs::metadata(root.join(save_received(&root, &empty).unwrap().filename))
                .unwrap()
                .len(),
            0
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn hiding_the_view_keeps_the_installation_owner_until_app_shutdown() {
        use crate::desktop_device_vault::Vault;
        use std::time::Duration;
        let root =
            std::env::temp_dir().join(format!("bluefin-vega-lifecycle-{}", uuid::Uuid::new_v4()));
        let owner = Controller::start_at(root.clone()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !owner.snapshot().loaded {
                assert!(!owner.closed());
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let mut session = Session {
            controller: Some(owner),
            wanted: true,
            visible: true,
            closing: false,
            light: false,
            image: None,
            saved_blob: None,
            retire_presentation: false,
        };
        assert_eq!(session.apply("hide", "").unwrap()["ready"], false);
        assert!(!session.closing);
        assert!(!session.controller.as_ref().unwrap().closed());
        assert!(Vault::open_at(root.clone()).is_err());
        assert_eq!(session.apply("open", "light").unwrap()["ready"], true);
        session.apply("close", "").unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !session.controller.as_ref().unwrap().closed() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(Vault::open_at(root.clone()).is_ok());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn controller_keeps_explicit_vault_exclusive_until_shutdown_completes() {
        use crate::desktop_device_vault::Vault;
        use std::{path::PathBuf, time::Duration};

        struct Fixture(PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let fixture = Fixture(
            std::env::temp_dir().join(format!("bluefin-vega-vault-{}", uuid::Uuid::new_v4())),
        );
        let owner = Controller::start_at(fixture.0.clone()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !owner.snapshot().loaded {
                assert!(!owner.closed(), "owner failed to open");
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(Vault::open_at(fixture.0.clone()).is_err());

        owner.request_shutdown();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !owner.closed() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(Vault::open_at(fixture.0.clone()).is_ok());
    }

    #[test]
    fn detached_vega_caller_cannot_override_vault_relay_identity_or_account() {
        let mut session = Session {
            controller: None,
            visible: false,
            wanted: false,
            closing: false,
            light: false,
            image: None,
            saved_blob: None,
            retire_presentation: false,
        };
        assert!(session.apply("open", "/tmp/not-a-vault").is_err());
        assert!(session.apply("meshIdentityCreate", "anything").is_err());
        assert!(
            session
                .apply("snapshot", "{\"relayAllowlist\":[]}")
                .is_err()
        );
        assert!(session.apply("forget", "../device").is_err());
        assert!(session.apply("issue", "").is_err());
        for command in [
            r#"{"action":"refresh","deviceSeed":"secret"}"#,
            r#"{"action":"pause","relayAllowlist":[]}"#,
            r#"{"action":"import","label":"file","path":"/etc/passwd"}"#,
            r#"{"action":"receive","code":"BFB1-any","accessToken":"secret"}"#,
        ] {
            assert_eq!(
                session.apply("protocols", command).unwrap_err(),
                "Invalid mesh operation."
            );
        }
        let missing = std::ptr::null();
        assert!(unsafe { input(missing, 1, MAX_INPUT) }.is_err());
        assert!(unsafe { input(missing, MAX_INPUT + 1, MAX_INPUT) }.is_err());
        assert!(!session.visible);
    }
}
