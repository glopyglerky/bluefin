//! Anonymous public output with the existing bounded native bridge and decoder.
//! Account-free output. Explicit peer capabilities use their own exact, revocable range route.
use crate::{
    mpv,
    playback::{Plan, Selection},
    player::Player,
    protocol::{Item, Result},
    service::{Command, Status},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Source {
    pub(crate) plan: Plan,
    pub credit: String,
    pub(crate) peer: Option<Arc<crate::desktop_peer_audio::Output>>,
}
impl Source {
    pub fn live(id: &str) -> Result<Self> {
        let channel = bluefin_catalog::public_live::channel(id).ok_or("Unknown public channel")?;
        let item = Item {
            // The generic native view needs an occurrence UUID. Provider
            // identity stays separate in media_source and never enters an account route.
            id: uuid::Uuid::new_v4(),
            name: channel.name.into(),
            kind: "TvChannel".into(),
            overview: channel.description.into(),
            ..Item::default()
        };
        Ok(Self {
            plan: Plan {
                item,
                url: url::Url::parse(channel.stream_url).map_err(|_| "Invalid public stream")?,
                prefix: "/".into(),
                play_session: uuid::Uuid::new_v4().to_string(),
                media_source: channel.id.into(),
                live_stream: None,
                method: "Public broadcaster".into(),
                hls: true,
                live: true,
                offset: 0.0,
                selection: Selection::default(),
                tracks: vec![],
            },
            credit: channel.credit.into(),
            peer: None,
        })
    }
    /// Use an exact freshly resolved normalized directory channel, never a caller URL.
    pub fn directory(value: &serde_json::Value) -> Result<Self> {
        let field = |key: &str, max: usize| -> Result<&str> {
            value[key]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control))
                .ok_or_else(|| "Invalid public channel metadata".into())
        };
        let id = field("id", 64)?;
        if !bluefin_catalog::public_live_directory::valid_id(id)
            || value["licenseUrl"] != bluefin_catalog::public_live_directory::RIGHTS_URL
        {
            return Err("Invalid public channel identity".into());
        }
        let country = field("country", 2)?;
        bluefin_catalog::CountryCode::parse(country).map_err(|_| "Invalid broadcaster country")?;
        let url = bluefin_catalog::external_sources::public_url(field("streamUrl", 3072)?)
            .map_err(str::to_owned)?;
        if !url.path().to_ascii_lowercase().ends_with(".m3u8")
            || url.query_pairs().any(|(key, _)| {
                matches!(
                    key.to_ascii_lowercase().as_str(),
                    "token"
                        | "access_token"
                        | "auth"
                        | "authorization"
                        | "api_key"
                        | "apikey"
                        | "key"
                        | "password"
                        | "passwd"
                        | "secret"
                        | "signature"
                        | "sig"
                        | "hdnea"
                        | "hdnts"
                )
            })
        {
            return Err("The public channel requires an unsupported stream context".into());
        }
        let source_url = field("sourceUrl", 3072)?;
        bluefin_catalog::external_sources::public_url(source_url).map_err(str::to_owned)?;
        let title = field("name", 256)?;
        let description = field("description", 4096)?;
        let credit = field("credit", 4096)?;
        Ok(Self {
            plan: Plan {
                item: Item {
                    id: uuid::Uuid::new_v4(),
                    name: title.into(),
                    kind: "TvChannel".into(),
                    overview: description.into(),
                    ..Item::default()
                },
                url,
                prefix: "/".into(),
                play_session: uuid::Uuid::new_v4().to_string(),
                media_source: id.into(),
                live_stream: None,
                method: "Public broadcaster".into(),
                hls: true,
                live: true,
                offset: 0.0,
                selection: Selection::default(),
                tracks: vec![],
            },
            credit: format!(
                "{credit}\n{source_url}\n{}",
                bluefin_catalog::public_live_directory::RIGHTS_URL
            ),
            peer: None,
        })
    }
    /// Construct output only from the current shared-catalog plan admitted by its owner.
    pub fn library(value: &serde_json::Value) -> Result<Self> {
        let item = &value["item"];
        let field = |key: &str| item[key].as_str().unwrap_or("");
        if value["schema"] != 1
            || value["sourceId"] != item["sourceId"]
            || value["itemId"] != item["id"]
            || field("id").is_empty()
            || !item["permittedActions"]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|v| v == "play"))
            || !matches!(field("kind"), "movie" | "audio" | "audiobook" | "tvChannel")
        {
            return Err("This public title does not provide a playback plan".into());
        }
        let url = bluefin_catalog::external_sources::public_url(
            value["streamUrl"].as_str().unwrap_or(""),
        )
        .map_err(str::to_owned)?;
        let hls = url.path().to_ascii_lowercase().ends_with(".m3u8")
            || matches!(
                value["mimeType"].as_str(),
                Some("application/vnd.apple.mpegurl" | "application/x-mpegURL")
            );
        let duration = item["durationSeconds"]
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 7.0 * 86400.0);
        let native_item = Item {
            id: uuid::Uuid::new_v4(),
            name: field("title").into(),
            kind: match field("kind") {
                "movie" => "Movie",
                "tvChannel" => "TvChannel",
                _ => "Audio",
            }
            .into(),
            overview: field("description").into(),
            run_time_ticks: duration.map(|seconds| (seconds * 10_000_000.0) as u64),
            ..Item::default()
        };
        Ok(Self {
            plan: Plan {
                item: native_item,
                url,
                prefix: "/".into(),
                play_session: uuid::Uuid::new_v4().to_string(),
                media_source: format!("{}|{}", field("sourceId"), field("id")),
                live_stream: None,
                method: "Public library".into(),
                hls,
                live: field("kind") == "tvChannel",
                offset: 0.0,
                selection: Selection::default(),
                tracks: vec![],
            },
            peer: None,
            credit: format!(
                "{}\n{}\n{}\n{}",
                field("attribution"),
                item["license"]["label"].as_str().unwrap_or(""),
                field("sourceUrl"),
                item["license"]["url"].as_str().unwrap_or("")
            ),
        })
    }
    pub fn peer(output: Arc<crate::desktop_peer_audio::Output>) -> Result<Self> {
        if !output.active() || output.issuer.is_none() {
            return Err("The peer song is no longer available.".into());
        }
        let item = Item {
            id: uuid::Uuid::new_v4(),
            name: output.item.title.clone(),
            kind: "Audio".into(),
            ..Item::default()
        };
        Ok(Self {
            plan: Plan {
                item,
                url: url::Url::parse(&output.url).map_err(|_| "Invalid local peer output.")?,
                prefix: "/".into(),
                play_session: uuid::Uuid::new_v4().to_string(),
                media_source: output.id().into(),
                live_stream: None,
                method: "Shared song".into(),
                hls: false,
                live: false,
                offset: 0.0,
                selection: Selection::default(),
                tracks: vec![],
            },
            credit: format!(
                "Shared by {}",
                crate::desktop_device_links::label(&output.issuer.ok_or("Missing song owner.")?)
            ),
            peer: Some(output),
        })
    }
    pub fn title(&self) -> &str {
        &self.plan.item.name
    }
}
pub struct Service {
    tx: mpsc::Sender<Command>,
    state: Arc<Mutex<Status>>,
    player: Arc<Mutex<Option<Arc<Player>>>>,
    cancel: Arc<AtomicBool>,
    explicit_stop: Arc<AtomicBool>,
    natural_completion: Arc<AtomicBool>,
    peer: Option<Arc<crate::desktop_peer_audio::Output>>,
}
impl Service {
    pub fn start(source: Source, previous: Option<mpsc::Receiver<Result<()>>>) -> Result<Self> {
        let peer = source.peer.clone();
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(Status {
            plan: Some(source.plan.clone()),
            busy: true,
            message: source.credit.clone(),
            ..Status::default()
        }));
        let player = Arc::new(Mutex::new(None));
        let cancel = Arc::new(AtomicBool::new(false));
        let explicit_stop = Arc::new(AtomicBool::new(false));
        let natural_completion = Arc::new(AtomicBool::new(false));
        let (shared, output, canceled) = (state.clone(), player.clone(), cancel.clone());
        let (requested_stop, completed) = (explicit_stop.clone(), natural_completion.clone());
        std::thread::Builder::new()
            .name("bluefin-public-player".into())
            .spawn(move || {
                let failed = |message: String, retired: bool| {
                    let retired = retire_peer(source.peer.as_ref()).is_ok() && retired;
                    let mut state = shared.lock().unwrap();
                    state.plan = None;
                    state.busy = false;
                    state.message = message;
                    state.finished = retired;
                    state.cleanup_acknowledged = retired;
                };
                if let Some(previous) = previous {
                    if let Err(error) = await_previous(&previous, &canceled) {
                        failed(error, true);
                        return;
                    }
                }
                if canceled.load(Ordering::Acquire) {
                    failed("Playback stopped".into(), true);
                    return;
                }
                let native = match Player::start_public(&source, canceled.clone()) {
                    Ok(native) => Arc::new(native),
                    Err(error) => {
                        failed(error.message, error.retired);
                        return;
                    }
                };
                *output.lock().unwrap() = Some(native.clone());
                if canceled.load(Ordering::Acquire) {
                    native.stop();
                }
                let mut deadline = None;
                let mut natural_end = false;
                let mut receipts = Vec::new();
                loop {
                    match rx.recv_timeout(Duration::from_millis(40)) {
                        Ok(Command::Pause(paused)) => native.command(mpv::Command::Pause(paused)),
                        Ok(Command::Seek(position))
                            if !source.plan.live && position.is_finite() =>
                        {
                            native.command(mpv::Command::Seek(position.max(0.0)))
                        }
                        Ok(Command::Volume(volume)) if volume.is_finite() => {
                            native.command(mpv::Command::Volume(volume.clamp(0.0, 100.0)))
                        }
                        Ok(Command::StopReceipt(receipt)) => {
                            receipts.push(receipt);
                            canceled.store(true, Ordering::Release);
                            native.stop();
                        }
                        Ok(Command::Stop | Command::Logout)
                        | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            canceled.store(true, Ordering::Release);
                            native.stop();
                        }
                        Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    let sample = native.snapshot();
                    if sample.eof && !sample.failed && !canceled.load(Ordering::Acquire) {
                        natural_end = true;
                    }
                    if sample.failed || sample.eof {
                        canceled.store(true, Ordering::Release);
                        native.stop();
                    }
                    if canceled.load(Ordering::Acquire) {
                        let limit = deadline
                            .get_or_insert_with(|| Instant::now() + Duration::from_secs(15));
                        if native.stopped() || Instant::now() >= *limit {
                            let result = native.cleanup_receipt();
                            for receipt in receipts {
                                let _ = receipt.send(result.clone());
                            }
                            let message = sample.error.unwrap_or_else(|| {
                                result
                                    .as_ref()
                                    .err()
                                    .cloned()
                                    .unwrap_or_else(|| "Playback stopped".into())
                            });
                            *output.lock().unwrap() = None;
                            failed(message, result.is_ok());
                            if natural_end
                                && !sample.failed
                                && result.is_ok()
                                && !requested_stop.load(Ordering::Acquire)
                            {
                                completed.store(true, Ordering::Release);
                            }
                            return;
                        }
                    }
                    let mut state = shared.lock().unwrap();
                    state.position = sample.position;
                    state.duration = sample.duration;
                    state.paused = sample.paused;
                    state.busy = !sample.loaded;
                    if let Some(error) = sample.error {
                        state.message = error;
                    }
                }
            })
            .map_err(|_| {
                let _ = retire_peer(peer.as_ref());
                "Could not start the public player"
            })?;
        Ok(Self {
            tx,
            state,
            player,
            cancel,
            explicit_stop,
            natural_completion,
            peer,
        })
    }
    pub fn peer_active(&self) -> bool {
        self.peer.as_ref().is_none_or(|peer| peer.active())
    }
    /// Consumed once, and only after an actual EOF and acknowledged decoder cleanup.
    pub fn take_natural_completion(&self) -> bool {
        self.natural_completion.swap(false, Ordering::AcqRel)
            && !self.explicit_stop.load(Ordering::Acquire)
            && self.snapshot().cleanup_acknowledged
    }
    pub fn snapshot(&self) -> Status {
        self.state.lock().unwrap().clone()
    }
    pub fn frame(&self) -> Option<mpv::Frame> {
        self.player
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|player| player.frame())
    }
    pub fn diagnostics(&self) -> Option<mpv::Snapshot> {
        self.player
            .lock()
            .unwrap()
            .as_ref()
            .map(|player| player.snapshot())
    }
    pub fn send(&self, command: Command) {
        if matches!(
            &command,
            Command::Stop | Command::StopReceipt(_) | Command::Logout
        ) {
            self.explicit_stop.store(true, Ordering::Release);
            self.natural_completion.store(false, Ordering::Release);
            self.cancel.store(true, Ordering::Release);
            if let Some(peer) = &self.peer {
                peer.stop();
            }
            if let Some(player) = self.player.lock().unwrap().as_ref() {
                player.stop();
            }
        }
        let _ = self.tx.send(command);
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.send(Command::Stop);
    }
}
fn retire_peer(peer: Option<&Arc<crate::desktop_peer_audio::Output>>) -> Result<()> {
    if let Some(peer) = peer {
        peer.stop();
        let deadline = Instant::now() + Duration::from_secs(12);
        while !peer.stopped() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        peer.cleanup_receipt()?;
    }
    Ok(())
}
fn await_previous(previous: &mpsc::Receiver<Result<()>>, cancel: &AtomicBool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Playback was canceled".into());
        }
        match previous.recv_timeout(Duration::from_millis(40)) {
            Ok(result) => return result,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("Previous playback cleanup was not confirmed".into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= deadline => {
                return Err("Previous playback cleanup timed out".into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_stop_cancels_queued_eof_and_cleanup_is_required_for_advance() {
        let (tx, _rx) = mpsc::channel();
        let service = Service {
            tx,
            state: Arc::new(Mutex::new(Status {
                finished: true,
                cleanup_acknowledged: true,
                ..Status::default()
            })),
            player: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicBool::new(false)),
            explicit_stop: Arc::new(AtomicBool::new(false)),
            natural_completion: Arc::new(AtomicBool::new(true)),
            peer: None,
        };
        assert!(service.take_natural_completion());
        assert!(!service.take_natural_completion());
        service.natural_completion.store(true, Ordering::Release);
        service.state.lock().unwrap().cleanup_acknowledged = false;
        assert!(!service.take_natural_completion());
        service.state.lock().unwrap().cleanup_acknowledged = true;
        service.natural_completion.store(true, Ordering::Release);
        service.send(Command::Stop);
        assert!(!service.take_natural_completion());
        assert!(service.cancel.load(Ordering::Acquire));
    }
    #[test]
    fn public_sources_accept_only_shared_channel_identities() {
        for channel in bluefin_catalog::public_live::CHANNELS {
            let source = Source::live(channel.id).unwrap();
            assert_eq!(source.plan.url.as_str(), channel.stream_url);
            assert!(source.plan.live && source.plan.hls);
            assert!(!source.plan.item.id.is_nil());
            assert_eq!(source.plan.media_source, channel.id);
            assert_ne!(
                source.plan.item.id,
                Source::live(channel.id).unwrap().plan.item.id
            );
            assert_eq!(source.credit, channel.credit);
        }
        assert!(Source::live("https://example.invalid/live.m3u8").is_err());
        assert!(Source::live("public-live-ebs?token=private").is_err());
    }
    #[test]
    fn reviewed_plan_keeps_provider_and_occurrence_identity_separate() {
        let request=bluefin_catalog::free_libraries::Request::parse(&serde_json::json!({"operation":"freeLibraryPlan",
            "sourceId":"blender","itemId":"sample-bunny","country":"unselected","enabled":true,"freeLibrariesEnabled":true,"action":"play"})).unwrap();
        let plan = bluefin_catalog::free_libraries::local_response(&request)
            .unwrap()
            .unwrap();
        let first = Source::library(&plan).unwrap();
        let second = Source::library(&plan).unwrap();
        assert_eq!(first.plan.media_source, "blender|sample-bunny");
        assert_ne!(first.plan.item.id, second.plan.item.id);
        assert_ne!(first.plan.play_session, second.plan.play_session);
        assert!(!first.plan.live);
        assert!(first.plan.live_stream.is_none());
        assert!(first.credit.contains("Creative Commons"));
        let mut changed = plan.clone();
        changed["itemId"] = "another-title".into();
        assert!(Source::library(&changed).is_err());
        changed = plan;
        changed["item"]["permittedActions"] = serde_json::json!(["openSource"]);
        assert!(Source::library(&changed).is_err());
    }
    #[test]
    fn previous_failure_and_cancellation_never_admit_another_decoder() {
        let (tx, rx) = mpsc::channel();
        tx.send(Err("unconfirmed".into())).unwrap();
        assert_eq!(
            await_previous(&rx, &AtomicBool::new(false)),
            Err("unconfirmed".into())
        );
        let (_tx, rx) = mpsc::channel();
        assert!(await_previous(&rx, &AtomicBool::new(true)).is_err());
        let (tx, rx) = mpsc::channel();
        drop(tx);
        assert!(await_previous(&rx, &AtomicBool::new(false)).is_err());
    }
    #[test]
    fn directory_and_explicit_playlist_channels_keep_exact_public_identity_and_live_behavior() {
        use serde_json::json;
        let channel = json!({"id":format!("public-live-iptv-{}", "a".repeat(24)), "name":"Public fixture",
            "description":"Public broadcaster", "streamUrl":"https://media.example.org/live/index.m3u8",
            "sourceUrl":"https://broadcaster.example.org/", "licenseUrl":bluefin_catalog::public_live_directory::RIGHTS_URL,
            "credit":"Rights remain with the broadcaster.", "country":"US", "categories":["news"]});
        let source = Source::directory(&channel).unwrap();
        assert!(source.plan.live && source.plan.hls);
        assert_eq!(source.plan.item.kind, "TvChannel");
        assert_eq!(source.plan.media_source, channel["id"].as_str().unwrap());
        assert!(source.plan.live_stream.is_none() && source.peer.is_none());
        let mut invalid = channel.clone();
        invalid["streamUrl"] = "https://media.example.org/live/index.m3u8?token=private".into();
        assert!(Source::directory(&invalid).is_err());
        let plan = json!({"schema":1,"sourceId":"custom-fixture","itemId":"entry-fixture",
            "streamUrl":"https://media.example.org/live/index.m3u8","mimeType":"application/vnd.apple.mpegurl",
            "item":{"sourceId":"custom-fixture","id":"entry-fixture","title":"My explicit public playlist",
                "kind":"tvChannel","description":"","attribution":"Publisher","sourceUrl":"https://media.example.org/",
                "license":{"label":"Broadcaster terms","url":"https://media.example.org/terms"},
                "permittedActions":["play","openSource"]}});
        let output = Source::library(&plan).unwrap();
        assert_eq!(output.plan.item.kind, "TvChannel");
        assert!(output.plan.live && output.plan.hls && output.plan.live_stream.is_none());
    }
}
