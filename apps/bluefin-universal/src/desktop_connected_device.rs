//! Presentation of the current library installation's own peer controls.
//! The account owner admits every fixed-route request; closing this window
//! retires presentation only and never pauses or revokes the remote mesh.
use crate::{
    desktop_device_links_view::CodeWindow,
    device_link_journal::{Phase, hex},
    mesh_protocols,
    protocol::{Result, Session},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui;
use mesh_connect::device_link::Peer;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read as _;
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub(crate) enum Command {
    Status,
    Issue(CodeWindow),
    Claim(String),
    Close,
    Resume,
    ClearExpired,
    CancelPending,
    Remove([u8; 32]),
    Protocols(mesh_protocols::Command),
}
impl Command {
    pub(crate) fn body(self) -> Result<Value> {
        let body = match self {
            Self::Status => json!({"action":"status"}),
            Self::Issue(window) => json!({"action":"issue","lifetimeSeconds":window.seconds()}),
            Self::Claim(code) if !code.trim().is_empty() && code.len() <= 3072 => {
                json!({"action":"claim","code":code.trim()})
            }
            Self::Claim(_) => return Err("Enter a bounded Bluefin device link code.".into()),
            Self::Close => json!({"action":"close"}),
            Self::Resume => json!({"action":"resume"}),
            Self::ClearExpired => json!({"action":"clearExpired"}),
            Self::CancelPending => json!({"action":"cancelPending"}),
            Self::Remove(endpoint) if endpoint != [0; 32] => {
                json!({"action":"remove","endpoint":endpoint})
            }
            Self::Remove(_) => return Err("Select a saved peer.".into()),
            Self::Protocols(command) => {
                json!({"action":"protocols","command":protocol_body(command)})
            }
        };
        if serde_json::to_vec(&body)
            .map_err(|_| "The device command is invalid.")?
            .len()
            > 60_000
        {
            return Err("The device command exceeds its limit.".into());
        }
        Ok(body)
    }
}
fn protocol_body(command: mesh_protocols::Command) -> Value {
    use mesh_protocols::Command as C;
    match command {
        C::Refresh => json!({"action":"refresh"}),
        C::NetworkChanged => json!({"action":"networkChanged"}),
        C::Pause => json!({"action":"pause"}),
        C::Resume => json!({"action":"resume"}),
        C::ClearReceived => json!({"action":"clearReceived"}),
        C::CancelReceive => json!({"action":"cancelReceive"}),
        C::GroupCreate { label, peers } => {
            json!({"action":"groupCreate","label":label,"peers":peers})
        }
        C::GroupJoin { label, code, peers } => {
            json!({"action":"groupJoin","label":label,"code":code,"peers":peers})
        }
        C::GroupLeave { topic } => json!({"action":"groupLeave","topic":topic}),
        C::Notify { topic, change } => json!({"action":"notify","topic":topic,"change":change}),
        C::Import { label, data } => json!({"action":"import","label":label,"data":data}),
        C::Share { hash, peer } => json!({"action":"share","hash":hash,"peer":peer}),
        C::Receive { code } => json!({"action":"receive","code":code}),
        C::Revoke { grant } => json!({"action":"revoke","grant":grant}),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    peers: Vec<Peer>,
    state: String,
    code: Option<String>,
    expires_at_unix_ms: Option<u64>,
    error: Option<String>,
    issuing: bool,
    pending_phase: Option<Phase>,
    can_cancel_pending: bool,
    protocols: mesh_protocols::View,
}
fn valid_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn valid_label(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 160 && !value.chars().any(char::is_control)
}
impl Snapshot {
    fn parse(value: Value) -> Result<Self> {
        let value: Self = serde_json::from_value(value)
            .map_err(|_| "The library device returned invalid state.")?;
        value.validate()?;
        Ok(value)
    }
    fn validate(&self) -> Result<()> {
        let bad = || "The library device returned invalid state.".to_string();
        let peers = self
            .peers
            .iter()
            .map(|p| hex(&p.endpoint_id))
            .collect::<BTreeSet<_>>();
        if self.peers.len() > 64
            || peers.len() != self.peers.len()
            || self
                .peers
                .iter()
                .any(|p| p.endpoint_id == [0; 32] || p.certificate_sha256 == [0; 32])
            || !matches!(
                self.state.as_str(),
                "unlinked" | "linked" | "linking" | "reconnecting" | "expired" | "waiting"
            )
            || self.error.as_ref().is_some_and(|s| s.len() > 4096)
            || (self.can_cancel_pending && self.pending_phase != Some(Phase::Preparing))
            || self.code.as_ref().is_some_and(|code| {
                code.is_empty()
                    || code.len() > 3072
                    || !self.issuing
                    || self.state != "waiting"
                    || self.expires_at_unix_ms.is_none()
            })
        {
            return Err(bad());
        }
        let mesh = &self.protocols;
        if mesh.max_import_bytes != mesh_protocols::MAX_IMPORT_BYTES
            || mesh.groups.len() > 32
            || mesh.imports.len() > 128
            || mesh.shares.len() > 1024
            || mesh.events.len() > 256
            || mesh.error.len() > 4096
            || mesh.received_bytes > 4 * 1024 * 1024
        {
            return Err(bad());
        }
        let mut topics = BTreeSet::new();
        for group in &mesh.groups {
            if !valid_id(&group.topic)
                || !topics.insert(&group.topic)
                || group.code != format!("BFG1-{}", group.topic)
                || !valid_label(&group.label)
                || group.peers.len() > 64
                || group.peers.iter().collect::<BTreeSet<_>>().len() != group.peers.len()
                || group.peers.iter().any(|id| !peers.contains(id))
            {
                return Err(bad());
            }
        }
        for blob in &mesh.imports {
            if !valid_id(&blob.hash)
                || !valid_label(&blob.label)
                || blob.bytes == 0
                || blob.bytes > mesh_protocols::MAX_IMPORT_BYTES
            {
                return Err(bad());
            }
        }
        for grant in &mesh.shares {
            if !valid_id(&grant.grant)
                || !peers.contains(&grant.peer)
                || !valid_label(&grant.label)
                || grant.bytes > 4 * 1024 * 1024
                || !grant.code.starts_with("BFB1-")
                || grant.code.len() > 8192
            {
                return Err(bad());
            }
        }
        if let Some(status) = &mesh.status {
            if status.peers.len() > 64
                || status.topics.len() > 32
                || status.grants.len() > 1024
                || status.max_blob_bytes > 4 * 1024 * 1024
                || status.owned_blobs > 128
                || status.cache_blobs > 128
                || status.peers.iter().any(|p| {
                    !self.peers.contains(&p.route.peer)
                        || p.last_error.as_ref().is_some_and(|s| s.len() > 4096)
                })
            {
                return Err(bad());
            }
        }
        if let Some(received) = &mesh.received {
            if !valid_id(&received.hash)
                || !peers.contains(&received.sender)
                || received.bytes > 4 * 1024 * 1024
                || received.data.len() > (4 * 1024 * 1024usize).div_ceil(3) * 4
            {
                return Err(bad());
            }
            let bytes = STANDARD.decode(&received.data).map_err(|_| bad())?;
            if bytes.len() != received.bytes || STANDARD.encode(bytes) != received.data {
                return Err(bad());
            }
        }
        Ok(())
    }
}

struct Reply {
    snapshot: Result<Snapshot>,
    original_error: Option<String>,
}
#[derive(Default)]
pub(crate) struct View {
    open: bool,
    owner: Option<crate::mesh::ConnectedLibraryOwner>,
    live: Arc<AtomicBool>,
    pending: Option<mpsc::Receiver<Reply>>,
    snapshot: Option<Snapshot>,
    next_poll: Option<Instant>,
    code: String,
    code_window: CodeWindow,
    error: String,
    removal: Option<Peer>,
    protocols: crate::desktop_device_links_view::View,
    qr: Option<(String, bool, egui::TextureHandle)>,
    image_picker: Option<mpsc::Receiver<Result<Option<Vec<u8>>>>>,
}
impl Drop for View {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Release);
    }
}
impl View {
    pub(crate) fn toggle(&mut self, session: &Session) -> Result<()> {
        if self.open {
            self.retire();
            return Ok(());
        }
        let owner = crate::mesh::capture_connected_library(session)?;
        self.owner = Some(owner);
        self.live = Arc::new(AtomicBool::new(true));
        self.open = true;
        self.error.clear();
        Ok(())
    }
    pub(crate) fn retire(&mut self) {
        self.live.store(false, Ordering::Release);
        if let Some(received) = self
            .snapshot
            .as_mut()
            .and_then(|value| value.protocols.received.as_mut())
        {
            zeroize::Zeroize::zeroize(&mut received.data);
        }
        *self = Self::default();
    }
    fn send(&mut self, ctx: &egui::Context, command: Command) {
        if self.pending.is_some() || !self.open {
            return;
        }
        let Some(owner) = self.owner.clone().filter(|owner| owner.current()) else {
            self.retire();
            return;
        };
        let recover = !matches!(&command, Command::Status);
        let body = match command.body() {
            Ok(body) => body,
            Err(error) => {
                self.error = error;
                return;
            }
        };
        let (send, receive) = mpsc::sync_channel(1);
        self.pending = Some(receive);
        self.next_poll = Some(Instant::now() + Duration::from_secs(2));
        self.error.clear();
        let live = self.live.clone();
        let ctx = ctx.clone();
        if std::thread::Builder::new()
            .name("bluefin-library-device".into())
            .spawn(move || {
                if !live.load(Ordering::Acquire) || !owner.current() {
                    return;
                }
                let mut snapshot = owner.request(body).and_then(Snapshot::parse);
                let original_error = snapshot.as_ref().err().cloned();
                if snapshot.is_err() && recover && live.load(Ordering::Acquire) && owner.current() {
                    // A failed mutation may have reached the server. Reconcile
                    // once; never repeat the user's mutation automatically.
                    snapshot = owner
                        .request(json!({"action":"status"}))
                        .and_then(Snapshot::parse);
                }
                if live.load(Ordering::Acquire) && owner.current() {
                    let _ = send.send(Reply {
                        snapshot,
                        original_error,
                    });
                    ctx.request_repaint();
                }
            })
            .is_err()
        {
            self.pending = None;
            self.error = "The library device worker could not start.".into();
        }
    }
    pub(crate) fn window(&mut self, ctx: &egui::Context, session: Option<&Session>) {
        if self
            .owner
            .as_ref()
            .is_some_and(|owner| session.is_none_or(|session| !owner.matches(session)))
        {
            self.retire();
        }
        if !self.open {
            return;
        }
        if let Some(result) = self.image_picker.as_ref().map(mpsc::Receiver::try_recv) {
            match result {
                Ok(result) => {
                    self.image_picker = None;
                    match result {
                        Ok(Some(bytes)) => match crate::desktop_device_links::image(&bytes) {
                            Ok(code) => self.code = code,
                            Err(error) => self.error = error,
                        },
                        Ok(None) => (),
                        Err(error) => self.error = error,
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.image_picker = None;
                    self.error = "The QR image picker closed.".into();
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        if let Some(result) = self.pending.as_ref().map(mpsc::Receiver::try_recv) {
            match result {
                Ok(reply) => {
                    self.pending = None;
                    match reply.snapshot {
                        Ok(value) => self.snapshot = Some(value),
                        Err(error) => self.error = error,
                    };
                    if let Some(error) = reply.original_error {
                        self.error = error;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.error = "The library device request stopped.".into();
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        if self.pending.is_none()
            && !self.protocols.picking()
            && self.image_picker.is_none()
            && !ctx.memory(|memory| memory.focused().is_some())
            && self
                .snapshot
                .as_ref()
                .is_none_or(|s| s.protocols.received.is_none())
            && self.next_poll.is_none_or(|due| Instant::now() >= due)
        {
            self.send(ctx, Command::Status);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        let mut open = self.open;
        egui::Window::new("Connected library device")
            .id(egui::Id::new("connected-library-device"))
            .open(&mut open)
            .default_width(640.0)
            .max_width(760.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("connected-library-device-content")
                    .max_height(ctx.content_rect().height() * 0.8)
                    .show(ui, |ui| self.show(ui));
            });
        if !open {
            self.retire();
        }
    }
    fn show(&mut self, ui: &mut egui::Ui) {
        ui.label("Manage the Bluefin installation hosting your current library.");
        ui.small("Administrator access is required. Closing this window leaves its peers, sharing and mesh active.");
        let ready =
            self.pending.is_none() && !self.protocols.picking() && self.image_picker.is_none();
        if !self.error.is_empty() {
            ui.label(&self.error);
        }
        ui.horizontal(|ui| {
            if self.pending.is_some() {
                ui.spinner();
            }
            if ui
                .add_enabled(ready, egui::Button::new("Refresh library device"))
                .clicked()
            {
                self.send(ui.ctx(), Command::Status);
            }
        });
        let Some(mut snapshot) = self.snapshot.take() else {
            return;
        };
        ui.label(format!("Connection state: {}", snapshot.state));
        if let Some(error) = &snapshot.error {
            ui.label(error);
        }
        if let Some(code) = &snapshot.code {
            self.show_qr(ui, code);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Copy device code").clicked() {
                    ui.ctx().copy_text(code.clone());
                }
                if ui
                    .add_enabled(ready, egui::Button::new("Close device code"))
                    .clicked()
                {
                    self.send(ui.ctx(), Command::Close);
                }
            });
            if let Some(expiry) = snapshot.expires_at_unix_ms {
                ui.small(format!(
                    "Expires in {} seconds",
                    expiry.saturating_sub(crate::desktop_device_links::now_ms().unwrap_or(expiry))
                        / 1000
                ));
            }
        } else if snapshot.pending_phase.is_none() && !snapshot.issuing {
            self.code_window.picker(ui, "library-device-code-window", ready);
            if ui
                .add_enabled(ready, egui::Button::new("Create library device code"))
                .clicked()
            {
                self.send(ui.ctx(), Command::Issue(self.code_window));
            }
        }
        if snapshot.pending_phase.is_some() {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(ready, egui::Button::new("Resume saved link"))
                    .clicked()
                {
                    self.send(ui.ctx(), Command::Resume);
                }
                if snapshot.can_cancel_pending
                    && ui
                        .add_enabled(ready, egui::Button::new("Cancel unconfirmed link"))
                        .clicked()
                {
                    self.send(ui.ctx(), Command::CancelPending);
                }
                if snapshot.state == "expired"
                    && snapshot.pending_phase != Some(Phase::Acknowledging)
                    && ui
                        .add_enabled(ready, egui::Button::new("Clear expired request"))
                        .clicked()
                {
                    self.send(ui.ctx(), Command::ClearExpired);
                }
            });
        } else if !snapshot.issuing {
            ui.add_enabled_ui(ready, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.code)
                        .password(true)
                        .char_limit(3072)
                        .hint_text("Device link code from another installation"),
                );
                if ui.button("Import device QR image…").clicked() {
                    self.pick_image();
                }
                if ui
                    .add_enabled(
                        !self.code.trim().is_empty(),
                        egui::Button::new("Link library device to this peer"),
                    )
                    .clicked()
                {
                    self.send(ui.ctx(), Command::Claim(self.code.clone()));
                }
            });
        }
        ui.heading("Saved library-device peers");
        for peer in &snapshot.peers {
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::desktop_device_links::label(peer));
                ui.small(format!("PQ {}", &hex(&peer.certificate_sha256)[..16]));
                if ui
                    .add_enabled(
                        ready && !snapshot.issuing && snapshot.pending_phase.is_none(),
                        egui::Button::new("Remove peer…"),
                    )
                    .clicked()
                {
                    self.removal = Some(*peer);
                }
            });
        }
        if let Some(peer) = self.removal {
            if !snapshot.peers.contains(&peer) {
                self.removal = None;
            } else {
                ui.group(|ui| {
                    ui.label(format!(
                        "Remove {} and its future sharing permissions from the library device?",
                        crate::desktop_device_links::label(&peer)
                    ));
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(ready, egui::Button::new("Remove this peer"))
                            .clicked()
                        {
                            self.removal = None;
                            self.send(ui.ctx(), Command::Remove(peer.endpoint_id));
                        }
                        if ui.button("Keep peer").clicked() {
                            self.removal = None;
                        }
                    });
                });
            }
        }
        let mut local = crate::desktop_device_links::Snapshot {
            peers: snapshot.peers.clone(),
            protocols: std::mem::take(&mut snapshot.protocols),
            ..Default::default()
        };
        let commands = self
            .protocols
            .remote_protocols(ui, &local, ready && self.pending.is_none());
        snapshot.protocols = std::mem::take(&mut local.protocols);
        for command in commands {
            self.send(ui.ctx(), Command::Protocols(command));
        }
        self.snapshot = Some(snapshot);
    }
    fn show_qr(&mut self, ui: &mut egui::Ui, code: &str) {
        let dark = ui.visuals().dark_mode;
        if self
            .qr
            .as_ref()
            .is_none_or(|(old, theme, _)| old != code || *theme != dark)
        {
            let result = (|| {
                let invite = mesh_connect::ConnectInvite::parse_at(
                    code,
                    crate::desktop_device_links::now_ms()?,
                )
                .map_err(|_| "The device code expired.")?;
                invite
                    .require_service(mesh_connect::device_link::SERVICE)
                    .map_err(|_| "The library returned another code type.")?;
                let theme = if dark {
                    mesh_connect::QrTheme::bluefin_dark()
                } else {
                    mesh_connect::QrTheme::bluefin_light()
                };
                let bytes = mesh_connect::qr_png(&invite, &theme)
                    .map_err(|_| "The device QR could not be rendered.")?;
                let image = image::load_from_memory(&bytes)
                    .map_err(|_| "The device QR image is invalid.")?
                    .to_rgba8();
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_raw(),
                );
                Ok::<_, String>(ui.ctx().load_texture(
                    "library-device-qr",
                    image,
                    egui::TextureOptions::NEAREST,
                ))
            })();
            match result {
                Ok(texture) => self.qr = Some((code.into(), dark, texture)),
                Err(error) => {
                    self.qr = None;
                    ui.label(error);
                }
            }
        }
        if let Some((_, _, texture)) = &self.qr {
            ui.add(egui::Image::new(texture).fit_to_exact_size(egui::vec2(320.0, 320.0)));
        }
    }
    fn pick_image(&mut self) {
        if self.image_picker.is_some() {
            return;
        }
        let (send, receive) = mpsc::sync_channel(1);
        self.image_picker = Some(receive);
        std::thread::spawn(move || {
            let result = (|| {
                let Some(path) = crate::desktop_device_links_view::dialog(false)? else {
                    return Ok(None);
                };
                let file = std::fs::File::open(path)
                    .map_err(|_| "The selected image could not be opened.")?;
                let metadata = file
                    .metadata()
                    .map_err(|_| "The selected image is unavailable.")?;
                if !metadata.is_file() || metadata.len() > 8 * 1024 * 1024 {
                    return Err("Choose a QR image up to 8 MiB.".into());
                }
                let mut bytes = Vec::new();
                file.take(8 * 1024 * 1024 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| "The selected image could not be read.")?;
                if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
                    return Err("Choose a QR image up to 8 MiB.".into());
                }
                Ok(Some(bytes))
            })();
            let _ = send.send(result);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot() -> Value {
        json!({"peers":[{"endpoint_id":vec![1u8;32],"certificate_sha256":vec![2u8;32]}],"state":"linked","code":null,"expiresAtUnixMs":null,"error":null,"issuing":false,"pendingPhase":null,"canCancelPending":false,"protocols":mesh_protocols::View::default()})
    }
    #[test]
    fn strict_common_commands_keep_exact_recipients_and_bound_imports() {
        let value = Command::Protocols(mesh_protocols::Command::Share {
            hash: "03".repeat(32),
            peer: "01".repeat(32),
        })
        .body()
        .unwrap();
        assert_eq!(value["command"]["peer"], "01".repeat(32));
        assert!(
            serde_json::from_value::<mesh_protocols::Command>(value["command"].clone()).is_ok()
        );
        let value = Command::Protocols(mesh_protocols::Command::Import {
            label: "file".into(),
            data: STANDARD.encode(vec![7; 32768]),
        })
        .body()
        .unwrap();
        assert!(serde_json::to_vec(&value).unwrap().len() < 60_000);
        assert!(
            Command::Protocols(mesh_protocols::Command::Import {
                label: "file".into(),
                data: "A".repeat(60_000)
            })
            .body()
            .is_err()
        );
        assert!(Command::Claim("x".repeat(3073)).body().is_err());
    }
    #[test]
    fn malformed_rosters_and_preview_senders_are_rejected_before_rendering() {
        let mut value = snapshot();
        value["protocols"]["groups"] = json!([{"topic":"03".repeat(32),"code":format!("BFG1-{}","03".repeat(32)),"label":"Scope","peers":["ff".repeat(32)]}]);
        assert!(Snapshot::parse(value).is_err());
        let mut value = snapshot();
        value["protocols"]["received"] =
            json!({"hash":"04".repeat(32),"sender":"x","bytes":0,"data":""});
        assert!(Snapshot::parse(value).is_err());
        let mut value = snapshot();
        value["protocols"]["received"] =
            json!({"hash":"04".repeat(32),"sender":"01".repeat(32),"bytes":0,"data":""});
        assert!(Snapshot::parse(value).is_ok());
    }
    #[test]
    fn retiring_window_discards_delayed_results_without_a_remote_command() {
        let mut view = View::default();
        view.open = true;
        view.live = Arc::new(AtomicBool::new(true));
        let lease = view.live.clone();
        let (send, receive) = mpsc::sync_channel(1);
        view.pending = Some(receive);
        view.retire();
        assert!(!lease.load(Ordering::Acquire));
        assert!(!view.open);
        assert!(
            send.send(Reply {
                snapshot: Snapshot::parse(snapshot()),
                original_error: None
            })
            .is_err()
        );
    }
    #[test]
    fn old_http_or_fixture_session_cannot_capture_the_control_lane() {
        let session = Session {
            base: url::Url::parse("https://example.invalid/").unwrap(),
            token: "unowned-fixture".into(),
            user: uuid::Uuid::nil(),
        };
        assert!(crate::mesh::capture_connected_library(&session).is_err());
    }
}
