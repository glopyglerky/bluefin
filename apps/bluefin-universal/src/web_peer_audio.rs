//! Independent browser grants for explicitly imported audio and saved peers.
use crate::{
    device_link_journal::{Profile, hex},
    peer_audio::{self, AudioHasher, HASH_CHUNK, Offer, STREAM_CHUNK},
    protocol::Result,
};
use futures_util::lock::Mutex;
use mesh_connect::{
    browser::{
        CancelHandle, DeviceIdentity, RelayPolicy, now_ms,
        peer_media::{PeerMediaHost, PeerMediaReader, Recipient},
    },
    device_link::Peer,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    time::Duration,
};
use wasm_bindgen::{JsCast, prelude::*};

#[wasm_bindgen(module = "/device-peer-media-platform.js")]
extern "C" {
    #[wasm_bindgen(catch,js_name=openOwnedPeerFile)]
    async fn open_file(file: JsValue) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(catch,js_name=readOwnedPeerFile)]
    async fn read_file(
        handle: &str,
        offset: f64,
        count: usize,
    ) -> std::result::Result<js_sys::Uint8Array, JsValue>;
    #[wasm_bindgen(js_name=closeOwnedPeerFile)]
    fn close_file(handle: &str);
    #[wasm_bindgen(js_name=cancelOwnedPeerImport)]
    fn cancel_file_import();
    #[wasm_bindgen(js_name=setPeerMediaHandler)]
    fn set_handler(handler: &js_sys::Function);
}
thread_local! {
    static REVISION:Cell<u64>=const{Cell::new(0)};
    static READER:RefCell<Option<Rc<Received>>>=const{RefCell::new(None)};
    static INSTALLED:Cell<bool>=const{Cell::new(false)};
}
fn current(revision: u64) -> Result<()> {
    crate::web_device_links::ensure_current()?;
    if REVISION.with(Cell::get) != revision {
        return Err("The shared song selection changed.".into());
    }
    Ok(())
}
pub fn cancel_pending() {
    REVISION.with(|value| value.set(value.get().wrapping_add(1)));
    cancel_file_import();
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRecord {
    handle: String,
    name: String,
    bytes: u64,
}
struct OwnedFile {
    handle: String,
}
impl Drop for OwnedFile {
    fn drop(&mut self) {
        close_file(&self.handle);
    }
}
struct Hosted {
    host: PeerMediaHost,
    _file: OwnedFile,
    offer: Offer,
    id: String,
    recipient: Peer,
    expires: u64,
}
struct Received {
    handle: String,
    offer: Offer,
    closed: Cell<bool>,
    active: Cell<usize>,
    cancel: CancelHandle,
    reader: Mutex<Option<PeerMediaReader>>,
}
impl Received {
    async fn close(&self) {
        self.closed.set(true);
        self.cancel.cancel();
        if let Some(reader) = self.reader.lock().await.take() {
            reader.close().await;
        }
    }
}
impl Drop for Received {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
#[derive(Default)]
pub(crate) struct Resources {
    hosts: BTreeMap<String, Hosted>,
    reader: Option<Rc<Received>>,
}
impl Resources {
    pub async fn reconcile(&mut self) {
        let expired: Vec<_> = self
            .hosts
            .iter()
            .filter(|(_, value)| !value.host.is_active())
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            if let Some(value) = self.hosts.remove(&id) {
                value.host.revoke().await;
            }
        }
    }
    pub fn view(&self) -> Result<Value> {
        let shared: Vec<_> = self.hosts.values().map(|value| {
            Ok(json!({"id":value.id,"recipient":hex(&value.recipient.endpoint_id),
                "item":value.offer.item,"code":value.offer.code()?,"expiresAtUnixMs":value.expires}))
        }).collect::<Result<_>>()?;
        Ok(
            json!({"shared":shared,"playing":self.reader.as_ref().map(|value|json!({
                "handle":value.handle,"issuer":hex(&value.offer.peer().endpoint_id),"item":value.offer.item
            }))}),
        )
    }
    pub fn preview(&self, profile: &Profile, code: &str) -> Result<Value> {
        let offer = Offer::decode(code)?;
        offer.require_linked(&profile.peers)?;
        Ok(json!({"item":offer.item,"issuer":hex(&offer.peer().endpoint_id)}))
    }
    pub async fn share(
        &mut self,
        profile: &Profile,
        relays: Vec<String>,
        peer_id: &str,
        file: JsValue,
    ) -> Result<()> {
        if self.hosts.len() >= 64 {
            return Err("Stop an existing share before creating another.".into());
        }
        let peer = *profile
            .peers
            .iter()
            .find(|peer| hex(&peer.endpoint_id) == peer_id)
            .ok_or("Choose an already linked recipient.")?;
        cancel_pending();
        let revision = REVISION.with(Cell::get);
        let raw = open_file(file)
            .await
            .map_err(|_| "Choose playable, unprotected local audio.")?
            .as_string()
            .ok_or("Invalid selected file.")?;
        if raw.len() > 8192 {
            return Err("Selected file metadata limit.".into());
        }
        let record: FileRecord =
            serde_json::from_str(&raw).map_err(|_| "Invalid selected file.")?;
        let owned = OwnedFile {
            handle: record.handle,
        };
        if owned.handle.len() != 32 || !owned.handle.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid selected file handle.".into());
        }
        current(revision)?;
        let prefix = read_file(&owned.handle, 0.0, record.bytes.min(64) as usize)
            .await
            .map_err(|_| "The selected audio could not be read.")?
            .to_vec();
        let mut hasher = AudioHasher::new(
            &record.name,
            record.bytes,
            &prefix,
            now_ms().map_err(|_| "Clock unavailable.")?,
        )?;
        let mut offset = 0;
        while offset < record.bytes {
            current(revision)?;
            let count = (record.bytes - offset).min(HASH_CHUNK as u64) as usize;
            let bytes = read_file(&owned.handle, offset as f64, count)
                .await
                .map_err(|_| "The selected audio changed or could not be read.")?
                .to_vec();
            current(revision)?;
            hasher.update(&bytes)?;
            offset += bytes.len() as u64;
        }
        let item = hasher.finish()?;
        let mut resource = [0_u8; 32];
        for (index, pair) in item.id.as_bytes().chunks_exact(2).enumerate() {
            resource[index] = u8::from_str_radix(
                std::str::from_utf8(pair).map_err(|_| "Invalid file fingerprint.")?,
                16,
            )
            .map_err(|_| "Invalid file fingerprint.")?;
        }
        current(revision)?;
        let identity =
            DeviceIdentity::from_seed(profile.seed).map_err(|_| "Device identity unavailable.")?;
        let handle = owned.handle.clone();
        let expires = now_ms()
            .map_err(|_| "Clock unavailable.")?
            .saturating_add(600_000);
        let host = PeerMediaHost::start(
            &identity,
            relays,
            Recipient::from_linked_peer(peer).map_err(|_| "Invalid linked peer.")?,
            resource,
            Duration::from_secs(600),
            move |offset, count| {
                let handle = handle.clone();
                async move {
                    read_file(&handle, offset as f64, count)
                        .await
                        .map(|bytes| bytes.to_vec())
                        .map_err(|_| std::io::Error::other("Selected file unavailable"))
                }
            },
        )
        .await
        .map_err(
            |_| "The shared song listener could not start. Check the approved relay connection.",
        )?;
        if let Err(error) = current(revision) {
            host.revoke().await;
            return Err(error);
        }
        let offer = Offer {
            share: host.share().clone(),
            item,
        };
        if let Err(error) = offer.validate() {
            host.revoke().await;
            return Err(error);
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        self.hosts.insert(
            id.clone(),
            Hosted {
                host,
                _file: owned,
                offer,
                id,
                recipient: peer,
                expires,
            },
        );
        Ok(())
    }
    pub async fn open(
        &mut self,
        profile: &Profile,
        relays: Vec<String>,
        code: &str,
    ) -> Result<Value> {
        if self.reader.is_some() {
            return Err("Stop the current playback before playing another song.".into());
        }
        let offer = Offer::decode(code)?;
        offer.require_linked(&profile.peers)?;
        cancel_pending();
        let revision = REVISION.with(Cell::get);
        current(revision)?;
        let identity =
            DeviceIdentity::from_seed(profile.seed).map_err(|_| "Device identity unavailable.")?;
        let policy =
            RelayPolicy::allowlist(relays).map_err(|_| "Approved relay policy unavailable.")?;
        let reader=PeerMediaReader::connect(&identity,policy,&offer.share).await
            .map_err(|_|"This song grant is unavailable. Ask its owner to keep Bluefin open or share it again.")?;
        if let Err(error) = current(revision) {
            reader.close().await;
            return Err(error);
        }
        let handle = format!(
            "bluefin-peer-v1:{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let received = Rc::new(Received {
            handle: handle.clone(),
            cancel: reader.cancel_handle(),
            offer,
            closed: Cell::new(false),
            active: Cell::new(0),
            reader: Mutex::new(Some(reader)),
        });
        let response = json!({"handle":handle,"item":received.offer.item,"issuer":hex(&received.offer.peer().endpoint_id)});
        READER.with(|value| *value.borrow_mut() = Some(received.clone()));
        self.reader = Some(received);
        install();
        Ok(response)
    }
    pub async fn close(&mut self, handle: &str) -> Result<()> {
        if self
            .reader
            .as_ref()
            .is_none_or(|value| value.handle != handle)
        {
            return Ok(());
        }
        let reader = self.reader.take().ok_or("Shared song changed.")?;
        READER.with(|value| {
            let matches = value.borrow().as_ref().is_some_and(|v| v.handle == handle);
            if matches {
                value.borrow_mut().take();
            }
        });
        reader.close().await;
        Ok(())
    }
    pub async fn revoke(&mut self, id: &str) -> Result<()> {
        if let Some(value) = self.hosts.remove(id) {
            value.host.revoke().await;
        }
        Ok(())
    }
    pub async fn forget(&mut self, peer_id: &str) -> Result<()> {
        let grants: Vec<_> = self
            .hosts
            .iter()
            .filter(|(_, value)| hex(&value.recipient.endpoint_id) == peer_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in grants {
            if let Some(value) = self.hosts.remove(&id) {
                value.host.revoke().await;
            }
        }
        if let Some(handle) = self
            .reader
            .as_ref()
            .filter(|value| hex(&value.offer.peer().endpoint_id) == peer_id)
            .map(|value| value.handle.clone())
        {
            self.close(&handle).await?;
        }
        Ok(())
    }
    pub async fn retire(&mut self) {
        cancel_pending();
        for (_, value) in std::mem::take(&mut self.hosts) {
            value.host.revoke().await;
        }
        if let Some(handle) = self.reader.as_ref().map(|value| value.handle.clone()) {
            let _ = self.close(&handle).await;
        }
    }
}

#[wasm_bindgen]
pub struct PeerAudioStream {
    inner: Rc<Stream>,
}
struct Stream {
    session: Rc<Received>,
    span: peer_audio::Span,
    offset: Cell<u64>,
    closed: Cell<bool>,
    reading: Cell<bool>,
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.session
            .active
            .set(self.session.active.get().saturating_sub(1));
    }
}
#[wasm_bindgen]
impl PeerAudioStream {
    pub fn head(&self) -> String {
        json!({"status":self.inner.span.status,"headers":self.inner.span.headers}).to_string()
    }
    pub fn cancel(&self) {
        self.inner.closed.set(true);
    }
    pub async fn next(&self) -> std::result::Result<JsValue, JsValue> {
        let stream = self.inner.clone();
        if stream.closed.get() || stream.session.closed.get() {
            return Err(JsValue::from_str("Shared song stopped."));
        }
        if stream.span.head || stream.offset.get() >= stream.span.end {
            return Ok(JsValue::NULL);
        }
        if stream.reading.replace(true) {
            return Err(JsValue::from_str("A shared song read is already pending."));
        }
        let result = async {
            let mut reader = stream.session.reader.lock().await;
            if stream.closed.get() || stream.session.closed.get() {
                return Err("Shared song stopped.");
            }
            let offset = stream.offset.get();
            let count = (stream.span.end - offset).min(STREAM_CHUNK as u64) as usize;
            let bytes = reader
                .as_mut()
                .ok_or("Shared song stopped.")?
                .read(offset, count)
                .await
                .map_err(|_| "The song owner stopped sharing or disconnected.")?;
            if stream.closed.get() || stream.session.closed.get() {
                return Err("Shared song stopped.");
            }
            if bytes.len() != count {
                return Err("The shared song ended before its verified length.");
            }
            stream.offset.set(offset + bytes.len() as u64);
            Ok(js_sys::Uint8Array::from(bytes.as_slice()).into())
        }
        .await;
        stream.reading.set(false);
        match result {
            Ok(value) => Ok(value),
            Err(error) => {
                stream.closed.set(true);
                Err(JsValue::from_str(error))
            }
        }
    }
}
pub(crate) fn open_stream(handle: &str, method: &str, raw_range: &str) -> Result<PeerAudioStream> {
    crate::web_device_links::ensure_current()?;
    let session = READER
        .with(|value| {
            value
                .borrow()
                .as_ref()
                .filter(|value| value.handle == handle)
                .cloned()
        })
        .ok_or("Shared song stopped.")?;
    if session.closed.get() || session.active.get() >= 4 {
        return Err("Shared song read limit.".into());
    }
    let span = peer_audio::range(
        method,
        raw_range,
        session.offer.item.byte_length,
        session.offer.item.format,
    )?;
    session.active.set(session.active.get() + 1);
    Ok(PeerAudioStream {
        inner: Rc::new(Stream {
            offset: Cell::new(span.first),
            span,
            session,
            closed: Cell::new(false),
            reading: Cell::new(false),
        }),
    })
}
fn install() {
    if INSTALLED.with(|value| value.replace(true)) {
        return;
    }
    let callback = Closure::<dyn Fn(String, String, String) -> js_sys::Promise>::new(
        |handle: String, method: String, range: String| {
            wasm_bindgen_futures::future_to_promise(async move {
                open_stream(&handle, &method, &range)
                    .map(JsValue::from)
                    .map_err(|error| JsValue::from_str(&error))
            })
        },
    );
    set_handler(callback.as_ref().unchecked_ref());
    callback.forget();
}
