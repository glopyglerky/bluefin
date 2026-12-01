//! Native desktop presentation for the shared standalone device-link owner.
use crate::{
    desktop_device_links::{self, Command, Controller, Snapshot},
    device_link_journal::Phase,
    protocol::Result,
};
use eframe::egui;
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::mpsc,
};

#[derive(Default)]
pub struct View {
    pub open: bool,
    controller: Option<Controller>,
    code: String,
    error: String,
    qr: Option<(String, bool, egui::TextureHandle)>,
    logo: Option<(bool, egui::TextureHandle)>,
    picker: Option<mpsc::Receiver<Result<Picked>>>,
    audio_file: Option<PathBuf>,
    audio_peer: Option<mesh_connect::device_link::Peer>,
    audio_code: String,
    seen_output: Option<String>,
}
enum Picked {
    Canceled,
    Image(Vec<u8>),
    Audio(PathBuf),
    Save(PathBuf, String, Vec<u8>),
}
impl View {
    pub fn cancel_audio(&mut self) {
        if let Some(owner) = &self.controller {
            owner.cancel_audio();
            if let Some(output) = owner.snapshot().song_output {
                output.stop();
            }
        }
    }
    pub fn take_song_output(
        &mut self,
    ) -> Option<std::sync::Arc<crate::desktop_peer_audio::Output>> {
        let output = self.controller.as_ref()?.snapshot().song_output?;
        if !output.active() || self.seen_output.as_deref() == Some(output.id()) {
            return None;
        }
        self.seen_output = Some(output.id().to_owned());
        Some(output)
    }
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }
    fn send(&mut self, command: Command) {
        self.error.clear();
        if let Some(owner) = &self.controller {
            if let Err(error) = owner.send(command) {
                self.error = error;
            }
        }
    }
    pub fn window(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        if self.controller.is_none() {
            match Controller::start() {
                Ok(owner) => self.controller = Some(owner),
                Err(error) => self.error = error,
            }
        }
        let snapshot = self
            .controller
            .as_ref()
            .map(Controller::snapshot)
            .unwrap_or_default();
        self.poll_picker(&snapshot);
        let mut open = self.open;
        egui::Window::new("Bluefin Connect")
            .id(egui::Id::new("standalone-device-links"))
            .open(&mut open)
            .default_width(620.0)
            .max_width(700.0)
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("device-links-content")
                    .max_height(ctx.content_rect().height() * 0.8)
                    .show(ui, |ui| self.show(ui, &snapshot));
            });
        self.open = open;
    }
    fn show(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot) {
        ui.label("Link this Bluefin instance directly with another device.");
        ui.small("Each connection identifies one device. Sharing media remains an explicit choice for that device.");
        if !snapshot.loaded {
            if snapshot.busy {
                ui.spinner();
                ui.label("Opening this device's protected identity…");
            } else if ui.button("Retry device storage").clicked() {
                self.controller = None;
            }
            if !snapshot.error.is_empty() {
                ui.label(&snapshot.error);
            }
            if !self.error.is_empty() {
                ui.label(&self.error);
            }
            return;
        }
        let ready = !snapshot.busy && self.picker.is_none();
        let appearance = ui.visuals().dark_mode;
        if let Some(invite) = &snapshot.invitation {
            if let Ok(code) = invite.to_code() {
                if self
                    .qr
                    .as_ref()
                    .is_none_or(|(old, dark, _)| old != &code || *dark != appearance)
                {
                    let theme = if appearance {
                        mesh_connect::QrTheme::bluefin_dark()
                    } else {
                        mesh_connect::QrTheme::bluefin_light()
                    };
                    match mesh_connect::qr_png(invite, &theme)
                        .map_err(|_| "The connection QR could not be rendered.".to_string())
                        .and_then(|bytes| texture(ui.ctx(), "bluefin-device-qr", &bytes))
                    {
                        Ok(texture) => self.qr = Some((code.clone(), appearance, texture)),
                        Err(error) => self.error = error,
                    }
                }
                if let Some((_, _, texture)) = &self.qr {
                    let side = ui.available_width().min(520.0).max(100.0);
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Image::new(texture).fit_to_exact_size(egui::vec2(side, side)));
                    });
                }
                ui.label("Scan this single-use code with the other device.");
                let remaining = invite
                    .expires_at_unix_ms
                    .saturating_sub(desktop_device_links::now_ms().unwrap_or(u64::MAX))
                    / 1000;
                ui.small(format!(
                    "Expires in {remaining} seconds. The fin returns after the link is saved."
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Copy code").clicked() {
                        ui.ctx().copy_text(code.clone());
                    }
                    if ui
                        .add_enabled(ready, egui::Button::new("Save QR image…"))
                        .clicked()
                    {
                        let theme = if appearance {
                            mesh_connect::QrTheme::bluefin_dark()
                        } else {
                            mesh_connect::QrTheme::bluefin_light()
                        };
                        match mesh_connect::qr_png(invite, &theme) {
                            Ok(bytes) => self.pick_save(code.clone(), bytes),
                            Err(_) => self.error = "The QR image could not be saved.".into(),
                        }
                    }
                    if ui
                        .add_enabled(ready, egui::Button::new("Close code"))
                        .clicked()
                    {
                        self.send(Command::Retire);
                    }
                });
            }
        } else {
            self.qr = None;
            if self
                .logo
                .as_ref()
                .is_none_or(|(dark, _)| *dark != appearance)
            {
                let bytes: &[u8] = if appearance {
                    include_bytes!("../assets/bluefin-connect-dark.png")
                } else {
                    include_bytes!("../assets/bluefin-connect-light.png")
                };
                match texture(ui.ctx(), "bluefin-connect-fin", bytes) {
                    Ok(texture) => self.logo = Some((appearance, texture)),
                    Err(error) => self.error = error,
                }
            }
            let can_issue = ready
                && snapshot.pending.is_none()
                && !snapshot.waiting_for_receipt
                && snapshot.shared_song.is_none()
                && snapshot.song_output.is_none();
            let mut clicked = false;
            if let Some((_, texture)) = &self.logo {
                let side = ui.available_width().min(420.0).max(100.0);
                ui.vertical_centered(|ui| {
                    clicked = ui
                        .add_enabled(
                            can_issue,
                            egui::Image::new(texture)
                                .fit_to_exact_size(egui::vec2(side, side))
                                .sense(egui::Sense::click()),
                        )
                        .on_hover_text("Create a single-use Bluefin connection code")
                        .clicked();
                });
            }
            if clicked {
                self.send(Command::Issue);
            }
            if snapshot.waiting_for_receipt {
                ui.label("The linked device is being saved. Waiting for its final receipt…");
            } else if ui
                .add_enabled(can_issue, egui::Button::new("Create connection code"))
                .clicked()
            {
                self.send(Command::Issue);
            }
        }
        if snapshot.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Finishing the device operation…");
            });
        }
        if let Some((phase, expires)) = snapshot.pending {
            ui.separator();
            ui.heading("Saved connection request");
            ui.label(match phase {
                Phase::Preparing => "The first receipt is not confirmed yet.",
                Phase::Confirming => "Waiting for the other device to save this link.",
                Phase::Acknowledging => {
                    "This device saved the link. Its final acknowledgement is pending."
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(ready, egui::Button::new("Resume saved request"))
                    .clicked()
                {
                    self.send(Command::Resume);
                }
                if desktop_device_links::now_ms().is_ok_and(|now| now >= expires)
                    && ui
                        .add_enabled(ready, egui::Button::new("Clear expired request"))
                        .clicked()
                {
                    self.send(Command::ClearExpired);
                }
            });
        }
        ui.separator();
        ui.heading("Use another device's code");
        let can_claim = ready
            && snapshot.invitation.is_none()
            && !snapshot.waiting_for_receipt
            && snapshot.shared_song.is_none()
            && snapshot.song_output.is_none();
        ui.add_enabled_ui(can_claim, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.code)
                    .password(true)
                    .char_limit(4096)
                    .hint_text("Paste a Bluefin code or connection link")
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.code.trim().is_empty(), egui::Button::new("Connect"))
                    .clicked()
                {
                    let code = std::mem::take(&mut self.code);
                    self.send(Command::Claim(code));
                }
                if ui.button("Import QR image…").clicked() {
                    self.pick_image(None);
                }
            });
            ui.small("You can also drop a QR image into this window.");
        });
        if can_claim {
            let files = ui.ctx().input(|input| input.raw.dropped_files.clone());
            if let Some(file) = files.first() {
                if files.len() != 1 {
                    self.error = "Choose one QR image at a time.".into();
                } else if let Some(path) = &file.path {
                    self.pick_image(Some(path.clone()));
                } else if let Some(bytes) = &file.bytes {
                    match desktop_device_links::image(bytes) {
                        Ok(code) => self.send(Command::Claim(code)),
                        Err(error) => self.error = error,
                    }
                }
            }
        }
        ui.separator();
        ui.heading("Linked devices");
        if snapshot.peers.is_empty() {
            ui.label("No devices linked yet.");
        }
        for peer in &snapshot.peers {
            ui.horizontal_wrapped(|ui| {
                ui.label(desktop_device_links::label(peer));
                if ui
                    .add_enabled(
                        ready
                            && snapshot.pending.is_none()
                            && snapshot.invitation.is_none()
                            && !snapshot.waiting_for_receipt,
                        egui::Button::new("Remove link"),
                    )
                    .clicked()
                {
                    self.send(Command::Forget(peer.endpoint_id));
                }
            });
        }
        self.audio(ui, snapshot, ready);
        ui.small("The installation identity stays on this computer, separate from library sign-in. A saved request resumes with the same identity and request ID.");
        if self.picker.is_some() {
            ui.label("Waiting for the file picker…");
        }
        if !snapshot.error.is_empty() {
            ui.label(&snapshot.error);
        }
        if !self.error.is_empty() {
            ui.label(&self.error);
        }
    }
    fn audio(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot, ready: bool) {
        ui.separator();
        ui.heading("Share a local song");
        ui.label("Choose an audio file and one linked recipient. The other device must preview the song and choose Play.");
        if self
            .audio_peer
            .is_some_and(|peer| !snapshot.peers.contains(&peer))
        {
            self.audio_peer = None;
        }
        let idle = ready
            && snapshot.pending.is_none()
            && snapshot.invitation.is_none()
            && !snapshot.waiting_for_receipt
            && snapshot.shared_song.is_none()
            && snapshot.song_output.is_none();
        egui::ComboBox::from_id_salt("peer-audio-recipient")
            .selected_text(
                self.audio_peer
                    .as_ref()
                    .map(desktop_device_links::label)
                    .unwrap_or_else(|| "Choose linked recipient".into()),
            )
            .show_ui(ui, |ui| {
                for peer in &snapshot.peers {
                    ui.selectable_value(
                        &mut self.audio_peer,
                        Some(*peer),
                        desktop_device_links::label(peer),
                    );
                }
            });
        if let Some(path) = &self.audio_file {
            ui.label(path.file_name().unwrap_or_default().to_string_lossy());
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(idle, egui::Button::new("Choose audio file…"))
                .clicked()
            {
                self.pick_audio();
            }
            if ui
                .add_enabled(
                    idle && self.audio_file.is_some() && self.audio_peer.is_some(),
                    egui::Button::new("Share song"),
                )
                .clicked()
            {
                if let (Some(path), Some(peer)) = (self.audio_file.clone(), self.audio_peer) {
                    self.send(Command::ShareSong { path, peer });
                }
            }
            if snapshot.busy && ui.button("Cancel audio preparation").clicked() {
                self.cancel_audio();
            }
        });
        ui.small("Only an explicitly imported, decodable audio file is shared. Provider streams and songs received from another device are not added to this file library.");
        if let Some(song) = &snapshot.shared_song {
            ui.label(format!(
                "{} → {}",
                song.item.title,
                desktop_device_links::label(&song.recipient)
            ));
            let seconds = song
                .expires
                .saturating_sub(desktop_device_links::now_ms().unwrap_or(u64::MAX))
                / 1000;
            ui.small(format!("This grant expires in {seconds} seconds."));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Copy song code").clicked() {
                    ui.ctx().copy_text(song.code.clone());
                }
                if ui
                    .add_enabled(ready, egui::Button::new("Stop sharing"))
                    .clicked()
                {
                    self.send(Command::RevokeSong(song.id.clone()));
                }
            });
        }
        ui.separator();
        ui.heading("Play a shared song");
        ui.add(
            egui::TextEdit::singleline(&mut self.audio_code)
                .password(true)
                .char_limit(8192)
                .hint_text("Paste a song code from a directly linked device")
                .desired_width(f32::INFINITY),
        );
        if ui
            .add_enabled(
                idle && !self.audio_code.trim().is_empty(),
                egui::Button::new("Preview song"),
            )
            .clicked()
        {
            let code = std::mem::take(&mut self.audio_code);
            self.send(Command::PreviewSong(code));
        }
        if let Some((item, peer)) = &snapshot.song_preview {
            ui.label(&item.title);
            ui.small(format!(
                "From {} · {} bytes",
                desktop_device_links::label(peer),
                item.byte_length
            ));
            if ui
                .add_enabled(idle, egui::Button::new("Play shared song"))
                .clicked()
            {
                self.send(Command::PlaySong);
            }
        }
        if let Some(output) = &snapshot.song_output {
            ui.label(format!("Playing {}", output.item.title));
            if ui.button("Stop shared song").clicked() {
                self.cancel_audio();
            }
        }
    }
    fn pick_audio(&mut self) {
        if self.picker.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.picker = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(
                audio_dialog().map(|path| path.map(Picked::Audio).unwrap_or(Picked::Canceled)),
            );
        });
    }
    fn pick_image(&mut self, path: Option<PathBuf>) {
        if self.picker.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.picker = Some(rx);
        std::thread::spawn(move || {
            let result = (|| -> Result<Picked> {
                let path = match path {
                    Some(path) => Some(path),
                    None => dialog(false)?,
                };
                let Some(path) = path else {
                    return Ok(Picked::Canceled);
                };
                let mut file = std::fs::File::open(path)
                    .map_err(|_| "The selected QR image could not be opened.")?;
                let metadata = file
                    .metadata()
                    .map_err(|_| "The selected image is unavailable.")?;
                if !metadata.is_file() || metadata.len() > 8 * 1024 * 1024 {
                    return Err("Choose a QR image smaller than 8 MiB.".into());
                }
                let mut bytes = Vec::new();
                (&mut file)
                    .take(8 * 1024 * 1024 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| "The selected QR image could not be read.")?;
                if bytes.len() > 8 * 1024 * 1024 {
                    return Err("Choose a QR image smaller than 8 MiB.".into());
                }
                Ok(Picked::Image(bytes))
            })();
            let _ = tx.send(result);
        });
    }
    fn pick_save(&mut self, code: String, bytes: Vec<u8>) {
        if self.picker.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.picker = Some(rx);
        std::thread::spawn(move || {
            let result = dialog(true).map(|path| match path {
                Some(path) => Picked::Save(path, code, bytes),
                None => Picked::Canceled,
            });
            let _ = tx.send(result);
        });
    }
    fn poll_picker(&mut self, snapshot: &Snapshot) {
        let result = match self.picker.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(result)) => Some(result),
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                Some(Err("The file picker closed unexpectedly.".into()))
            }
            _ => None,
        };
        let Some(result) = result else {
            return;
        };
        self.picker = None;
        match result {
            Ok(Picked::Canceled) => (),
            Ok(Picked::Audio(path)) => {
                self.audio_file = Some(path);
            }
            Ok(Picked::Image(bytes)) => match desktop_device_links::image(&bytes) {
                Ok(code) => self.send(Command::Claim(code)),
                Err(error) => self.error = error,
            },
            Ok(Picked::Save(path, code, bytes)) => {
                let current = snapshot.invitation.as_ref().is_some_and(|invite| {
                    invite.to_code().ok().as_deref() == Some(code.as_str())
                        && desktop_device_links::now_ms()
                            .is_ok_and(|now| now < invite.expires_at_unix_ms)
                });
                if !current {
                    self.error =
                        "That code was used or expired. Create a fresh code before saving.".into();
                    return;
                }
                let result = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .and_then(|mut file| file.write_all(&bytes).and_then(|_| file.sync_all()));
                if result.is_err() {
                    self.error = "The QR image could not be saved. Choose a new filename.".into();
                }
            }
            Err(error) => self.error = error,
        }
    }
}
fn texture(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Result<egui::TextureHandle> {
    let image = image::load_from_memory(bytes)
        .map_err(|_| "The Bluefin image could not be read.")?
        .into_rgba8();
    Ok(ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.as_raw(),
        ),
        egui::TextureOptions::LINEAR,
    ))
}
fn dialog(save: bool) -> Result<Option<PathBuf>> {
    use std::process::Command;
    #[cfg(target_os="macos")]
    let output=Command::new("/usr/bin/osascript").arg("-e").arg(if save{r#"POSIX path of (choose file name with prompt "Save Bluefin connection QR" default name "Bluefin-Connect.png")"#}else{r#"POSIX path of (choose file with prompt "Choose a Bluefin QR image" of type {"public.png", "public.jpeg"})"#}).output();
    #[cfg(target_os="windows")]
    let output=Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",if save{r#"Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.SaveFileDialog; $d.Filter='PNG image|*.png'; $d.FileName='Bluefin-Connect.png'; if($d.ShowDialog() -eq 'OK'){[Console]::Write($d.FileName)}"#}else{r#"Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.OpenFileDialog; $d.Filter='QR image|*.png;*.jpg;*.jpeg'; if($d.ShowDialog() -eq 'OK'){[Console]::Write($d.FileName)}"#}]).output();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let output = {
        let mut command = Command::new("zenity");
        command.args(["--file-selection", "--title=Bluefin connection QR"]);
        if save {
            command.args(["--save", "--filename=Bluefin-Connect.png"]);
        }
        match command.output() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut fallback = Command::new("kdialog");
                if save {
                    fallback.args(["--getsavefilename", "Bluefin-Connect.png", "*.png"]);
                } else {
                    fallback.args(["--getopenfilename", ".", "*.png *.jpg *.jpeg"]);
                }
                fallback.output()
            }
            other => other,
        }
    };
    let output = output.map_err(
        |_| "A system file picker is unavailable. Drop a QR image into Connect instead.",
    )?;
    if !output.status.success() {
        return Ok(None);
    }
    if output.stdout.len() > 8192 {
        return Err("The selected filename is too long.".into());
    }
    let path = String::from_utf8(output.stdout).map_err(|_| "The selected filename is invalid.")?;
    let path = path.trim_end_matches(['\r', '\n']);
    if path.is_empty() {
        return Ok(None);
    }
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        return Err("The file picker returned an invalid path.".into());
    }
    Ok(Some(path))
}

fn audio_dialog() -> Result<Option<PathBuf>> {
    use std::process::Command;
    #[cfg(target_os = "macos")]
    let output = Command::new("/usr/bin/osascript").args(["-e", r#"POSIX path of (choose file with prompt "Choose a local audio file" of type {"public.audio"})"#]).output();
    #[cfg(target_os = "windows")]
    let output = Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", r#"Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.OpenFileDialog; $d.Filter='Audio|*.mp3;*.m4a;*.aac;*.flac;*.wav;*.ogg;*.opus'; if($d.ShowDialog() -eq 'OK'){[Console]::Write($d.FileName)}"#]).output();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let output = match Command::new("zenity")
        .args([
            "--file-selection",
            "--title=Choose a local audio file",
            "--file-filter=Audio | *.mp3 *.m4a *.aac *.flac *.wav *.ogg *.opus",
        ])
        .output()
    {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Command::new("kdialog")
            .args([
                "--getopenfilename",
                ".",
                "*.mp3 *.m4a *.aac *.flac *.wav *.ogg *.opus",
            ])
            .output(),
        other => other,
    };
    let output = output.map_err(|_| "A system audio file picker is unavailable.")?;
    if !output.status.success() {
        return Ok(None);
    }
    if output.stdout.len() > 8192 {
        return Err("The selected filename is too long.".into());
    }
    let path = String::from_utf8(output.stdout).map_err(|_| "The selected filename is invalid.")?;
    let path = path.trim_end_matches(['\r', '\n']);
    if path.is_empty() {
        return Ok(None);
    }
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        return Err("The file picker returned an invalid path.".into());
    }
    Ok(Some(path))
}
