//! Explicit native peer audio: private imported bytes and bounded loopback ranges.
use crate::{
    device_link_journal::Profile,
    peer_audio::{self, AudioHasher, HASH_CHUNK, Offer, STREAM_CHUNK},
    protocol::Result,
};
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{Request, Response, StatusCode},
    routing::any,
};
use bluefin_contract::owned_library::{MAX_AUDIO_BYTES, OwnedTrack};
use mesh_connect::{
    device_link::Peer,
    native::{
        DeviceIdentity, RelayPolicy,
        peer_media::{PeerMediaHost, PeerMediaReader, Recipient},
    },
};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, watch};
const IDLE: Duration = Duration::from_secs(10);
const MAX_SHARED_SONGS: usize = 64;

struct Imported {
    file: Mutex<Option<File>>,
    path: PathBuf,
    item: OwnedTrack,
}
impl Imported {
    fn read(&self, offset: u64, buffer: &mut [u8]) -> std::io::Result<usize> {
        let mut file = self
            .file
            .lock()
            .map_err(|_| std::io::Error::other("Audio custody unavailable"))?;
        let file = file
            .as_mut()
            .ok_or_else(|| std::io::Error::other("Audio retired"))?;
        if file.metadata()?.len() != self.item.byte_length || offset >= self.item.byte_length {
            return Err(std::io::Error::other("Audio changed"));
        }
        file.seek(SeekFrom::Start(offset))?;
        file.read(buffer)
    }
}
fn remove_owned_copy(path: &Path, file: File) -> std::io::Result<()> {
    let opened = file.metadata()?;
    let named = fs::symlink_metadata(path)?;
    if !opened.is_file() || !named.is_file() || named.file_type().is_symlink() {
        return Err(std::io::Error::other("Private audio copy identity changed"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if opened.dev() != named.dev()
            || opened.ino() != named.ino()
            || opened.nlink() != 1
            || opened.permissions().mode() & 0o077 != 0
        {
            return Err(std::io::Error::other("Private audio copy identity changed"));
        }
    }
    drop(file);
    fs::remove_file(path)
}
impl Drop for Imported {
    fn drop(&mut self) {
        if let Ok(file) = self.file.get_mut() {
            if let Some(file) = file.take() {
                let _ = remove_owned_copy(&self.path, file);
            }
        }
    }
}
/// Called only while the installation's exclusive vault lease is held and no
/// current audio resource is active. Recover bounded, exact app-created imports
/// left by an interrupted process; unknown names or filesystem links are retained.
pub(crate) fn recover_imports(directory: &Path) -> Result<()> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(directory).map_err(|_| "Private audio custody is unavailable.")? {
        let entry = entry.map_err(|_| "Private audio custody is unavailable.")?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(id) = name
            .strip_prefix("selected-audio-")
            .and_then(|v| v.strip_suffix(".tmp"))
        else {
            continue;
        };
        let Ok(id) = uuid::Uuid::parse_str(id) else {
            continue;
        };
        if name != format!("selected-audio-{id}.tmp") {
            continue;
        }
        paths.push(entry.path());
        if paths.len() > 8 {
            return Err(
                "Too many unfinished private audio imports. Existing copies were retained.".into(),
            );
        }
    }
    for path in paths {
        let named = fs::symlink_metadata(&path).map_err(|_| "Private audio import changed.")?;
        if !named.is_file() || named.file_type().is_symlink() || named.len() > MAX_AUDIO_BYTES {
            return Err("An unfinished audio import changed. It was retained.".into());
        }
        let file =
            File::open(&path).map_err(|_| "An unfinished audio import could not be opened.")?;
        remove_owned_copy(&path, file)
            .map_err(|_| "An unfinished audio import changed. It was retained.")?;
    }
    Ok(())
}
fn copy_selected(
    source: &Path,
    directory: &Path,
    cancel: &AtomicBool,
    limit: u64,
) -> Result<Arc<Imported>> {
    if !source.is_absolute() || source.starts_with(directory) {
        return Err("Choose an independently selected local audio file.".into());
    }
    let named = fs::symlink_metadata(source).map_err(|_| "The selected audio is unavailable.")?;
    if !named.is_file() || named.file_type().is_symlink() || named.len() == 0 || named.len() > limit
    {
        return Err("The selected audio is not a regular file within the size limit.".into());
    }
    let mut input = File::open(source).map_err(|_| "The selected audio could not be opened.")?;
    let opened = input
        .metadata()
        .map_err(|_| "The selected audio is unavailable.")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if named.dev() != opened.dev() || named.ino() != opened.ino() {
            return Err("The selected audio changed.".into());
        }
    }
    if !opened.is_file() || opened.len() != named.len() {
        return Err("The selected audio changed.".into());
    }
    let name = source
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("Choose an audio filename with valid text.")?;
    let mut prefix = [0; 64];
    let n = input
        .read(&mut prefix)
        .map_err(|_| "The selected audio could not be read.")?;
    let mut hasher = AudioHasher::new(
        name,
        opened.len(),
        &prefix[..n],
        crate::desktop_device_links::now_ms()?,
    )?;
    input
        .seek(SeekFrom::Start(0))
        .map_err(|_| "The selected audio could not be read.")?;
    let path = directory.join(format!("selected-audio-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options
        .open(&path)
        .map_err(|_| "The private audio copy could not be created.")?;
    let outcome = (|| -> Result<OwnedTrack> {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut buffer = vec![0; HASH_CHUNK];
        loop {
            if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
                return Err("Audio preparation was canceled or timed out.".into());
            }
            let n = input
                .read(&mut buffer)
                .map_err(|_| "The selected audio could not be read.")?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n])?;
            output
                .write_all(&buffer[..n])
                .map_err(|_| "The private audio copy could not be written.")?;
        }
        output
            .sync_all()
            .map_err(|_| "The private audio copy could not be saved.")?;
        hasher.finish()
    })();
    match outcome {
        Ok(item) => Ok(Arc::new(Imported {
            file: Mutex::new(Some(output)),
            path,
            item,
        })),
        Err(error) => {
            let _ = remove_owned_copy(&path, output);
            Err(error)
        }
    }
}

const MAX_STAGED_PCM: u64 = 64 * 1024 * 1024;

fn valid_staged_pcm(header: &[u8; 44], length: u64) -> bool {
    let u16_at = |offset| u16::from_le_bytes([header[offset], header[offset + 1]]);
    let u32_at = |offset| {
        u32::from_le_bytes([
            header[offset],
            header[offset + 1],
            header[offset + 2],
            header[offset + 3],
        ])
    };
    let channels = u16_at(22);
    let rate = u32_at(24);
    let frame = u16_at(32);
    let data = u32_at(40);
    (45..=MAX_STAGED_PCM).contains(&length)
        && &header[0..4] == b"RIFF"
        && u64::from(u32_at(4)) + 8 == length
        && &header[8..16] == b"WAVEfmt "
        && u32_at(16) == 16
        && u16_at(20) == 1
        && matches!(channels, 1 | 2)
        && matches!(rate, 44_100 | 48_000)
        && frame == channels * 2
        && u32_at(28) == rate * u32::from(frame)
        && u16_at(34) == 16
        && &header[36..40] == b"data"
        && u64::from(data) + 44 == length
        && data.is_multiple_of(u32::from(frame))
}

enum Input {
    Local(Arc<Imported>),
    Peer(tokio::sync::Mutex<Option<PeerMediaReader>>),
}
async fn retire_input(input: &Input) {
    if let Input::Peer(factory) = input {
        if let Some(reader) = factory.lock().await.take() {
            reader.close().await;
        }
    }
}
struct Scope {
    input: Input,
    item: OwnedTrack,
    host: String,
    path: String,
    stop: watch::Sender<bool>,
    slots: Arc<Semaphore>,
    active: AtomicUsize,
}
/// A capability created only after an exact saved peer and grant are admitted.
/// It exposes an opaque loopback URL to the native decoder, never peer keys.
pub struct Output {
    pub(crate) url: String,
    pub(crate) item: OwnedTrack,
    pub(crate) issuer: Option<Peer>,
    id: String,
    stop: watch::Sender<bool>,
    stopped: Arc<AtomicBool>,
    receipt: Arc<Mutex<Option<Result<()>>>>,
}
impl Output {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn active(&self) -> bool {
        !*self.stop.borrow() && !self.stopped.load(Ordering::Acquire)
    }
    pub fn stop(&self) {
        self.stop.send_replace(true);
    }
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
    pub fn cleanup_receipt(&self) -> Result<()> {
        if !self.stopped() {
            return Err("Peer audio retirement is still pending.".into());
        }
        self.receipt
            .lock()
            .map_err(|_| "Peer audio receipt unavailable.")?
            .clone()
            .unwrap_or_else(|| Err("Peer audio retirement is unconfirmed.".into()))
    }
    pub async fn retire(&self) -> Result<()> {
        self.stop();
        let deadline = Instant::now() + Duration::from_secs(12);
        while !self.stopped() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.cleanup_receipt()
    }
    async fn start(input: Input, item: OwnedTrack, issuer: Option<Peer>) -> Result<Arc<Self>> {
        if let Err(error) = item.validate() {
            retire_input(&input).await;
            return Err(error.to_string());
        }
        let listener = match tokio::net::TcpListener::bind("127.0.0.1:0").await {
            Ok(listener) => listener,
            Err(_) => {
                retire_input(&input).await;
                return Err("Cannot bind the local peer audio route.".into());
            }
        };
        let host = match listener.local_addr() {
            Ok(value) => value.to_string(),
            Err(_) => {
                retire_input(&input).await;
                return Err("Invalid local audio listener.".into());
            }
        };
        let id = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let path = format!("/{id}/song.{}", item.format.extension());
        let (stop, _) = watch::channel(false);
        let stopped = Arc::new(AtomicBool::new(false));
        let receipt = Arc::new(Mutex::new(None));
        let scope = Arc::new(Scope {
            input,
            item: item.clone(),
            host: host.clone(),
            path: path.clone(),
            stop: stop.clone(),
            slots: Arc::new(Semaphore::new(3)),
            active: AtomicUsize::new(0),
        });
        let done = stopped.clone();
        let result = receipt.clone();
        let worker = scope.clone();
        tokio::spawn(async move {
            let mut cancel = worker.stop.subscribe();
            let mut bounded = cancel.clone();
            let router = Router::new()
                .fallback(any(media))
                .with_state(worker.clone());
            let serving = axum::serve(listener, router).with_graceful_shutdown(async move {
                if !*cancel.borrow_and_update() {
                    let _ = cancel.changed().await;
                }
            });
            let serving = std::future::IntoFuture::into_future(serving);
            tokio::pin!(serving);
            let wait_stop = async {
                if !*bounded.borrow_and_update() {
                    let _ = bounded.changed().await;
                }
            };
            let server_result = tokio::select! {
                value=&mut serving=>value.map_err(|_|"The local peer audio route failed.".to_string()),
                _=wait_stop=>match tokio::time::timeout(IDLE,&mut serving).await{
                    Ok(value)=>value.map_err(|_|"The local peer audio route failed.".to_string()),
                    Err(_)=>Err("The local peer audio route did not drain.".into()),
                }
            };
            worker.stop.send_replace(true);
            let deadline = Instant::now() + Duration::from_secs(10);
            while worker.active.load(Ordering::Acquire) > 0 && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let drained = worker.active.load(Ordering::Acquire) == 0;
            retire_input(&worker.input).await;
            let status = server_result.and_then(|_| {
                if drained {
                    Ok(())
                } else {
                    Err("Peer audio range retirement was not acknowledged.".into())
                }
            });
            if let Ok(mut receipt) = result.lock() {
                *receipt = Some(status);
            }
            done.store(true, Ordering::Release);
        });
        Ok(Arc::new(Self {
            url: format!("http://{host}{path}"),
            item,
            issuer,
            id,
            stop,
            stopped,
            receipt,
        }))
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.stop();
    }
}
fn empty(status: StatusCode) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("Cache-Control", "no-store")
        .body(Body::empty())
        .unwrap()
}
struct Active {
    scope: Arc<Scope>,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.scope.active.fetch_sub(1, Ordering::Release);
    }
}
async fn media(State(scope): State<Arc<Scope>>, request: Request<Body>) -> Response<Body> {
    if *scope.stop.borrow() {
        return empty(StatusCode::GONE);
    }
    if ["host", "origin", "range"]
        .iter()
        .any(|name| request.headers().get_all(*name).iter().count() > 1)
    {
        return empty(StatusCode::FORBIDDEN);
    }
    if request.uri().path() != scope.path
        || request.uri().query().is_some()
        || request.headers().get("host").and_then(|v| v.to_str().ok()) != Some(scope.host.as_str())
        || request
            .headers()
            .get("origin")
            .is_some_and(|v| v.to_str().ok() != Some(format!("http://{}", scope.host).as_str()))
        || request.headers().contains_key("authorization")
        || request.headers().contains_key("cookie")
        || !matches!(request.method().as_str(), "GET" | "HEAD")
    {
        return empty(StatusCode::FORBIDDEN);
    }
    let raw = match request.headers().get("range") {
        Some(value) => match value.to_str() {
            Ok(value) => value,
            Err(_) => return empty(StatusCode::RANGE_NOT_SATISFIABLE),
        },
        None => "",
    };
    let span = match peer_audio::range(
        request.method().as_str(),
        raw,
        scope.item.byte_length,
        scope.item.format,
    ) {
        Ok(value) => value,
        Err(_) => return empty(StatusCode::RANGE_NOT_SATISFIABLE),
    };
    let mut response = Response::builder()
        .status(span.status)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff");
    for (name, value) in &span.headers {
        response = response.header(name.as_str(), value.as_str());
    }
    if span.head {
        return response.body(Body::empty()).unwrap();
    }
    let Ok(permit) = scope.slots.clone().try_acquire_owned() else {
        return empty(StatusCode::TOO_MANY_REQUESTS);
    };
    let (mut_tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Vec<u8>>>(1);
    scope.active.fetch_add(1, Ordering::Acquire);
    let current = scope.clone();
    tokio::spawn(async move {
        let _active = Active {
            scope: current.clone(),
        };
        let _permit = permit;
        let mut cancel = current.stop.subscribe();
        if *cancel.borrow() {
            return;
        }
        let mut peer = match &current.input {
            Input::Local(_) => None,
            Input::Peer(factory) => {
                let fork = async {
                    let factory = factory.lock().await;
                    factory
                        .as_ref()
                        .ok_or("Peer audio stopped.")?
                        .fork()
                        .await
                        .map_err(|_| "The song owner is unavailable.")
                };
                match tokio::select! {biased;_ = cancel.changed()=>Err("Peer audio stopped."),value=tokio::time::timeout(IDLE,fork)=>value.unwrap_or(Err("Peer audio connection timed out."))}
                {
                    Ok(value) => Some(value),
                    Err(error) => {
                        let _ = mut_tx.send(Err(std::io::Error::other(error))).await;
                        return;
                    }
                }
            }
        };
        let mut offset = span.first;
        while offset < span.end && !*cancel.borrow() {
            let count = (span.end - offset).min(STREAM_CHUNK as u64) as usize;
            let read = async {
                match (&current.input, peer.as_mut()) {
                    (Input::Local(file), _) => {
                        let mut bytes = vec![0; count];
                        let n = file.read(offset, &mut bytes)?;
                        if n != count {
                            return Err(std::io::Error::other("Imported audio changed"));
                        }
                        Ok(bytes)
                    }
                    (Input::Peer(_), Some(reader)) => reader
                        .read(offset, count)
                        .await
                        .map_err(|_| std::io::Error::other("Peer grant closed")),
                    _ => Err(std::io::Error::other("Peer audio stopped")),
                }
            };
            let bytes = tokio::select! {biased;_ = cancel.changed()=>break,value=tokio::time::timeout(IDLE,read)=>match value{Ok(value)=>value,Err(_)=>Err(std::io::Error::other("Peer audio read timed out"))}};
            let bytes = match bytes {
                Ok(bytes) if bytes.len() == count => bytes,
                _ => {
                    let _ = mut_tx
                        .send(Err(std::io::Error::other(
                            "Peer audio ended before its verified length",
                        )))
                        .await;
                    break;
                }
            };
            offset += bytes.len() as u64;
            let sent = tokio::select! {biased;_ = cancel.changed()=>false,value=tokio::time::timeout(IDLE,mut_tx.send(Ok(bytes)))=>matches!(value,Ok(Ok(())))};
            if !sent {
                break;
            }
        }
        if let Some(reader) = peer {
            reader.close().await;
        }
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|value| (value, rx))
    });
    response.body(Body::from_stream(stream)).unwrap()
}

#[derive(Clone)]
pub struct SharedSong {
    pub id: String,
    pub recipient: Peer,
    pub item: OwnedTrack,
    pub code: String,
    pub expires: u64,
}
struct Hosted {
    host: PeerMediaHost,
    _file: Arc<Imported>,
    view: SharedSong,
}
pub(crate) struct Resources {
    bind: std::net::SocketAddr,
    hosts: BTreeMap<String, Hosted>,
    output: Option<Arc<Output>>,
    preparation: Option<Arc<Output>>,
    offered: Option<Offer>,
}
impl Default for Resources {
    fn default() -> Self {
        Self::with_bind(([0, 0, 0, 0], 0).into())
    }
}
impl Resources {
    fn with_bind(bind: std::net::SocketAddr) -> Self {
        Self {
            bind,
            hosts: BTreeMap::new(),
            output: None,
            preparation: None,
            offered: None,
        }
    }
    pub fn shared(&self) -> Vec<SharedSong> {
        self.hosts.values().map(|host| host.view.clone()).collect()
    }
    pub fn previewed(&self) -> Option<(OwnedTrack, Peer)> {
        self.offered
            .as_ref()
            .map(|offer| (offer.item.clone(), offer.peer()))
    }
    pub fn output(&self) -> Option<Arc<Output>> {
        // A local decoder probe is also retained for cleanup, but is never a
        // received peer capability or a playable device-link snapshot.
        self.output
            .as_ref()
            .filter(|output| output.issuer.is_some())
            .cloned()
    }
    pub async fn reconcile(&mut self) -> Result<()> {
        let expired: Vec<_> = self
            .hosts
            .iter()
            .filter(|(_, host)| !host.host.is_active())
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            if let Some(host) = self.hosts.remove(&id) {
                host.host.revoke().await;
            }
        }
        if self.output.as_ref().is_some_and(|output| !output.active()) {
            self.output
                .as_ref()
                .ok_or("Peer audio changed.")?
                .retire()
                .await?;
            self.output = None;
        }
        Ok(())
    }
    pub fn preview(&mut self, profile: &Profile, code: &str) -> Result<()> {
        let offer = Offer::decode(code)?;
        offer.require_linked(&profile.peers)?;
        self.offered = Some(offer);
        Ok(())
    }
    pub async fn share(
        &mut self,
        profile: &Profile,
        relays: Vec<String>,
        directory: PathBuf,
        source: PathBuf,
        peer: Peer,
        cancel: Arc<AtomicBool>,
        staged_audio: bool,
    ) -> Result<()> {
        if self.hosts.len() >= MAX_SHARED_SONGS {
            return Err("Stop an existing share before creating another.".into());
        }
        if self.preparation.is_some() {
            return Err("The previous audio preparation is still closing.".into());
        }
        if !profile.peers.contains(&peer) {
            return Err("Choose a directly linked recipient.".into());
        }
        let copied = tokio::task::spawn_blocking({
            let cancel = cancel.clone();
            move || {
                copy_selected(
                    &source,
                    &directory,
                    &cancel,
                    if staged_audio {
                        MAX_STAGED_PCM
                    } else {
                        MAX_AUDIO_BYTES
                    },
                )
            }
        })
        .await
        .map_err(|_| "Audio import worker stopped.")??;
        if cancel.load(Ordering::Acquire) {
            return Err("Audio preparation was canceled.".into());
        }
        if staged_audio {
            let mut header = [0; 44];
            let read = copied.read(0, &mut header);
            if !matches!(read, Ok(44)) || !valid_staged_pcm(&header, copied.item.byte_length) {
                return Err("Choose a 16-bit mono or stereo PCM WAV at 44.1 or 48 kHz.".into());
            }
        } else {
            self.probe_desktop(copied.clone(), cancel.clone()).await?;
        }
        if cancel.load(Ordering::Acquire) {
            return Err("Audio preparation was canceled.".into());
        }
        let resource = resource(&copied.item)?;
        let identity =
            DeviceIdentity::from_seed(profile.seed).map_err(|_| "Device identity unavailable.")?;
        let reader = copied.clone();
        let expires = crate::desktop_device_links::now_ms()?.saturating_add(600_000);
        let host = PeerMediaHost::start(
            &identity,
            self.bind,
            relays,
            Recipient::from_linked_peer(peer).map_err(|_| "Invalid linked recipient.")?,
            resource,
            Duration::from_secs(600),
            move |offset, buffer| reader.read(offset, buffer),
        )
        .await
        .map_err(|error| format!("The peer song listener could not start: {error}."))?;
        if cancel.load(Ordering::Acquire) {
            host.revoke().await;
            return Err("Audio preparation was canceled.".into());
        }
        let offer = Offer {
            share: host.share().clone(),
            item: copied.item.clone(),
        };
        let code = match offer.code() {
            Ok(code) => code,
            Err(error) => {
                host.revoke().await;
                return Err(error);
            }
        };
        let id = uuid::Uuid::new_v4().simple().to_string();
        self.hosts.insert(
            id.clone(),
            Hosted {
                host,
                _file: copied,
                view: SharedSong {
                    id,
                    recipient: peer,
                    item: offer.item,
                    code,
                    expires,
                },
            },
        );
        Ok(())
    }
    async fn probe_desktop(
        &mut self,
        copied: Arc<Imported>,
        cancel: Arc<AtomicBool>,
    ) -> Result<()> {
        let probe = Output::start(Input::Local(copied.clone()), copied.item.clone(), None).await?;
        // Keep custody if the bounded UI cleanup attempt cannot yet confirm
        // retirement. A subsequent import must not recover this active copy.
        self.preparation = Some(probe.clone());
        let url = probe.url.clone();
        let decoded = tokio::task::spawn_blocking({
            let cancel = cancel.clone();
            move || crate::mpv::probe_owned_audio(&url, &cancel)
        })
        .await
        .map_err(|_| "Audio decoder check stopped.");
        probe.retire().await?;
        self.preparation = None;
        decoded??;
        Ok(())
    }
    pub async fn play(
        &mut self,
        profile: &Profile,
        relays: Vec<String>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        if self.output.is_some() {
            return Err("Stop the current playback before playing another song.".into());
        }
        let offer = self
            .offered
            .as_ref()
            .ok_or("Preview a shared song first.")?
            .clone();
        offer.require_linked(&profile.peers)?;
        let identity =
            DeviceIdentity::from_seed(profile.seed).map_err(|_| "Device identity unavailable.")?;
        let mut reader = PeerMediaReader::connect(
            &identity,
            RelayPolicy::allowlist(relays).map_err(|_| "Invalid approved relay policy.")?,
            &offer.share,
        )
        .await
        .map_err(|_| "The song owner is unavailable.")?;
        let admitted = reader.read(0, 1).await;
        if admitted.is_err() || cancel.load(Ordering::Acquire) {
            reader.close().await;
            return Err("This grant is unavailable or playback was canceled.".into());
        }
        let output = Output::start(
            Input::Peer(tokio::sync::Mutex::new(Some(reader))),
            offer.item.clone(),
            Some(offer.peer()),
        )
        .await?;
        // Publish custody before any cancellation cleanup can time out. The
        // owner must retain this endpoint even when Play returns an error.
        self.output = Some(output);
        if cancel.load(Ordering::Acquire) {
            self.stop_playback().await?;
            return Err("Playback was canceled.".into());
        }
        Ok(())
    }
    pub async fn revoke(&mut self, id: &str) -> Result<()> {
        if let Some(host) = self.hosts.remove(id) {
            host.host.revoke().await;
        }
        Ok(())
    }
    pub async fn forget(&mut self, peer: [u8; 32]) -> Result<()> {
        let grants: Vec<_> = self
            .hosts
            .iter()
            .filter(|(_, host)| host.view.recipient.endpoint_id == peer)
            .map(|(id, _)| id.clone())
            .collect();
        for id in grants {
            if let Some(host) = self.hosts.remove(&id) {
                host.host.revoke().await;
            }
        }
        if self.output.as_ref().is_some_and(|output| {
            output
                .issuer
                .is_some_and(|issuer| issuer.endpoint_id == peer)
        }) {
            self.output
                .as_ref()
                .ok_or("Peer audio changed.")?
                .retire()
                .await?;
            self.output = None;
        }
        if self
            .offered
            .as_ref()
            .is_some_and(|offer| offer.peer().endpoint_id == peer)
        {
            self.offered = None;
        }
        Ok(())
    }
    pub async fn stop_playback(&mut self) -> Result<()> {
        if let Some(output) = &self.output {
            output.retire().await?;
        }
        self.output = None;
        self.offered = None;
        Ok(())
    }
    pub async fn cancel_preparation(&mut self) -> Result<()> {
        if let Some(output) = &self.preparation {
            output.retire().await?;
        }
        self.preparation = None;
        Ok(())
    }
    /// Closing the owner is different from a bounded UI cleanup attempt: its
    /// stable-identity lease cannot end before every endpoint acknowledges stop.
    /// If the worker never acknowledges, retain this owner until process exit.
    pub async fn shutdown(&mut self) -> Result<()> {
        for (_, host) in std::mem::take(&mut self.hosts) {
            host.host.revoke().await;
        }
        if let Some(output) = &self.preparation {
            output.stop();
            while !output.stopped() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
        let preparation = self
            .preparation
            .take()
            .map(|output| output.cleanup_receipt());
        let result = if let Some(output) = &self.output {
            output.stop();
            while !output.stopped() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            output.cleanup_receipt()
        } else {
            Ok(())
        };
        // A completed worker can report a failed drain. Preserve that failure,
        // while distinguishing it from an endpoint which is still unconfirmed.
        self.output = None;
        self.offered = None;
        result.and(preparation.unwrap_or(Ok(())))
    }
    #[cfg(test)]
    pub(crate) fn pending_retirement_fixture()
    -> (Self, Arc<Output>, tokio::sync::oneshot::Sender<Result<()>>) {
        let (stop, _) = watch::channel(false);
        let stopped = Arc::new(AtomicBool::new(false));
        let receipt = Arc::new(Mutex::new(None));
        let (complete, completed) = tokio::sync::oneshot::channel();
        let done = stopped.clone();
        let result = receipt.clone();
        tokio::spawn(async move {
            if let Ok(status) = completed.await {
                *result.lock().unwrap() = Some(status);
                done.store(true, Ordering::Release);
            }
        });
        let output = Arc::new(Output {
            url: "http://127.0.0.1:1/controlled-retirement/song.wav".into(),
            item: OwnedTrack {
                id: "a".repeat(64),
                title: "Controlled retirement fixture".into(),
                format: bluefin_contract::owned_library::AudioFormat::Wav,
                byte_length: 44,
                imported_at_unix_ms: 0,
                source: bluefin_contract::owned_library::ImportSource::UserFileImport,
            },
            issuer: None,
            id: "controlled-retirement".into(),
            stop,
            stopped,
            receipt,
        });
        (
            Self {
                output: Some(output.clone()),
                ..Default::default()
            },
            output,
            complete,
        )
    }
}
fn resource(track: &OwnedTrack) -> Result<[u8; 32]> {
    track.validate().map_err(|error| error.to_string())?;
    let mut bytes = [0; 32];
    for (index, pair) in track.id.as_bytes().chunks_exact(2).enumerate() {
        bytes[index] = u8::from_str_radix(
            std::str::from_utf8(pair).map_err(|_| "Invalid file fingerprint.")?,
            16,
        )
        .map_err(|_| "Invalid file fingerprint.")?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Files(PathBuf);
    impl Files {
        fn new() -> Self {
            let path = std::env::temp_dir()
                .join(format!("bluefin-peer-audio-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            fs::create_dir(path.join("custody")).unwrap();
            Self(path)
        }
        fn wav(&self) -> (PathBuf, Vec<u8>) {
            let mut bytes = vec![0_u8; 44 + 262144];
            bytes[..4].copy_from_slice(b"RIFF");
            let size = (bytes.len() - 8) as u32;
            bytes[4..8].copy_from_slice(&size.to_le_bytes());
            bytes[8..16].copy_from_slice(b"WAVEfmt ");
            bytes[16..20].copy_from_slice(&16_u32.to_le_bytes());
            bytes[20..22].copy_from_slice(&1_u16.to_le_bytes());
            bytes[22..24].copy_from_slice(&1_u16.to_le_bytes());
            bytes[24..28].copy_from_slice(&8000_u32.to_le_bytes());
            bytes[28..32].copy_from_slice(&16000_u32.to_le_bytes());
            bytes[32..34].copy_from_slice(&2_u16.to_le_bytes());
            bytes[34..36].copy_from_slice(&16_u16.to_le_bytes());
            bytes[36..40].copy_from_slice(b"data");
            bytes[40..44].copy_from_slice(&262144_u32.to_le_bytes());
            for (index, byte) in bytes[44..].iter_mut().enumerate() {
                *byte = (index % 251) as u8;
            }
            let path = self.0.join("Selected.wav");
            fs::write(&path, &bytes).unwrap();
            (path, bytes)
        }
        fn imported(&self) -> (Arc<Imported>, Vec<u8>) {
            let (path, bytes) = self.wav();
            (
                copy_selected(
                    &path,
                    &self.0.join("custody"),
                    &AtomicBool::new(false),
                    MAX_AUDIO_BYTES,
                )
                .unwrap(),
                bytes,
            )
        }
    }
    impl Drop for Files {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap()
    }
    #[tokio::test]
    async fn independent_peer_shares_survive_playback_stop_and_unrelated_forget() {
        tokio::time::timeout(Duration::from_secs(60), async {
            fn profile() -> (Profile, Peer) {
                let mut seed = [0; 32];
                seed[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
                seed[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
                let identity = DeviceIdentity::from_seed(seed).unwrap();
                (
                    Profile::new(seed),
                    Peer {
                        endpoint_id: identity.listener_endpoint_id().unwrap(),
                        certificate_sha256: identity.certificate_sha256(),
                    },
                )
            }
            let (mut a, a_peer) = profile();
            let (mut b, b_peer) = profile();
            let (c, c_peer) = profile();
            a.remember(b_peer).unwrap();
            a.remember(c_peer).unwrap();
            b.remember(a_peer).unwrap();
            let files = Files::new();
            let (path, mut bytes) = files.wav();
            bytes[24..28].copy_from_slice(&48000_u32.to_le_bytes());
            bytes[28..32].copy_from_slice(&96000_u32.to_le_bytes());
            fs::write(&path, &bytes).unwrap();
            let cancel = Arc::new(AtomicBool::new(false));
            let mut source = Resources::with_bind(([127, 0, 0, 1], 0).into());
            for peer in [b_peer, c_peer] {
                source
                    .share(
                        &a,
                        vec![],
                        files.0.join("custody"),
                        path.clone(),
                        peer,
                        cancel.clone(),
                        true,
                    )
                    .await
                    .unwrap();
            }
            let shares = source.shared();
            assert_eq!(shares.len(), 2);
            let b_offer =
                Offer::decode(&shares.iter().find(|s| s.recipient == b_peer).unwrap().code)
                    .unwrap();
            let c_share = shares.iter().find(|s| s.recipient == c_peer).unwrap();
            let c_offer = Offer::decode(&c_share.code).unwrap();
            let mut reverse = Resources::with_bind(([127, 0, 0, 1], 0).into());
            reverse
                .share(
                    &b,
                    vec![],
                    files.0.join("custody"),
                    path,
                    a_peer,
                    cancel,
                    true,
                )
                .await
                .unwrap();
            let mut b_reader = PeerMediaReader::connect(
                &DeviceIdentity::from_seed(b.seed).unwrap(),
                RelayPolicy::direct_only(),
                &b_offer.share,
            )
            .await
            .unwrap();
            let mut c_reader = PeerMediaReader::connect(
                &DeviceIdentity::from_seed(c.seed).unwrap(),
                RelayPolicy::direct_only(),
                &c_offer.share,
            )
            .await
            .unwrap();
            assert_eq!(b_reader.read(44, 32).await.unwrap(), bytes[44..76]);
            assert_eq!(c_reader.read(44, 32).await.unwrap(), bytes[44..76]);

            // Incoming playback and outgoing grants belong to separate operations.
            source.preview(&a, &reverse.shared()[0].code).unwrap();
            source
                .play(&a, vec![], &AtomicBool::new(false))
                .await
                .unwrap();
            let output = source.output().unwrap();
            let response = client()
                .get(&output.url)
                .header("Range", "bytes=44-75")
                .send()
                .await
                .unwrap();
            assert_eq!(&response.bytes().await.unwrap()[..], &bytes[44..76]);
            source.stop_playback().await.unwrap();
            assert!(source.output().is_none());
            assert_eq!(source.shared().len(), 2);
            assert_eq!(c_reader.read(76, 32).await.unwrap(), bytes[76..108]);

            source.forget(b_peer.endpoint_id).await.unwrap();
            assert_eq!(source.shared().len(), 1);
            assert_eq!(source.shared()[0].recipient, c_peer);
            assert!(b_reader.read(76, 32).await.is_err());
            assert_eq!(c_reader.read(108, 32).await.unwrap(), bytes[108..140]);
            source.revoke(&c_share.id).await.unwrap();
            source.revoke(&c_share.id).await.unwrap();
            assert!(c_reader.read(140, 32).await.is_err());
            b_reader.close().await;
            c_reader.close().await;
            source.shutdown().await.unwrap();
            reverse.shutdown().await.unwrap();
        })
        .await
        .expect("bounded independent desktop peer shares");
    }
    #[test]
    fn staged_pcm_checks_sample_format_and_exact_file_boundary() {
        let mut header = *b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x80\xbb\0\0\0\xee\x02\0\x04\0\x10\0data\x04\0\0\0";
        assert!(valid_staged_pcm(&header, 48));
        assert!(!valid_staged_pcm(&header, 49));
        header[22] = 0;
        assert!(!valid_staged_pcm(&header, 48));
    }

    #[test]
    fn imported_audio_is_an_immutable_private_copy_and_canceled_import_leaves_no_file() {
        let files = Files::new();
        let (source, expected) = files.wav();
        let directory = files.0.join("custody");
        assert!(
            copy_selected(&source, &directory, &AtomicBool::new(true), MAX_AUDIO_BYTES).is_err()
        );
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
        let copy = copy_selected(
            &source,
            &directory,
            &AtomicBool::new(false),
            MAX_AUDIO_BYTES,
        )
        .unwrap();
        assert!(
            copy_selected(
                &copy.path,
                &directory,
                &AtomicBool::new(false),
                MAX_AUDIO_BYTES
            )
            .is_err()
        );
        fs::write(&source, b"changed original").unwrap();
        let mut actual = vec![0; expected.len()];
        assert_eq!(copy.read(0, &mut actual).unwrap(), expected.len());
        assert_eq!(actual, expected);
        assert_eq!(resource(&copy.item).unwrap().len(), 32);
        let saved = copy.path.clone();
        drop(copy);
        assert!(!saved.exists());
    }
    #[cfg(unix)]
    #[test]
    fn private_import_cleanup_preserves_substituted_files_and_links() {
        let files = Files::new();
        let (copy, _) = files.imported();
        let own = copy.path.clone();
        let renamed = own.with_extension("held");
        fs::rename(&own, &renamed).unwrap();
        fs::write(&own, b"replacement").unwrap();
        drop(copy);
        assert_eq!(fs::read(&own).unwrap(), b"replacement");
        fs::remove_file(&own).unwrap();
        std::os::unix::fs::symlink(&renamed, &own).unwrap();
        assert!(recover_imports(&files.0.join("custody")).is_err());
        assert!(fs::symlink_metadata(&own).unwrap().file_type().is_symlink());
        assert!(renamed.exists());
    }
    #[tokio::test]
    async fn owned_loopback_ranges_reject_credentials_and_retire_on_stop() {
        tokio::time::timeout(Duration::from_secs(25), async {
            let files = Files::new();
            let (copy, bytes) = files.imported();
            let output = Output::start(Input::Local(copy.clone()), copy.item.clone(), None)
                .await
                .unwrap();
            let client = client();
            let head = client.head(&output.url).send().await.unwrap();
            assert_eq!(head.status(), 200);
            assert_eq!(
                head.headers()["content-length"].to_str().unwrap(),
                bytes.len().to_string()
            );
            assert!(head.headers().get("access-control-allow-origin").is_none());
            let suffix = client
                .get(&output.url)
                .header("Range", "bytes=-17")
                .send()
                .await
                .unwrap();
            assert_eq!(suffix.status(), 206);
            assert_eq!(
                &suffix.bytes().await.unwrap()[..],
                &bytes[bytes.len() - 17..]
            );
            for (name, value) in [
                ("Authorization", "Bearer unrelated"),
                ("Cookie", "session=unrelated"),
                ("Origin", "https://unrelated.example"),
            ] {
                assert_eq!(
                    client
                        .get(&output.url)
                        .header(name, value)
                        .send()
                        .await
                        .unwrap()
                        .status(),
                    403
                );
            }
            assert_eq!(
                client
                    .get(format!("{}?token=unrelated", output.url))
                    .send()
                    .await
                    .unwrap()
                    .status(),
                403
            );
            assert_eq!(
                client
                    .get(&output.url)
                    .header("Range", "bytes=0-1,8-9")
                    .send()
                    .await
                    .unwrap()
                    .status(),
                416
            );
            let abandoned = client.get(&output.url).send().await.unwrap();
            drop(abandoned);
            let next = client
                .get(&output.url)
                .header("Range", "bytes=44-59")
                .send()
                .await
                .unwrap();
            assert_eq!(&next.bytes().await.unwrap()[..], &bytes[44..60]);
            output.retire().await.unwrap();
            assert!(!output.active());
            assert!(output.cleanup_receipt().is_ok());
            assert!(client.get(&output.url).send().await.is_err());
        })
        .await
        .expect("bounded native loopback resource test");
    }
    #[tokio::test]
    async fn exact_linked_peer_grant_drives_independent_http_seeks_and_forget_closes_it() {
        tokio::time::timeout(Duration::from_secs(45), async {
            let files = Files::new();
            let (copy, expected) = files.imported();
            let sender = DeviceIdentity::generate().unwrap();
            let mut seed = [0_u8; 32];
            seed[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            seed[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            let mut profile = Profile::new(seed);
            let receiver = DeviceIdentity::from_seed(seed).unwrap();
            let recipient = Peer {
                endpoint_id: receiver.listener_endpoint_id().unwrap(),
                certificate_sha256: receiver.certificate_sha256(),
            };
            let retained = copy.clone();
            let host = PeerMediaHost::start(
                &sender,
                "127.0.0.1:0".parse().unwrap(),
                vec![],
                Recipient::from_linked_peer(recipient).unwrap(),
                resource(&copy.item).unwrap(),
                Duration::from_secs(40),
                move |offset, bytes| retained.read(offset, bytes),
            )
            .await
            .unwrap();
            let offer = Offer {
                share: host.share().clone(),
                item: copy.item.clone(),
            };
            let code = offer.code().unwrap();
            let mut resources = Resources::default();
            assert!(resources.preview(&profile, &code).is_err());
            profile.remember(offer.peer()).unwrap();
            resources.preview(&profile, &code).unwrap();
            resources
                .play(&profile, vec![], &AtomicBool::new(false))
                .await
                .unwrap();
            let output = resources.output().unwrap();
            let client = client();
            let first = client
                .get(&output.url)
                .header("Range", "bytes=44-8091")
                .send()
                .await
                .unwrap();
            drop(first);
            let later = client
                .get(&output.url)
                .header("Range", "bytes=8192-8207")
                .send()
                .await
                .unwrap();
            assert_eq!(&later.bytes().await.unwrap()[..], &expected[8192..8208]);
            resources.forget(offer.peer().endpoint_id).await.unwrap();
            assert!(resources.output().is_none());
            assert!(!output.active());
            assert!(output.cleanup_receipt().is_ok());
            assert!(client.get(&output.url).send().await.is_err());
            host.revoke().await;
        })
        .await
        .expect("bounded exact-peer native audio test");
    }
}
