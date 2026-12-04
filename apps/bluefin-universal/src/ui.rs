use crate::{
    catalog::{self, Facets, Home, Page, Request, SearchFilters, SearchResults, SearchScope},
    playback::Selection,
    protocol::{self, Item, Session},
    service::{Command as PlaybackCommand, Service},
    state::{Model, Section},
};
use bluefin_contract::{Capabilities, MusicQueue, PROTOCOL_VERSION, UpdateMusicQueue};
use eframe::egui;
#[path = "artwork.rs"]
pub(crate) mod artwork;
#[path = "font_licenses.rs"]
mod font_licenses;
#[path = "theme.rs"]
mod theme;
use futures_util::future::{AbortHandle, Abortable};
use serde_json::Value;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
#[cfg(target_arch = "wasm32")]
#[path = "web_dom.rs"]
pub(crate) mod web_dom;
struct SignInDrain(Arc<AtomicUsize>);
impl Drop for SignInDrain {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

#[cfg(not(target_arch = "wasm32"))]
trait Work: std::future::Future<Output = Result<Outcome, String>> + Send + 'static {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: std::future::Future<Output = Result<Outcome, String>> + Send + 'static> Work for T {}
#[cfg(target_arch = "wasm32")]
trait Work: std::future::Future<Output = Result<Outcome, String>> + 'static {}
#[cfg(target_arch = "wasm32")]
impl<T: std::future::Future<Output = Result<Outcome, String>> + 'static> Work for T {}

enum Outcome {
    Login(Session),
    MeshStep(crate::mesh::PairingStep),
    MeshEmpty,
    MeshAccountUnavailable,
    MeshClaimExpired,
    Data(&'static str, Value),
    Home(Home),
    Rows(Page, bool),
    Search(SearchResults, Option<Facets>),
    SearchMore(usize, Page),
}
type Completion = (u64, Result<Outcome, String>);
struct PreviousShelf {
    rows: Vec<Item>,
    detail: Option<Item>,
    page: Page,
    request: Option<Request>,
}
trait PlaybackView {
    fn snapshot(&self) -> crate::service::Status;
    fn send(&self, command: PlaybackCommand);
    #[cfg(not(target_arch = "wasm32"))]
    fn diagnostics(&self) -> Option<crate::mpv::Snapshot>;
    #[cfg(not(target_arch = "wasm32"))]
    fn frame(&self) -> Option<crate::mpv::Frame>;
}
impl PlaybackView for Service {
    fn snapshot(&self) -> crate::service::Status {
        Service::snapshot(self)
    }
    fn send(&self, command: PlaybackCommand) {
        Service::send(self, command);
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn diagnostics(&self) -> Option<crate::mpv::Snapshot> {
        Service::diagnostics(self)
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn frame(&self) -> Option<crate::mpv::Frame> {
        Service::frame(self)
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl PlaybackView for crate::public_playback::Service {
    fn snapshot(&self) -> crate::service::Status {
        self.snapshot()
    }
    fn send(&self, command: PlaybackCommand) {
        self.send(command);
    }
    fn diagnostics(&self) -> Option<crate::mpv::Snapshot> {
        self.diagnostics()
    }
    fn frame(&self) -> Option<crate::mpv::Frame> {
        self.frame()
    }
}
#[cfg(not(target_arch = "wasm32"))]
enum PendingPublic {
    Channel(String),
    Directory(crate::public_live_directory_view::Selection),
    Peer(std::sync::Arc<crate::desktop_peer_audio::Output>, u64),
    FreeLibrary(crate::public_libraries::Resolved),
    Library(Item, Selection, Option<usize>, u64),
}
pub struct Bluefin {
    styled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    native_restore: bool,
    #[cfg(not(target_arch = "wasm32"))]
    native_focused: bool,
    model: Model,
    query: String,
    filters: SearchFilters,
    facets: Option<Facets>,
    search_results: SearchResults,
    home: Home,
    page: Page,
    catalog_request: Option<Request>,
    artwork: artwork::Cache,
    brand_texture: Option<egui::TextureHandle>,
    #[cfg(not(target_arch = "wasm32"))]
    device_links: crate::desktop_device_links_view::View,
    #[cfg(not(target_arch = "wasm32"))]
    connected_device: crate::desktop_connected_device::View,
    mesh_code: String,
    mesh_name: String,
    mesh_password: String,
    mesh_step: Option<crate::mesh::PairingStep>,
    mesh_access: Option<Value>,
    mesh_access_texture: Option<egui::TextureHandle>,
    mesh_access_check: f64,
    #[cfg(target_arch = "wasm32")]
    mesh_invite: Option<crate::mesh::IssuedInvite>,
    #[cfg(target_arch = "wasm32")]
    mesh_invite_check: u64,
    previous_shelves: Vec<PreviousShelf>,
    error: String,
    tx: Sender<Completion>,
    rx: Receiver<Completion>,
    pending: Option<AbortHandle>,
    auth_drains: Arc<AtomicUsize>,
    discovery: Option<bluefin_contract::discovery::DiscoveryPage>,
    form: Option<bluefin_contract::discovery::ActionForm>,
    selection: Vec<String>,
    confirmed: bool,
    peer_id: String,
    peer_address: String,
    playback: Option<Service>,
    #[cfg(not(target_arch = "wasm32"))]
    public_playback: Option<crate::public_playback::Service>,
    #[cfg(not(target_arch = "wasm32"))]
    pending_public: Option<PendingPublic>,
    #[cfg(not(target_arch = "wasm32"))]
    public_preferences: crate::public_preferences::Preferences,
    #[cfg(not(target_arch = "wasm32"))]
    public_libraries: crate::public_libraries::Libraries,
    #[cfg(not(target_arch = "wasm32"))]
    public_audio: crate::public_audio::Queue,
    #[cfg(not(target_arch = "wasm32"))]
    public_sports: crate::public_sports::Sports,
    #[cfg(not(target_arch = "wasm32"))]
    public_selection: Option<crate::public_libraries::Selection>,
    #[cfg(not(target_arch = "wasm32"))]
    public_directory: crate::public_live_directory_view::View,
    #[cfg(not(target_arch = "wasm32"))]
    directory_selection: Option<crate::public_live_directory_view::Selection>,
    retired: Vec<Service>,
    #[cfg(not(target_arch = "wasm32"))]
    video: Option<egui::TextureHandle>,
    #[cfg(not(target_arch = "wasm32"))]
    video_session: Option<String>,
}
impl Default for Bluefin {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        let preferences = crate::public_preferences::Preferences::load();
        #[cfg(not(target_arch = "wasm32"))]
        let preferences_error = preferences.as_ref().err().cloned().unwrap_or_default();
        Self {
            styled: false,
            #[cfg(not(target_arch = "wasm32"))]
            native_restore: false,
            #[cfg(not(target_arch = "wasm32"))]
            native_focused: false,
            model: Model::default(),
            query: String::new(),
            filters: SearchFilters::default(),
            facets: None,
            search_results: SearchResults::default(),
            home: Home::default(),
            page: Page::default(),
            catalog_request: None,
            artwork: artwork::Cache::default(),
            brand_texture: None,
            #[cfg(not(target_arch = "wasm32"))]
            device_links: crate::desktop_device_links_view::View::default(),
            #[cfg(not(target_arch = "wasm32"))]
            connected_device: crate::desktop_connected_device::View::default(),
            mesh_code: crate::mesh::launch_code(),
            mesh_name: String::new(),
            mesh_password: String::new(),
            mesh_step: None,
            mesh_access: None,
            mesh_access_texture: None,
            mesh_access_check: 0.0,
            #[cfg(target_arch = "wasm32")]
            mesh_invite: None,
            #[cfg(target_arch = "wasm32")]
            mesh_invite_check: 0,
            previous_shelves: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            error: preferences_error,
            #[cfg(target_arch = "wasm32")]
            error: String::new(),
            tx,
            rx,
            pending: None,
            auth_drains: Arc::new(AtomicUsize::new(0)),
            discovery: None,
            form: None,
            selection: vec![],
            confirmed: false,
            peer_id: String::new(),
            peer_address: String::new(),
            playback: None,
            #[cfg(not(target_arch = "wasm32"))]
            public_playback: None,
            #[cfg(not(target_arch = "wasm32"))]
            pending_public: None,
            #[cfg(not(target_arch = "wasm32"))]
            public_preferences: preferences.unwrap_or_else(|_| {
                crate::public_preferences::Preferences {
                    enabled: false,
                    free_tv: false,
                    ..Default::default()
                }
            }),
            #[cfg(not(target_arch = "wasm32"))]
            public_libraries: crate::public_libraries::Libraries::default(),
            #[cfg(not(target_arch = "wasm32"))]
            public_audio: crate::public_audio::Queue::default(),
            #[cfg(not(target_arch = "wasm32"))]
            public_sports: crate::public_sports::Sports::default(),
            #[cfg(not(target_arch = "wasm32"))]
            public_selection: None,
            #[cfg(not(target_arch = "wasm32"))]
            public_directory: crate::public_live_directory_view::View::default(),
            #[cfg(not(target_arch = "wasm32"))]
            directory_selection: None,
            retired: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            video: None,
            #[cfg(not(target_arch = "wasm32"))]
            video_session: None,
        }
    }
}

fn paint_art(ui: &egui::Ui, texture: &egui::TextureHandle, rect: egui::Rect) {
    let source = texture.size_vec2();
    let source_ratio = source.x / source.y;
    let target_ratio = rect.width() / rect.height();
    let uv = if source_ratio > target_ratio {
        let fraction = target_ratio / source_ratio;
        egui::Rect::from_min_max(
            egui::pos2((1.0 - fraction) / 2.0, 0.0),
            egui::pos2((1.0 + fraction) / 2.0, 1.0),
        )
    } else {
        let fraction = source_ratio / target_ratio;
        egui::Rect::from_min_max(
            egui::pos2(0.0, (1.0 - fraction) / 2.0),
            egui::pos2(1.0, (1.0 + fraction) / 2.0),
        )
    };
    ui.painter()
        .image(texture.id(), rect, uv, egui::Color32::WHITE);
}
pub fn configure(ctx: &egui::Context) {
    theme::configure(ctx);
}

impl Bluefin {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn native(cc: &eframe::CreationContext<'_>) -> Self {
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        let parent = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let mut parent = crate::desktop_passkey::Parent::default();
            if let Ok(handle) = cc.window_handle() {
                match handle.as_raw() {
                    #[cfg(target_os = "windows")]
                    RawWindowHandle::Win32(handle) => parent.windows = handle.hwnd.get(),
                    #[cfg(target_os = "linux")]
                    RawWindowHandle::Xlib(handle) => {
                        parent.portal = format!("x11:{:x}", handle.window)
                    }
                    #[cfg(target_os = "linux")]
                    RawWindowHandle::Xcb(handle) => {
                        parent.portal = format!("x11:{:x}", handle.window.get())
                    }
                    _ => {}
                }
            }
            parent
        };
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        let parent = {
            let _ = cc;
            crate::desktop_passkey::Parent::default()
        };
        crate::mesh::set_parent(parent);
        let mut app = Self::default();
        app.native_restore = crate::mesh::has_saved();
        if !app.mesh_code.is_empty() {
            app.model.section = Section::Account;
        }
        app
    }
    fn brand(&mut self, ui: &mut egui::Ui) {
        if self.brand_texture.is_none() {
            if let Ok(image) = image::load_from_memory(include_bytes!("../assets/bluefin-mark.png"))
            {
                let image = image.into_rgba8();
                self.brand_texture = Some(ui.ctx().load_texture(
                    "bluefin-mark",
                    egui::ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        image.as_raw(),
                    ),
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        ui.horizontal(|ui| {
            if let Some(texture) = &self.brand_texture {
                let response = ui.add(
                    egui::Image::new(texture)
                        .fit_to_exact_size(egui::vec2(36.0, 36.0))
                        .sense(egui::Sense::click()),
                );
                #[cfg(not(target_arch = "wasm32"))]
                if response.clicked() {
                    self.device_links.toggle();
                }
                #[cfg(target_arch = "wasm32")]
                let _ = response;
            }
            ui.label(
                egui::RichText::new("Bluefin")
                    .size(24.0)
                    .strong()
                    .color(ui.visuals().hyperlink_color),
            );
        });
    }
    fn section_title(section: Section) -> &'static str {
        section.title()
    }
    fn open_section(&mut self, ctx: &egui::Context, section: Section) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.public_libraries.leave_page();
            self.public_sports.reset();
            self.public_directory.suspend();
            if matches!(self.pending_public, Some(PendingPublic::Directory(_))) {
                self.pending_public = None;
            }
        }
        self.model.section = section;
        self.query.clear();
        self.previous_shelves.clear();
        self.discovery = None;
        if section == Section::Search {
            self.filters = SearchFilters::default();
            self.search_results = SearchResults::default();
        }
        self.browse(ctx, None);
    }
    fn navigation(&mut self, ui: &mut egui::Ui, compact: bool) {
        for (name, sections) in [
            ("Categories", Section::PRIMARY.as_slice()),
            ("Library tools", Section::UTILITIES.as_slice()),
        ] {
            if !compact && name == "Library tools" {
                ui.add_space(16.0);
                ui.small(name);
            }
            let mut entries = |ui: &mut egui::Ui| {
                for section in sections {
                    let response = ui.add_sized(
                        [if compact { 94.0 } else { ui.available_width() }, 44.0],
                        egui::Button::new(section.title()).selected(self.model.section == *section),
                    );
                    if !compact && response.gained_focus() {
                        response.scroll_to_me(Some(egui::Align::Center));
                    }
                    if response.clicked() {
                        self.open_section(&ui.ctx().clone(), *section);
                    }
                }
            };
            if compact {
                ui.horizontal_wrapped(entries);
            } else {
                entries(ui);
            }
        }
    }
    fn open_detail(&mut self, ctx: &egui::Context, mut item: Item) {
        if self.model.fixture {
            self.model.detail = Some(item);
            return;
        }
        let Some(session) = self.model.session.clone() else {
            return;
        };
        let selected = item.id;
        if matches!(item.kind.as_str(), "Program" | "LiveTvProgram") {
            let Some(channel) = item.channel_id.filter(|id| !id.is_nil()) else {
                self.model.detail = Some(item);
                return;
            };
            item.id = channel;
            item.kind = "TvChannel".into();
        }
        let history = (self.model.section == Section::Search)
            .then_some(self.home.history_generation)
            .flatten();
        let query = self.query.clone();
        self.launch(ctx, async move {
            let path = format!("Users/{}/Items/{}", session.user, item.id);
            let fetch = protocol::request(&session.base, &session.token, "GET", &path, &[], None);
            let signal = async {
                if let Some(generation) = history {
                    catalog::record_search(&session, generation, &query, Some(selected)).await;
                }
            };
            let (value, ()) = futures_util::join!(fetch, signal);
            value.map(|value| Outcome::Data("detail", value))
        });
    }
    fn catalog_item(&mut self, ui: &mut egui::Ui, item: &Item, tile: bool) {
        let width = ui.available_width();
        let height = if tile {
            (width * 1.35).clamp(180.0, 300.0)
        } else {
            100.0
        };
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
        if ui.is_rect_visible(rect) {
            self.artwork.request(item.id, false);
        }
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &item.name));
        ui.painter()
            .rect_filled(rect, 10.0, ui.visuals().faint_bg_color);
        if let Some(texture) = self.artwork.texture(item.id, false) {
            let target = if tile {
                rect
            } else {
                egui::Rect::from_min_size(rect.min, egui::vec2(70.0, 100.0))
            };
            paint_art(ui, &texture, target);
        }
        let footer = if tile {
            egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 76.0), rect.max)
        } else {
            egui::Rect::from_min_max(rect.min + egui::vec2(80.0, 0.0), rect.max)
        };
        ui.painter().rect_filled(
            footer,
            if tile { 8.0 } else { 0.0 },
            egui::Color32::from_rgba_unmultiplied(6, 23, 39, 235),
        );
        let name = ui.painter().layout(
            item.name.clone(),
            egui::FontId::proportional(16.0),
            egui::Color32::from_rgb(204, 208, 211),
            footer.width() - 20.0,
        );
        ui.painter().with_clip_rect(footer.shrink(8.0)).galley(
            footer.min + egui::vec2(10.0, 8.0),
            name,
            egui::Color32::from_rgb(204, 208, 211),
        );
        let meta = if self.model.section == Section::Guide {
            item.channel_name.as_deref().unwrap_or(&item.kind)
        } else {
            &item.kind
        };
        ui.painter().text(
            egui::pos2(footer.left() + 10.0, footer.bottom() - 17.0),
            egui::Align2::LEFT_CENTER,
            meta,
            egui::FontId::proportional(12.0),
            egui::Color32::from_rgb(130, 137, 165),
        );
        if item.progress() > 0.0 {
            let track = egui::Rect::from_min_size(
                egui::pos2(rect.left(), rect.bottom() - 4.0),
                egui::vec2(rect.width() * item.progress(), 4.0),
            );
            ui.painter()
                .rect_filled(track, 2.0, egui::Color32::from_rgb(130, 137, 165));
        }
        if response.hovered() || response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                10.0,
                egui::Stroke::new(2.0_f32, ui.visuals().hyperlink_color),
                egui::StrokeKind::Inside,
            );
        }
        if response.clicked() {
            self.open_detail(&ui.ctx().clone(), item.clone());
        }
    }
    fn media_grid(&mut self, ui: &mut egui::Ui, rows: &[Item]) {
        let tiled = ui.available_width() >= 520.0 && self.model.section != Section::Guide;
        if tiled {
            let columns = ((ui.available_width() / 200.0) as usize).clamp(2, 5);
            for row in rows.chunks(columns) {
                ui.columns(columns, |uis| {
                    for (item, column) in row.iter().zip(uis) {
                        self.catalog_item(column, item, true);
                    }
                });
                ui.add_space(12.0);
            }
        } else {
            for item in rows {
                self.catalog_item(ui, item, false);
                ui.add_space(8.0);
            }
        }
    }
    fn featured(&mut self, ui: &mut egui::Ui, item: &Item) {
        self.artwork.request(item.id, true);
        let width = ui.available_width();
        let height = (width * 0.46).clamp(260.0, 390.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, 14.0, egui::Color32::from_rgb(6, 23, 39));
        if let Some(texture) = self.artwork.texture(item.id, true) {
            paint_art(ui, &texture, rect);
        }
        let footer =
            egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 160.0), rect.max);
        ui.painter().rect_filled(
            footer,
            10.0,
            egui::Color32::from_rgba_unmultiplied(6, 23, 39, 225),
        );
        let content = footer.shrink(18.0);
        let title = ui.painter().layout(
            item.name.clone(),
            egui::FontId::proportional(26.0),
            egui::Color32::from_rgb(204, 208, 211),
            content.width(),
        );
        ui.painter()
            .with_clip_rect(egui::Rect::from_min_size(
                content.min,
                egui::vec2(content.width(), 76.0),
            ))
            .galley(content.min, title, egui::Color32::from_rgb(204, 208, 211));
        let button_y = rect.bottom() - 62.0;
        if item.playable()
            && ui
                .put(
                    egui::Rect::from_min_size(
                        egui::pos2(rect.left() + 18.0, button_y),
                        egui::vec2(130.0, 42.0),
                    ),
                    theme::primary_button(
                        ui,
                        if item.progress() > 0.0 {
                            "Continue"
                        } else {
                            "Play"
                        },
                    ),
                )
                .clicked()
        {
            self.play(item.clone());
        }
        let offset = if item.playable() { 160.0 } else { 18.0 };
        if ui
            .put(
                egui::Rect::from_min_size(
                    egui::pos2(rect.left() + offset, button_y),
                    egui::vec2(110.0, 42.0),
                ),
                egui::Button::new("Details"),
            )
            .clicked()
        {
            self.open_detail(&ui.ctx().clone(), item.clone());
        }
    }
    fn search_controls(&mut self, ui: &mut egui::Ui) {
        let before = self.filters.clone();
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Media type")
                .selected_text(self.filters.scope.title())
                .show_ui(ui, |ui| {
                    for scope in SearchScope::ALL {
                        ui.selectable_value(&mut self.filters.scope, scope, scope.title());
                    }
                });
            if let Some(facets) = &self.facets {
                let studio = facets
                    .studios
                    .iter()
                    .find(|item| Some(item.id) == self.filters.studio)
                    .map_or("All studios", |item| item.name.as_str());
                egui::ComboBox::from_label("Studio")
                    .selected_text(studio)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.filters.studio, None, "All studios");
                        for item in &facets.studios {
                            ui.selectable_value(
                                &mut self.filters.studio,
                                Some(item.id),
                                &item.name,
                            );
                        }
                    });
                egui::ComboBox::from_label("Tag")
                    .selected_text(if self.filters.tag.is_empty() {
                        "All tags"
                    } else {
                        &self.filters.tag
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.filters.tag, String::new(), "All tags");
                        for tag in &facets.tags {
                            ui.selectable_value(&mut self.filters.tag, tag.clone(), tag);
                        }
                    });
                let collection = facets
                    .collections
                    .iter()
                    .find(|item| Some(item.id) == self.filters.collection)
                    .map_or("All collections", |item| item.name.as_str());
                egui::ComboBox::from_label("Collection")
                    .selected_text(collection)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.filters.collection, None, "All collections");
                        for item in &facets.collections {
                            ui.selectable_value(
                                &mut self.filters.collection,
                                Some(item.id),
                                &item.name,
                            );
                        }
                    });
            }
            if ui.button("Clear refinements").clicked() {
                self.filters = SearchFilters::default();
            }
        });
        ui.small("Studios, service tags and custom collections come from your server.");
        if let Some(facets) = &self.facets {
            if facets.truncated {
                ui.small("Showing a limited set of refinement choices. Search still covers your full account.");
            }
            if !facets.warning.is_empty() {
                ui.label(&facets.warning);
            }
        }
        if self.filters != before {
            self.run_search(&ui.ctx().clone(), false);
        }
    }
    fn run_search(&mut self, ctx: &egui::Context, record: bool) {
        self.model.detail = None;
        self.previous_shelves.clear();
        self.model.rows.clear();
        self.search_results = SearchResults::default();
        let Some(session) = self.model.session.clone() else {
            return;
        };
        let filters = self.filters.clone();
        let query = self.query.clone();
        let needs_facets = self.facets.is_none();
        let generation = self.home.history_generation.filter(|_| record);
        self.launch(ctx, async move {
            let choices = async {
                if needs_facets {
                    catalog::facets(&session).await.map(Some)
                } else {
                    Ok(None)
                }
            };
            let signal = async {
                if let Some(generation) = generation {
                    catalog::record_search(&session, generation, &query, None).await;
                }
            };
            let (results, facets, ()) =
                futures_util::join!(catalog::search(&session, &query, &filters), choices, signal);
            Ok(Outcome::Search(results?, facets?))
        });
    }
    fn load_more(&mut self, ctx: &egui::Context, lane: Option<usize>) {
        if self.pending.is_some() {
            return;
        }
        let Some(session) = self.model.session.clone() else {
            return;
        };
        if let Some(index) = lane {
            let Some(shelf) = self
                .search_results
                .shelves
                .get(index)
                .filter(|shelf| shelf.page.more())
            else {
                return;
            };
            let request = shelf.request.clone();
            let start = shelf.page.next;
            self.launch(ctx, async move {
                catalog::page(&session, &request, start)
                    .await
                    .map(|page| Outcome::SearchMore(index, page))
            });
        } else if self.page.more()
            && let Some(request) = self.catalog_request.clone()
        {
            let start = self.page.next;
            self.launch(ctx, async move {
                catalog::page(&session, &request, start)
                    .await
                    .map(|page| Outcome::Rows(page, true))
            });
        }
    }
    fn cancel(&mut self) {
        crate::mesh::cancel_passkey();
        zeroize::Zeroize::zeroize(&mut self.mesh_password);
        if let Some(handle) = self.pending.take() {
            handle.abort();
        }
        self.model.epoch = self.model.epoch.wrapping_add(1);
    }
    fn reset(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.connected_device.retire();
        let old_session = self.model.session.clone();
        self.cancel();
        self.model.clear();
        self.artwork.clear();
        self.home = Home::default();
        self.filters = SearchFilters::default();
        self.facets = None;
        self.search_results = SearchResults::default();
        self.page = Page::default();
        self.catalog_request = None;
        self.previous_shelves.clear();
        self.mesh_code.clear();
        self.mesh_name.clear();
        self.mesh_step = None;
        self.mesh_access = None;
        self.mesh_access_texture = None;
        #[cfg(target_arch = "wasm32")]
        {
            self.mesh_invite = None;
        }
        self.query.clear();
        self.discovery = None;
        self.form = None;
        self.selection.clear();
        self.confirmed = false;
        self.error.clear();
        self.peer_id.clear();
        self.peer_address.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.pending_public = None;
            self.public_selection = None;
            self.device_links.cancel_audio();
            self.public_libraries.invalidate();
            self.public_directory.invalidate();
            self.directory_selection = None;
            self.public_audio.stop();
            self.public_sports.reset();
            if let Some(public) = &self.public_playback {
                public.send(PlaybackCommand::Stop);
            }
        }
        if let Some(service) = self.playback.take() {
            service.send(PlaybackCommand::Logout);
            self.retired.push(service);
        } else if let Some(session) = old_session {
            let service = Service::start(session, false, None);
            service.send(PlaybackCommand::Logout);
            self.retired.push(service);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.video = None;
        }
    }
    fn launch(&mut self, ctx: &egui::Context, future: impl Work) {
        self.launch_inner(ctx, future, false);
    }
    fn mesh_result(progress: crate::mesh::Progress) -> Outcome {
        match progress {
            crate::mesh::Progress::Empty => Outcome::MeshEmpty,
            crate::mesh::Progress::AccountUnavailable => Outcome::MeshAccountUnavailable,
            crate::mesh::Progress::ClaimExpired => Outcome::MeshClaimExpired,
            crate::mesh::Progress::Pairing(step) => Outcome::MeshStep(step),
            crate::mesh::Progress::Connected(session) => Outcome::Login(session),
        }
    }
    fn mesh_action_ready(&self) -> bool {
        self.pending.is_none()
            && self.auth_drains.load(Ordering::Acquire) == 0
            && self
                .retired
                .iter()
                .all(|service| service.snapshot().finished)
    }
    fn mesh_image_entry_ready(&self) -> bool {
        self.model.session.is_none()
            && !self.model.fixture
            && self.mesh_step.is_none()
            && self.mesh_action_ready()
            && (cfg!(target_arch = "wasm32") || self.model.section == Section::Account)
    }
    fn begin_mesh(&mut self, ctx: &egui::Context) {
        if !self.mesh_action_ready() {
            return;
        }
        let code = self.mesh_code.clone();
        let name = self.mesh_name.clone();
        self.launch_sign_in(ctx, async move {
            let progress = crate::mesh::begin(code, name, false).await?;
            if matches!(&progress, crate::mesh::Progress::Pairing(step)
                if !step.needs_begin_retry && !step.awaiting_approval)
            {
                crate::mesh::proceed().await.map(Self::mesh_result)
            } else {
                Ok(Self::mesh_result(progress))
            }
        });
    }
    fn resume_mesh(&mut self, ctx: &egui::Context) {
        self.launch_sign_in(ctx, async {
            let progress = crate::mesh::resume().await?;
            if matches!(&progress, crate::mesh::Progress::Pairing(step) if step.awaiting_device_approval) {
                return crate::mesh::request_status().await.map(|value| Outcome::Data("meshAccess", value));
            }
            if matches!(&progress, crate::mesh::Progress::Pairing(step)
                if !step.needs_fresh_code && (step.device_enrollment || step.needs_finish_retry || step.awaiting_approval))
            {
                crate::mesh::proceed().await.map(Self::mesh_result)
            } else {
                Ok(Self::mesh_result(progress))
            }
        });
    }
    fn request_mesh_access(&mut self, ctx: &egui::Context) {
        self.launch_sign_in(ctx, async {
            crate::mesh::request_access(false)
                .await
                .map(|value| Outcome::Data("meshAccess", value))
        });
    }
    fn check_mesh_access(&mut self, ctx: &egui::Context) {
        self.mesh_access_check = ctx.input(|input| input.time) + 1.0;
        self.launch_sign_in(ctx, async {
            crate::mesh::request_status()
                .await
                .map(|value| Outcome::Data("meshAccess", value))
        });
    }
    fn accept_mesh_access(&mut self, ctx: &egui::Context, value: Value) -> Result<(), String> {
        if value["enrollmentReady"] == true {
            self.mesh_access = None;
            self.mesh_access_texture = None;
            self.resume_mesh(ctx);
            return Ok(());
        }
        let code = value["code"].as_str().ok_or("Invalid device request.")?;
        let request = mesh_connect::DeviceApprovalRequest::parse(code)
            .map_err(|_| "Invalid device request.")?;
        if request.return_invitation.is_none() {
            return Err("The device request has no automatic return.".into());
        }
        if self.mesh_access.as_ref().and_then(|v| v["code"].as_str()) != Some(code) {
            let png = mesh_connect::qr_png_for_text(code, &mesh_connect::QrTheme::bluefin_light())
                .map_err(|_| "The device request could not be drawn.")?;
            let image = image::load_from_memory(&png)
                .map_err(|_| "The device QR image is invalid.")?
                .to_rgba8();
            let size = [
                usize::try_from(image.width()).map_err(|_| "QR width limit.")?,
                usize::try_from(image.height()).map_err(|_| "QR height limit.")?,
            ];
            self.mesh_access_texture = Some(ctx.load_texture(
                "bluefin-approval-request",
                egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
                egui::TextureOptions::NEAREST,
            ));
        }
        self.mesh_step = Some(crate::mesh::PairingStep {
            awaiting_password: false,
            account_name: None,
            awaiting_approval: false,
            needs_begin_retry: false,
            needs_finish_retry: false,
            device_enrollment: false,
            needs_fresh_code: false,
            awaiting_device_approval: true,
        });
        self.mesh_access = Some(value);
        self.mesh_access_check = ctx.input(|input| input.time) + 1.0;
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        Ok(())
    }

    fn proceed_mesh(&mut self, ctx: &egui::Context) {
        let password = if self
            .mesh_step
            .as_ref()
            .is_some_and(|step| step.awaiting_password)
        {
            Some(std::mem::take(&mut self.mesh_password))
        } else {
            None
        };
        self.launch_sign_in(ctx, async move {
            crate::mesh::proceed_with_password(password)
                .await
                .map(Self::mesh_result)
        });
    }
    #[cfg(target_arch = "wasm32")]
    fn issue_mesh_invite(&mut self, ctx: &egui::Context) {
        self.mesh_invite = None;
        self.call(
            ctx,
            "meshInvite",
            "POST",
            "Bluefin/Accounts/Mesh/Invite".into(),
            vec![],
            Some(serde_json::json!({"intent":"device_connect","lifetimeSeconds":mesh_connect::DEFAULT_CONNECT_WINDOW_SECONDS,"includeImages":false})),
        );
    }
    #[cfg(target_arch = "wasm32")]
    fn copy_mesh_invite(&mut self, ctx: &egui::Context, link: bool) {
        let Some(invite) = self.mesh_invite.as_ref().filter(|invite| invite.current()) else {
            return;
        };
        let value = if link {
            invite.link.clone()
        } else {
            invite.code.clone()
        };
        self.launch(ctx, async move {
            crate::mesh::copy_code(&value)
                .await
                .map_err(|_| "Copy was not allowed. Select and copy the code below.".to_string())?;
            Ok(Outcome::Data("meshCopied", Value::Null))
        });
    }
    #[cfg(target_arch = "wasm32")]
    fn import_mesh_image(&mut self, ctx: &egui::Context, file: web_sys::File) {
        if !self.mesh_image_entry_ready() {
            return;
        }
        self.launch(ctx, async move {
            if file.size() <= 0.0 || file.size() > 8.0 * 1024.0 * 1024.0 {
                return Err("Choose a PNG or JPEG smaller than 8 MiB.".into());
            }
            let value = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
                .await
                .map_err(|_| "The QR image could not be read.")?;
            crate::mesh::image_code(&js_sys::Uint8Array::new(&value).to_vec())
                .map(|code| Outcome::Data("meshImage", Value::String(code)))
        });
    }

    fn launch_sign_in(&mut self, ctx: &egui::Context, future: impl Work) {
        self.launch_inner(ctx, future, true);
    }
    fn launch_inner(&mut self, ctx: &egui::Context, future: impl Work, drain: bool) {
        self.cancel();
        self.error.clear();
        let epoch = self.model.epoch;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let (handle, registration) = AbortHandle::new_pair();
        self.pending = Some(handle);
        let drain_guard = drain.then(|| {
            self.auth_drains.fetch_add(1, Ordering::Relaxed);
            SignInDrain(self.auth_drains.clone())
        });
        let task = async move {
            let _drain_guard = drain_guard;
            let value = if drain {
                Some(future.await)
            } else {
                Abortable::new(future, registration).await.ok()
            };
            if let Some(value) = value {
                let _ = tx.send((epoch, value));
                ctx.request_repaint();
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
            RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap())
                .spawn(task);
        }
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(task);
    }
    fn call(
        &mut self,
        ctx: &egui::Context,
        tag: &'static str,
        method: &str,
        path: String,
        query: Vec<(&'static str, String)>,
        body: Option<Value>,
    ) {
        let Some(session) = self.model.session.clone() else {
            return;
        };
        let method = method.to_owned();
        self.launch(ctx, async move {
            protocol::request(&session.base, &session.token, &method, &path, &query, body)
                .await
                .map(|v| Outcome::Data(tag, v))
        });
    }
    fn back_to_shelf(&mut self) {
        if self.model.detail.take().is_some() {
            self.cancel();
        } else if let Some(previous) = self.previous_shelves.pop() {
            self.cancel();
            self.model.rows = previous.rows;
            self.model.detail = previous.detail;
            self.page = previous.page;
            self.catalog_request = previous.request;
        }
    }

    fn browse(&mut self, ctx: &egui::Context, parent: Option<Item>) {
        self.cancel();
        self.artwork.cancel_pending();
        if parent.is_some() {
            if self.previous_shelves.len() == 16 {
                self.previous_shelves.remove(0);
            }
            self.previous_shelves.push(PreviousShelf {
                rows: std::mem::take(&mut self.model.rows),
                detail: self.model.detail.take(),
                page: std::mem::take(&mut self.page),
                request: self.catalog_request.take(),
            });
        } else {
            self.previous_shelves.clear();
            self.model.detail = None;
            self.model.rows.clear();
            self.page = Page::default();
            self.catalog_request = None;
        }
        if self.model.fixture {
            self.model.rows = if parent.is_some() {
                vec![Item {
                    id: uuid::Uuid::from_u128(4),
                    name: "First light".into(),
                    kind: "Episode".into(),
                    overview: "Original episode fixture. No film file supplied.".into(),
                    start_date: None,
                    end_date: None,
                    channel_name: None,
                    channel_id: None,
                    ..Default::default()
                }]
            } else {
                self.model.fixture_rows()
            };
            return;
        }
        if self.model.section == Section::Queue {
            if self.model.queue_dirty {
                return;
            }
            self.call(
                ctx,
                "queue",
                "GET",
                "Bluefin/Music/Queue".into(),
                vec![],
                None,
            );
            return;
        }
        if self.model.section == Section::Discovery {
            if !self
                .model
                .capabilities
                .as_ref()
                .and_then(|c| c.discovery.as_ref())
                .is_some_and(|c| c.search)
            {
                self.error = "Server discovery is unavailable for this account".into();
                return;
            }
            self.call(
                ctx,
                "discovery",
                "GET",
                "Bluefin/Discovery/Search".into(),
                vec![("query", self.query.clone()), ("page", "1".into())],
                None,
            );
            return;
        }
        let Some(session) = self.model.session.clone() else {
            return;
        };
        if parent.is_none() {
            match self.model.section {
                Section::Home => {
                    self.launch(ctx, async move {
                        catalog::home(&session).await.map(Outcome::Home)
                    });
                    return;
                }
                Section::Search => {
                    self.run_search(ctx, false);
                    return;
                }
                Section::Account => return,
                Section::Sports => {
                    self.launch(ctx, async move {
                        catalog::sports(&session)
                            .await
                            .map(|page| Outcome::Rows(page, false))
                    });
                    return;
                }
                _ => {}
            }
        }
        let request = if let Some(item) = parent {
            Request::children(session.user, &item)
        } else if self.model.section == Section::Guide {
            if !self
                .model
                .capabilities
                .as_ref()
                .is_some_and(|caps| caps.viewer.live_tv_access)
            {
                self.error = "Live TV is not permitted for this account".into();
                return;
            }
            Request {
                path: "LiveTv/Programs".into(),
                query: vec![
                    ("UserId", session.user.to_string()),
                    ("Fields", "Overview,RunTimeTicks".into()),
                ],
            }
        } else if self.model.section == Section::Collections {
            Request {
                path: format!("Users/{}/Views", session.user),
                query: vec![],
            }
        } else {
            Request::items(session.user, self.model.section.kind(), None)
        };
        self.catalog_request = Some(request.clone());
        self.launch(ctx, async move {
            catalog::page(&session, &request, 0)
                .await
                .map(|page| Outcome::Rows(page, false))
        });
    }

    fn apply(&mut self, tag: &str, value: Value) -> Result<(), String> {
        match tag {
            "accountCancel" => {}
            "historyClear" => {
                let generation = value["generation"]
                    .as_u64()
                    .ok_or("Invalid history revision")?;
                self.home.history_generation = Some(generation);
                self.home.shelves.retain(|shelf| shelf.reason != "search");
                self.home.featured = self
                    .home
                    .shelves
                    .iter()
                    .find_map(|shelf| shelf.items.first())
                    .cloned();
            }
            "capabilities" => {
                let c: Capabilities =
                    serde_json::from_value(value).map_err(|_| "Invalid capabilities")?;
                self.model.admit(c)?;
            }
            "rows" => self.model.rows = protocol::items(value)?,
            "detail" => {
                self.model.detail =
                    Some(serde_json::from_value(value).map_err(|_| "Invalid detail")?)
            }
            "queue" => {
                let q: MusicQueue = serde_json::from_value(value).map_err(|_| "Invalid queue")?;
                self.model.replace_queue(q)?;
            }
            "discovery" => {
                let page: bluefin_contract::discovery::DiscoveryPage =
                    serde_json::from_value(value).map_err(|_| "Invalid discovery page")?;
                if page.results.len() > 100 {
                    return Err("Discovery page exceeds bounds".into());
                }
                self.discovery = Some(page);
            }
            "form" => {
                let form: bluefin_contract::discovery::ActionForm =
                    serde_json::from_value(value).map_err(|_| "Invalid action form")?;
                if form.choices.len() > 256 {
                    return Err("Too many choices".into());
                }
                self.form = Some(form);
                self.selection.clear();
                self.confirmed = false;
            }
            "receipt" => {
                let receipt: bluefin_contract::discovery::ActionReceipt =
                    serde_json::from_value(value).map_err(|_| "Invalid receipt")?;
                self.error = format!("{}: {}", receipt.status, receipt.message);
                self.form = None;
            }
            _ => {}
        }
        Ok(())
    }
    fn play(&mut self, mut item: Item) {
        if matches!(item.kind.as_str(), "Program" | "LiveTvProgram")
            && let Some(channel) = item.channel_id
        {
            item.id = channel;
            item.kind = "TvChannel".into();
        }
        let mut selection = Selection::default();
        if let Some(data) = &item.user_data {
            selection.position = data.playback_position_ticks as f64 / 10_000_000.0;
        }
        self.play_selected(item, selection, None);
    }
    fn play_selected(&mut self, item: Item, selection: Selection, queue_index: Option<usize>) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.public_directory.retire_selection();
            self.directory_selection = None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.device_links.cancel_audio();
        #[cfg(not(target_arch = "wasm32"))]
        self.public_audio.stop();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(public) = &self.public_playback {
            if !public.snapshot().finished {
                public.send(PlaybackCommand::Stop);
                self.pending_public = Some(PendingPublic::Library(
                    item,
                    selection,
                    queue_index,
                    self.model.epoch,
                ));
                return;
            }
            self.public_playback = None;
        }
        if !self.model.fixture
            && !self.model.capabilities.as_ref().is_some_and(|c| {
                c.viewer.media_playback && (item.kind != "TvChannel" || c.viewer.live_tv_access)
            })
        {
            self.error = "Playback is not permitted for this account".into();
            return;
        }
        if self.playback.is_none() {
            let Some(session) = self.model.session.clone() else {
                self.error = "Sign in to the synthetic fixture server or your server first".into();
                return;
            };
            let peer = if self.peer_id.is_empty() && self.peer_address.is_empty() {
                None
            } else {
                match self.peer_address.parse() {
                    Ok(address) => Some((self.peer_id.clone(), address)),
                    Err(_) => {
                        self.error = "Enter a verified numeric Iroh address".into();
                        return;
                    }
                }
            };
            self.playback = Some(Service::start(session, self.model.fixture, peer));
        }
        let queue = queue_index.map(|index| (self.model.queue.queue.clone(), index));
        self.playback.as_ref().unwrap().send(PlaybackCommand::Play(
            Box::new(item),
            selection,
            queue,
        ));
    }
    fn poll(&mut self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let focused = ctx.input(|input| input.viewport().focused.unwrap_or(false));
            if focused && !self.native_focused {
                crate::mesh::network_changed();
            }
            self.native_focused = focused;
            if self.native_restore && self.pending.is_none() {
                self.native_restore = false;
                if self.mesh_code.is_empty() {
                    self.resume_mesh(ctx);
                }
            }
            if self.mesh_image_entry_ready() {
                if let Some(file) = ctx.input(|input| input.raw.dropped_files.first().cloned()) {
                    self.launch(ctx, async move {
                        let code =
                            tokio::task::spawn_blocking(move || -> Result<String, String> {
                                use std::io::Read;
                                let bytes = if let Some(bytes) = file.bytes {
                                    bytes.to_vec()
                                } else if let Some(path) = file.path {
                                    let file = std::fs::File::open(path)
                                        .map_err(|_| "The QR image could not be opened.")?;
                                    let mut bytes = Vec::new();
                                    file.take(8 * 1024 * 1024 + 1)
                                        .read_to_end(&mut bytes)
                                        .map_err(|_| "The QR image could not be read.")?;
                                    bytes
                                } else {
                                    return Err("Choose a QR image.".into());
                                };
                                if bytes.len() > 8 * 1024 * 1024 {
                                    return Err("Choose a QR image smaller than 8 MiB.".into());
                                }
                                crate::mesh::image_code(&bytes)
                            })
                            .await
                            .map_err(|_| "The QR image reader stopped.")??;
                        Ok(Outcome::Data("meshImage", Value::String(code)))
                    });
                }
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(output) = self.device_links.take_song_output() {
                self.play_peer(output, self.model.epoch);
            }
            if let Some(public) = &self.public_playback {
                if !public.peer_active() {
                    public.send(PlaybackCommand::Stop);
                }
            }
            self.public_directory
                .poll(&self.public_preferences, self.model.epoch);
            self.retire_changed_directory();
            if let Some(selected) = self.public_directory.take_play() {
                self.play_directory(selected);
            }
            self.public_libraries.poll(&self.public_preferences);
            if let Some(resolved) = self.public_libraries.take_play() {
                self.play_free_library(resolved);
            }
            if let Some(item) = self.public_libraries.take_audio() {
                self.public_audio.start(
                    ctx,
                    &self.public_libraries,
                    &self.public_preferences,
                    item,
                );
            }
            self.public_audio
                .poll(&self.public_libraries, &self.public_preferences);
            if let Some(resolved) = self.public_audio.take_play() {
                self.play_free_library(resolved);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self
            .public_playback
            .as_ref()
            .is_some_and(|public| public.snapshot().finished)
        {
            if let Some(next) = self.pending_public.take() {
                self.public_playback = None;
                match next {
                    PendingPublic::Channel(id) => self.play_public(&id),
                    PendingPublic::Directory(selected) => self.play_directory(selected),
                    PendingPublic::Peer(output, epoch) => self.play_peer(output, epoch),
                    PendingPublic::FreeLibrary(resolved) => self.play_free_library(resolved),
                    PendingPublic::Library(item, selection, index, epoch)
                        if self.model.accepts(epoch) =>
                    {
                        self.play_selected(item, selection, index)
                    }
                    _ => {}
                }
            } else if self
                .public_playback
                .as_ref()
                .is_some_and(|public| public.take_natural_completion())
            {
                self.public_audio.ended(
                    ctx,
                    &self.public_libraries,
                    &self.public_preferences,
                    self.public_selection.as_ref(),
                );
            }
        }
        if self
            .mesh_access
            .as_ref()
            .is_some_and(|value| value["state"] != "expired")
            && self.model.session.is_none()
            && self.mesh_action_ready()
            && ctx.input(|input| input.time) >= self.mesh_access_check
        {
            self.check_mesh_access(ctx);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(invite) = &self.mesh_invite {
            if !invite.current() {
                self.mesh_invite = None;
            } else if self.pending.is_none()
                && mesh_connect::browser::now_ms().unwrap_or(0) >= self.mesh_invite_check
            {
                let handle = invite.handle.clone();
                self.mesh_invite_check = mesh_connect::browser::now_ms()
                    .unwrap_or(0)
                    .saturating_add(3000);
                self.call(
                    ctx,
                    "meshInviteStatus",
                    "GET",
                    format!("Bluefin/Accounts/Mesh/Invites/{handle}"),
                    vec![],
                    None,
                );
            }
        }
        while let Ok((epoch, result)) = self.rx.try_recv() {
            if !self.model.accepts(epoch) {
                if let Ok(Outcome::Login(session)) = result {
                    #[cfg(not(target_arch = "wasm32"))]
                    let revoke = crate::mesh::is_mesh(&session.token)
                        && crate::mesh::stale_login_needs_revoke(&session.token);
                    #[cfg(target_arch = "wasm32")]
                    let revoke = crate::mesh::is_mesh(&session.token);
                    if revoke {
                        self.retired.push(Service::revoke_only(session));
                    }
                }
                continue;
            }
            self.pending = None;
            match result {
                Ok(Outcome::MeshStep(step)) => {
                    self.mesh_step = Some(step);
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        self.model.section = Section::Account;
                    }
                    self.mesh_code.clear();
                }
                Ok(Outcome::MeshEmpty) => {
                    self.mesh_access = None;
                    self.mesh_access_texture = None;
                    self.mesh_step = None;
                    self.error = "No saved connection.".into();
                }
                Ok(Outcome::MeshAccountUnavailable) => {
                    self.mesh_step = None;
                    self.mesh_code.clear();
                    self.error = "This account no longer permits this connection. Ask its administrator for access before using a new code.".into();
                }
                Ok(Outcome::MeshClaimExpired) => {
                    self.mesh_step = None;
                    self.mesh_code.clear();
                    self.error = "This invitation expired before the connection completed. Scan or paste a fresh invitation.".into();
                }
                Ok(Outcome::Data("meshAccess", value)) => {
                    if let Err(error) = self.accept_mesh_access(ctx, value) {
                        self.error = error;
                    }
                }
                Ok(Outcome::Login(s)) => {
                    self.mesh_access = None;
                    self.mesh_access_texture = None;
                    let fixture = self.model.fixture
                        && protocol::fixture_base().is_ok_and(|base| base == s.base);
                    if !crate::mesh::is_mesh(&s.token) && !fixture {
                        self.error="This saved server account needs Bluefin Connect. Scan or paste a new connection code.".into();
                        continue;
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    if crate::mesh::is_mesh(&s.token) {
                        crate::mesh::adopt(&s.token);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        self.connected_device.retire();
                        self.pending_public = None;
                        self.public_selection = None;
                        self.device_links.cancel_audio();
                        self.public_libraries.invalidate();
                        self.public_directory.invalidate();
                        self.directory_selection = None;
                        self.public_audio.stop();
                        self.public_sports.reset();
                        if let Some(public) = &self.public_playback {
                            public.send(PlaybackCommand::Stop);
                        }
                    }
                    self.mesh_step = None;
                    self.mesh_code.clear();
                    self.model.session = Some(s);
                    self.call(
                        ctx,
                        "capabilities",
                        "GET",
                        "Bluefin/Capabilities".into(),
                        vec![],
                        None,
                    );
                }
                #[cfg(target_arch = "wasm32")]
                Ok(Outcome::Data("meshInvite", value)) => {
                    match crate::mesh::IssuedInvite::from_response(value) {
                        Ok(invite) => {
                            self.mesh_invite = Some(invite);
                            self.mesh_invite_check = mesh_connect::browser::now_ms()
                                .unwrap_or(0)
                                .saturating_add(3000);
                        }
                        Err(error) => self.error = error,
                    }
                }
                #[cfg(target_arch = "wasm32")]
                Ok(Outcome::Data("meshInviteStatus", value)) => {
                    if value["state"] != "issued" {
                        self.mesh_invite = None;
                    }
                    self.mesh_invite_check = mesh_connect::browser::now_ms()
                        .unwrap_or(0)
                        .saturating_add(3000);
                }
                #[cfg(target_arch = "wasm32")]
                Ok(Outcome::Data("meshCopied", _)) => self.error = "Copied.".into(),
                Ok(Outcome::Data("meshImage", Value::String(code))) => {
                    if self.mesh_image_entry_ready() {
                        self.mesh_code = code;
                        self.begin_mesh(ctx);
                    }
                }
                Ok(Outcome::Home(home)) => {
                    self.model.rows = home
                        .shelves
                        .iter()
                        .flat_map(|shelf| shelf.items.clone())
                        .collect();
                    self.error = home.warning.clone();
                    self.home = home;
                }
                Ok(Outcome::Rows(page, append)) => {
                    if append {
                        self.page.append(page);
                    } else {
                        self.page = page;
                    }
                    self.model.rows = self.page.items.clone();
                }
                Ok(Outcome::Search(results, facets)) => {
                    self.model.rows = results
                        .shelves
                        .iter()
                        .flat_map(|shelf| shelf.page.items.clone())
                        .collect();
                    self.search_results = results;
                    if let Some(facets) = facets {
                        self.facets = Some(facets);
                    }
                }
                Ok(Outcome::SearchMore(index, page)) => {
                    if let Some(shelf) = self.search_results.shelves.get_mut(index) {
                        shelf.page.append(page);
                    }
                    self.model.rows = self
                        .search_results
                        .shelves
                        .iter()
                        .flat_map(|shelf| shelf.page.items.clone())
                        .collect();
                }
                Ok(Outcome::Data(tag, v)) => match self.apply(tag, v) {
                    Err(e) => self.error = e,
                    Ok(()) => {
                        if tag == "capabilities" {
                            if self
                                .model
                                .capabilities
                                .as_ref()
                                .is_some_and(|c| c.music_queue_sync)
                            {
                                self.call(
                                    ctx,
                                    "queue",
                                    "GET",
                                    "Bluefin/Music/Queue".into(),
                                    vec![],
                                    None,
                                );
                            } else {
                                self.browse(ctx, None);
                            }
                        } else if tag == "queue"
                            && self.model.section != Section::Queue
                            && self.model.rows.is_empty()
                        {
                            self.browse(ctx, None);
                        }
                    }
                },
                Err(e) => {
                    if e.starts_with("Account access denied") {
                        self.reset();
                    }
                    self.error = e;
                }
            }
        }
        if self.model.session.is_some() && !self.model.fixture {
            if self.model.section == Section::Home
                && let Some(item) = &self.home.featured
            {
                self.artwork.request(item.id, true);
            }
            #[cfg(target_arch = "wasm32")]
            self.artwork.request_visible();
            self.artwork.poll(ctx, self.model.session.as_ref());
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn play_peer(&mut self, output: std::sync::Arc<crate::desktop_peer_audio::Output>, epoch: u64) {
        if !self.model.accepts(epoch) || !output.active() {
            output.stop();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.public_directory.retire_selection();
            self.directory_selection = None;
        }
        self.public_libraries.cancel();
        self.public_audio.stop();
        if let Some(public) = &self.public_playback {
            if !public.snapshot().finished {
                public.send(PlaybackCommand::Stop);
                self.pending_public = Some(PendingPublic::Peer(output, epoch));
                return;
            }
            self.public_playback = None;
        }
        let source = match crate::public_playback::Source::peer(output.clone()) {
            Ok(source) => source,
            Err(error) => {
                output.stop();
                self.error = error;
                return;
            }
        };
        let previous = self.playback.as_ref().map(|service| {
            let (tx, rx) = mpsc::channel();
            service.send(PlaybackCommand::StopReceipt(tx));
            rx
        });
        match crate::public_playback::Service::start(source, previous) {
            Ok(service) => {
                self.public_playback = Some(service);
                self.public_selection = None;
                self.video = None;
                self.video_session = None;
                self.error.clear();
            }
            Err(error) => {
                output.stop();
                self.error = error;
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn retire_changed_directory(&mut self) {
        if self.directory_selection.as_ref().is_some_and(|selected| {
            !self
                .public_directory
                .admits(&self.public_preferences, self.model.epoch, selected)
        }) {
            self.directory_selection = None;
            if let Some(public) = &self.public_playback {
                public.send(PlaybackCommand::Stop);
            }
        }
        if matches!(&self.pending_public, Some(PendingPublic::Directory(selected))
            if !self.public_directory.admits(&self.public_preferences, self.model.epoch, selected))
        {
            self.pending_public = None;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn play_directory(&mut self, selected: crate::public_live_directory_view::Selection) {
        if !self
            .public_directory
            .admits(&self.public_preferences, self.model.epoch, &selected)
        {
            return;
        }
        self.device_links.cancel_audio();
        self.public_audio.stop();
        self.public_libraries.cancel();
        if let Some(public) = &self.public_playback {
            if !public.snapshot().finished {
                public.send(PlaybackCommand::Stop);
                self.pending_public = Some(PendingPublic::Directory(selected));
                return;
            }
            self.public_playback = None;
        }
        let source = match crate::public_playback::Source::directory(&selected.channel) {
            Ok(source) => source,
            Err(error) => {
                self.error = error;
                return;
            }
        };
        let previous = self.playback.as_ref().map(|service| {
            let (tx, rx) = mpsc::channel();
            service.send(PlaybackCommand::StopReceipt(tx));
            rx
        });
        // The published owner is rechecked every frame while the worker waits
        // for predecessor cleanup; invalidation sets its cancellation before decode.
        match crate::public_playback::Service::start(source, previous) {
            Ok(service) => {
                self.public_playback = Some(service);
                self.directory_selection = Some(selected);
                self.public_selection = None;
                self.video = None;
                self.video_session = None;
                self.error.clear();
            }
            Err(error) => self.error = error,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn play_public(&mut self, id: &str) {
        self.device_links.cancel_audio();
        self.public_audio.stop();
        if !self.public_preferences.free_tv {
            self.error = "Free TV is turned off on this device".into();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.public_directory.retire_selection();
            self.directory_selection = None;
        }
        if let Some(public) = &self.public_playback {
            if !public.snapshot().finished {
                public.send(PlaybackCommand::Stop);
                self.pending_public = Some(PendingPublic::Channel(id.into()));
                return;
            }
            self.public_playback = None;
        }
        let source = match crate::public_playback::Source::live(id) {
            Ok(source) => source,
            Err(error) => {
                self.error = error;
                return;
            }
        };
        let previous = self.playback.as_ref().map(|service| {
            let (tx, rx) = mpsc::channel();
            service.send(PlaybackCommand::StopReceipt(tx));
            rx
        });
        match crate::public_playback::Service::start(source, previous) {
            Ok(service) => {
                self.public_playback = Some(service);
                self.public_selection = None;
                self.video = None;
                self.video_session = None;
                self.error.clear();
            }
            Err(error) => self.error = error,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn play_free_library(&mut self, resolved: crate::public_libraries::Resolved) {
        self.device_links.cancel_audio();
        if let Some(revision) = resolved.audio_revision {
            if !self.public_audio.accepts(
                revision,
                &resolved.selection,
                &self.public_libraries,
                &self.public_preferences,
            ) {
                return;
            }
        } else {
            self.public_audio.stop();
        }
        if !self
            .public_libraries
            .admits(&self.public_preferences, &resolved.selection)
        {
            self.error = "This public source changed before playback could start".into();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.public_directory.retire_selection();
            self.directory_selection = None;
        }
        if let Some(public) = &self.public_playback {
            if !public.snapshot().finished {
                public.send(PlaybackCommand::Stop);
                self.pending_public = Some(PendingPublic::FreeLibrary(resolved));
                return;
            }
            self.public_playback = None;
        }
        let source = match crate::public_playback::Source::library(&resolved.plan) {
            Ok(source) => source,
            Err(error) => {
                self.error = error;
                return;
            }
        };
        let previous = self.playback.as_ref().map(|service| {
            let (tx, rx) = mpsc::channel();
            service.send(PlaybackCommand::StopReceipt(tx));
            rx
        });
        match crate::public_playback::Service::start(source, previous) {
            Ok(service) => {
                if let Some(revision) = resolved.audio_revision {
                    self.public_audio.started(revision);
                }
                self.public_selection = Some(resolved.selection);
                self.public_playback = Some(service);
                self.video = None;
                self.video_session = None;
                self.error.clear();
            }
            Err(error) => self.error = error,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn free_libraries_ui(&mut self, ui: &mut egui::Ui) {
        let before = self.public_libraries.owner();
        let scope = match self.model.section {
            Section::Music => "music",
            Section::Movies => "movies",
            _ => "all",
        };
        self.public_libraries.show(
            ui,
            &mut self.public_preferences,
            scope,
            self.model.section == Section::Account,
        );
        if before != self.public_libraries.owner() {
            self.public_audio.stop();
            if matches!(self.pending_public, Some(PendingPublic::FreeLibrary(_))) {
                self.pending_public = None;
            }
            if self.public_selection.take().is_some()
                && let Some(public) = &self.public_playback
            {
                public.send(PlaybackCommand::Stop);
            }
        }
        if self.public_playback.is_none() || !self.public_audio.owns(self.public_selection.as_ref())
        {
            if self.model.section == Section::Music {
                self.public_audio
                    .show(ui, &self.public_libraries, &self.public_preferences);
            } else {
                self.public_audio.feedback(ui);
            }
        }
        ui.add_space(24.0);
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn public_sources_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Free TV");
        ui.label("Public channels play directly from the broadcaster. Programmes and audio languages follow its schedule.");
        if ui
            .checkbox(&mut self.public_preferences.free_tv, "Show free channels")
            .changed()
        {
            if !self.public_preferences.free_tv {
                if matches!(self.pending_public, Some(PendingPublic::Channel(_))) {
                    self.pending_public = None;
                }
                if let Some(public) = &self.public_playback {
                    if public
                        .snapshot()
                        .plan
                        .as_ref()
                        .is_some_and(|plan| plan.media_source.starts_with("public-live-"))
                    {
                        public.send(PlaybackCommand::Stop);
                    }
                }
            }
            if let Err(error) = self.public_preferences.save() {
                self.error = error;
            }
        }
        if self.public_preferences.free_tv {
            for channel in bluefin_catalog::public_live::CHANNELS {
                ui.group(|ui| {
                    self.public_directory.guide.station(ui, channel.id, channel.name, Some(channel.artwork_url));
                    ui.label(channel.description);
                    self.public_directory.guide.listings(ui, channel.id);
                    if ui.button(format!("Watch {}", channel.name)).clicked() {
                        self.play_public(channel.id);
                    }
                    ui.small(channel.credit);
                    ui.hyperlink_to("Broadcaster and schedule", channel.source_url);
                    ui.hyperlink_to("License and use terms", channel.license_url);
                });
            }
        }
        self.public_directory.show(
            ui,
            &mut self.public_preferences,
            self.model.epoch,
            self.model.section == Section::Account,
        );
        self.public_directory.guide.refresh(ui.ctx());
        self.retire_changed_directory();
        ui.add_space(24.0);
    }
    fn playback_ui(&mut self, ui: &mut egui::Ui) {
        let service = self
            .playback
            .as_ref()
            .map(|service| service as &dyn PlaybackView);
        #[cfg(not(target_arch = "wasm32"))]
        let service = self
            .public_playback
            .as_ref()
            .map(|service| service as &dyn PlaybackView)
            .or(service);
        let Some(service) = service else {
            return;
        };
        #[cfg(not(target_arch = "wasm32"))]
        let public = self.public_playback.is_some();
        #[cfg(target_arch = "wasm32")]
        let public = false;
        let status = service.snapshot();
        ui.small("NOW PLAYING");
        if status.busy {
            ui.spinner();
        }
        ui.label(&status.message);
        if let Some(plan) = status.plan {
            ui.horizontal_wrapped(|ui| {
                ui.heading(&plan.item.name);
                ui.label(if plan.live {
                    "Live channel"
                } else {
                    &plan.method
                });
            });
            #[cfg(not(target_arch = "wasm32"))]
            {
                if self.video_session.as_ref() != Some(&plan.play_session) {
                    self.video = None;
                    self.video_session = Some(plan.play_session.clone());
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(16));
                if let Some(d) = service.diagnostics() {
                    ui.small(format!(
                        "{}×{} · {} · {} Hz / {} ch · {} · decoder: {} · source transfer: {}",
                        d.source_size[0],
                        d.source_size[1],
                        d.codec,
                        d.audio_rate,
                        d.audio_channels,
                        d.render_path,
                        if d.hwdec.is_empty() {
                            "unreported"
                        } else {
                            &d.hwdec
                        },
                        d.source_transfer
                    ));
                }
                if crate::mpv::gl_active() {
                    self.video = None;
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 300.0),
                        egui::Sense::hover(),
                    );
                    crate::gl_video::callback(ui, rect, true);
                }
                if let Some(frame) = service.frame() {
                    let image = egui::ColorImage::from_rgba_unmultiplied(frame.size, &frame.rgba);
                    if let Some(texture) = &mut self.video {
                        texture.set(image, egui::TextureOptions::LINEAR);
                    } else {
                        self.video = Some(ui.ctx().load_texture(
                            "decoded-video",
                            image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                if let Some(texture) = &self.video {
                    ui.add(
                        egui::Image::new(texture)
                            .max_width(ui.available_width())
                            .max_height(300.0),
                    );
                }
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(if status.paused { "Resume" } else { "Pause" })
                    .clicked()
                {
                    service.send(PlaybackCommand::Pause(!status.paused));
                }
                if ui.button("Stop playback").clicked() {
                    service.send(PlaybackCommand::Stop);
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        self.device_links.cancel_audio();
                        self.public_libraries.cancel();
                        self.public_audio.stop();
                        self.public_directory.retire_selection();
                        self.directory_selection = None;
                        self.pending_public = None;
                    }
                }
                ui.label(format!("{:.1} / {:.1} s", status.position, status.duration));
            });
            if !plan.live && status.duration > 0.0 {
                let mut position = status.position;
                if ui
                    .add(
                        egui::Slider::new(&mut position, 0.0..=status.duration)
                            .text("Seek seconds"),
                    )
                    .drag_stopped()
                {
                    service.send(PlaybackCommand::Seek(position));
                }
            }
            if !public {
                let mut selection = plan.selection;
                selection.position = status.position;
                let mut changed = false;
                ui.small("Stream selection · negotiated by server");
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_label("Audio stream")
                        .selected_text(
                            selection
                                .audio
                                .map_or("Server default".into(), |n| n.to_string()),
                        )
                        .show_ui(ui, |ui| {
                            for track in plan.tracks.iter().filter(|s| s.kind == "Audio") {
                                changed |= ui
                                    .selectable_value(
                                        &mut selection.audio,
                                        Some(track.index),
                                        format!(
                                            "{} {} {}",
                                            track.index, track.language, track.codec
                                        ),
                                    )
                                    .changed();
                            }
                        });
                    egui::ComboBox::from_label("Subtitles")
                        .selected_text(selection.subtitle.map_or("Server default".into(), |n| {
                            if n < 0 { "Off".into() } else { n.to_string() }
                        }))
                        .show_ui(ui, |ui| {
                            changed |= ui
                                .selectable_value(&mut selection.subtitle, Some(-1), "Off")
                                .changed();
                            for track in plan.tracks.iter().filter(|s| s.kind == "Subtitle") {
                                changed |= ui
                                    .selectable_value(
                                        &mut selection.subtitle,
                                        Some(track.index),
                                        format!(
                                            "{} {} {}",
                                            track.index, track.language, track.codec
                                        ),
                                    )
                                    .changed();
                            }
                        });
                });
                if changed {
                    service.send(PlaybackCommand::Play(Box::new(plan.item), selection, None));
                }
            }
        }
    }
}
impl eframe::App for Bluefin {
    #[cfg(not(target_arch = "wasm32"))]
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        crate::gl_video::shutdown();
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if !self.styled {
            configure(ctx);
            self.styled = true;
        }
        self.poll(ctx);
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        #[cfg(not(target_arch = "wasm32"))]
        self.device_links.window(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.connected_device
            .window(ctx, self.model.session.as_ref());
        let connected = self.model.session.is_some() || self.model.fixture;
        let wide = ctx.content_rect().width() > ctx.content_rect().height();
        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.window_fill)
                    .inner_margin(16),
            )
            .show(ctx, |ui| {
                if !wide {
                    self.brand(ui);
                }
                ui.horizontal_wrapped(|ui| {
                    if wide {
                        self.brand(ui);
                    }
                    ui.small(if self.model.fixture {
                        "Original synthetic fixtures"
                    } else if connected {
                        "Your library"
                    } else {
                        "Your media, in one place"
                    });
                    #[cfg(not(target_arch = "wasm32"))]
                    if ui.button("Connect").clicked() {
                        self.device_links.toggle();
                    }
                    if connected && ui.button("Sign out").clicked() {
                        self.reset();
                    }
                    if self.pending.is_some() {
                        ui.spinner();
                        ui.label("Loading…");
                        if ui.button("Cancel").clicked() {
                            self.cancel();
                        }
                    }
                });
            });
        if wide && (connected || cfg!(not(target_arch = "wasm32"))) {
            egui::SidePanel::left("library-navigation")
                .exact_width(208.0)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(ctx.style().visuals.window_fill)
                        .inner_margin(16),
                )
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("library-navigation-scroll")
                        .show(ui, |ui| {
                            ui.add_space(16.0);
                            ui.small("LIBRARY");
                            ui.add_space(12.0);
                            self.navigation(ui, false);
                        });
                });
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !wide {
            egui::TopBottomPanel::bottom("portrait-navigation")
                .show(ctx, |ui| self.navigation(ui, true));
        }
        let display = self
            .playback
            .as_ref()
            .map(|service| service as &dyn PlaybackView);
        #[cfg(not(target_arch = "wasm32"))]
        let display = self
            .public_playback
            .as_ref()
            .map(|service| service as &dyn PlaybackView)
            .or(display);
        if let Some(service) = display {
            let status = service.snapshot();
            let height = if status.plan.is_none() {
                60.0
            } else if cfg!(target_arch = "wasm32") {
                215.0
            } else {
                500.0_f32.min(ctx.available_rect().height() * 0.75)
            };
            egui::TopBottomPanel::bottom("embedded-player")
                .exact_height(height)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("player-controls")
                        .show(ui, |ui| {
                            self.playback_ui(ui);
                            #[cfg(not(target_arch = "wasm32"))]
                            if self.public_audio.owns(self.public_selection.as_ref()) {
                                self.public_audio.show(
                                    ui,
                                    &self.public_libraries,
                                    &self.public_preferences,
                                );
                            }
                        });
                });
        }
        egui::CentralPanel::default().frame(egui::Frame::central_panel(&ctx.style()).inner_margin(if wide {24} else {16})).show(ctx,|ui|{
            #[cfg(not(target_arch = "wasm32"))]
            {
                // Also service initialization/retirement with no visible player.
                crate::gl_video::callback(ui,egui::Rect::from_min_size(ui.min_rect().min,egui::vec2(1.0,1.0)),false);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
            }
            egui::ScrollArea::vertical().id_salt("main-page").show(ui,|ui|{
            if self.model.section == Section::Account { font_licenses::show(ui); }
            #[cfg(not(target_arch="wasm32"))]
            let personal_home_first = self.model.section == Section::Home
                && self.model.session.is_some()
                && (self.home.featured.is_some()
                    || self.home.shelves.iter().any(|shelf| !shelf.items.is_empty())
                    || !self.model.rows.is_empty()
                    || self.model.detail.is_some());
            #[cfg(not(target_arch="wasm32"))]
            if !self.model.fixture {
                if self.model.section==Section::Sports {self.public_sports.show(ui,&mut self.public_preferences);}
                if matches!(self.model.section,Section::Guide|Section::Account) {self.public_sources_ui(ui);}
                if !personal_home_first && matches!(self.model.section,Section::Home|Section::Movies|Section::Music|Section::Search|Section::Collections|Section::Account) {self.free_libraries_ui(ui);}
                if self.model.session.is_none() && self.model.section!=Section::Account {
                    if matches!(self.model.section,Section::Shows|Section::Queue|Section::Discovery) {ui.label("Connect your own library in Account to browse this collection.");}
                    if !self.error.is_empty(){ui.label(&self.error);}
                    return;
                }
            }
            if self.model.session.is_none()&&!self.model.fixture{
                if self.auth_drains.load(Ordering::Acquire)>0&&self.pending.is_none(){ui.label("Finishing canceled sign-in cleanup");}
                ui.add_space((ui.available_height() * 0.10).clamp(12.0, 64.0));
                let card_width = ui.available_width().min(440.0);
                ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - card_width) * 0.5).max(0.0));
                ui.vertical(|ui| { ui.set_width(card_width);
                egui::Frame::new().fill(ui.visuals().window_fill).corner_radius(18).inner_margin(24).show(ui, |ui| {
                ui.set_width((card_width - 48.0).max(80.0));
                ui.label(egui::RichText::new("WELCOME TO BLUEFIN").small().color(ui.visuals().hyperlink_color));
                ui.add_space(12.0);
                let ready = self.mesh_action_ready();
                {
                    ui.heading("Connect your Bluefin library");
                    if let Some(step) = self.mesh_step.clone() {
                        if step.awaiting_device_approval {
                            ui.label("On a connected Bluefin app, open Connections and approve this device. Approval returns automatically.");
                            if let Some(texture) = &self.mesh_access_texture {
                                ui.image((texture.id(), egui::vec2(224.0, 224.0)));
                            }
                            if let Some(code) = self.mesh_access.as_ref().and_then(|v| v["code"].as_str()) {
                                if ui.button("Copy request code").clicked() { ctx.copy_text(code.to_owned()); }
                            }
                        }
                        if step.needs_fresh_code { ui.label("Ask a connected Bluefin app for a fresh Bluefin Connect code. The saved legacy attempt is retained until you discard it."); }
                        let label = if step.awaiting_approval { "Check approval" } else { "Resume connection" };
                        if ui.add_enabled(ready && !step.needs_fresh_code, egui::Button::new(label)).clicked() {
                            if step.awaiting_device_approval { self.check_mesh_access(ctx); } else { self.proceed_mesh(ctx); }
                        }
                    } else {
                        ui.label("Paste a connection code or launch link");
                        #[cfg(not(target_arch = "wasm32"))]
                        ui.small("You can also drop a Bluefin QR image into this window.");
                        ui.add(egui::TextEdit::singleline(&mut self.mesh_code).password(true).desired_width(f32::INFINITY));
                        ui.small("Bluefin uses this installation’s protected identity key.");
                        if ui.add_enabled(ready, egui::Button::new("Request access from a connected app")).clicked() { self.request_mesh_access(ctx); }
                        if ui.add_enabled(ready && !self.mesh_code.is_empty(), theme::primary_button(ui, "Connect")).clicked() { self.begin_mesh(ctx); }
                    }
                    if ui.add_enabled(ready, egui::Button::new("Resume saved connection")).clicked() { self.resume_mesh(ctx); }
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        ui.label(crate::mesh::status());
                        if self.pending.is_some() && ui.button("Stop connecting").clicked() { crate::mesh::cancel_passkey(); }
                    }
                    if self.mesh_step.is_some() && ui.add_enabled(ready, egui::Button::new("Discard saved request")).clicked() {
                        self.launch_sign_in(ctx, async { crate::mesh::discard().await.map(Self::mesh_result) });
                    }
                    ui.separator();
                }
                if ui.add_enabled(self.auth_drains.load(Ordering::Acquire)==0&&self.retired.iter().all(|s|s.snapshot().finished),egui::Button::new("Explore original fixtures")).clicked(){
                    self.reset();self.model.fixture=true;
                    match protocol::fixture_base(){Ok(base)=>self.launch_sign_in(ctx,async move{protocol::login(base,"fixture".into(),String::new()).await.map(Outcome::Login)}),Err(e)=>self.error=e}
                }
                ui.add_space(8.0);ui.small("Original fixtures use generated test patterns and tones. No licensed media is included.");
                }); }); });
            }else{
                #[cfg(target_arch="wasm32")]
                if !wide { self.navigation(ui, true); ui.add_space(12.0); }
                ui.add_space(12.0);
                ui.heading(Self::section_title(self.model.section));
                ui.label(match self.model.section { Section::Home=>"Picked from your account, progress and preferences",Section::Sports=>"Your sports and local broadcasts",Section::Movies=>"Films in your library",Section::Shows=>"Series and episodes",Section::Music=>"Albums, artists and tracks",Section::Guide=>"Your live channels and program guide",Section::Search=>"Search all media in your account",Section::Collections=>"Your libraries and custom groups",Section::Account=>"Your account and connected library",Section::Queue=>"Your music, up next",Section::Discovery=>"Search your server’s discovery catalog" });
                ui.add_space(12.0);
                if matches!(self.model.section,Section::Search|Section::Discovery) {
                    ui.horizontal(|ui| { let response=ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Title, artist or keyword").min_size(egui::vec2(0.0,44.0)).desired_width((ui.available_width()-90.0).max(40.0)));
                        if ui.button("Search").clicked() || (response.lost_focus() && ui.input(|i|i.key_pressed(egui::Key::Enter))) { if self.model.section==Section::Search {self.run_search(ctx,true);}else{self.browse(ctx,None);} }
                    });
                    if self.model.section==Section::Search { self.search_controls(ui); }
                }
                #[cfg(not(target_arch="wasm32"))]
                if self.model.section==Section::Account {
                    ui.label(crate::mesh::status());
                    if self.model.session.as_ref().is_some_and(|s|crate::mesh::is_mesh(&s.token)) {
                        ui.small("Your library, artwork and playback use the saved encrypted Bluefin connection.");
                        if ui.button("Connected library device").clicked() {
                            if let Some(session) = &self.model.session && let Err(error) = self.connected_device.toggle(session) { self.error = error; }
                        }
                        if ui.add_enabled(self.pending.is_none(), egui::Button::new("Verify connection")).clicked() { self.resume_mesh(ctx); }
                    }
                    if ui.button("Stop playback").clicked() && let Some(s)=&self.playback { s.send(PlaybackCommand::Stop); }
                }
                #[cfg(target_arch="wasm32")]
                if self.model.section==Section::Account { ui.collapsing("Connection", |ui| { ui.small(if self.model.fixture {"Original fixture account"} else {"Your account uses its authenticated server connection."}); }); }
                ui.add_space(16.0);ui.vertical(|ui|{
                    if self.model.section==Section::Account {
                        ui.horizontal_wrapped(|ui| { if ui.button("Music queue").clicked() {self.open_section(ctx,Section::Queue);}if ui.button("Discover").clicked(){self.open_section(ctx,Section::Discovery);} });
                        ui.heading("Home personalization");ui.label("Viewing progress and favorites shape Home on your account's server.");
                        if let Some(generation)=self.home.history_generation { ui.label("Submitted searches and selected results also help. History stays with this account.");if ui.add_enabled(self.pending.is_none(),egui::Button::new("Clear search history")).clicked(){self.call(ctx,"historyClear","DELETE","Bluefin/Home/Searches".into(),vec![],Some(serde_json::json!({"generation":generation})));} }
                    }else if self.model.section==Section::Queue{
                        ui.label(format!("Revision {} · {} tracks",self.model.queue.revision,self.model.queue.queue.item_ids.len()));
                        for (index,id) in self.model.queue.queue.item_ids.clone().iter().enumerate(){ui.horizontal_wrapped(|ui|{ui.label(format!("{}  {}",index+1,id));
if ui.button("Remove").clicked(){self.model.queue.queue.item_ids.remove(index);self.model.queue.queue.cursor=None;self.model.queue_dirty=true;}
if ui.button("Play").clicked(){self.play_selected(Item{id:*id,name:"Queued track".into(),kind:"Audio".into(),overview:String::new(),start_date:None,end_date:None,channel_name:None,channel_id:None,..Default::default()},Selection::default(),Some(index));}});}
                        if ui.checkbox(&mut self.model.queue.queue.shuffle,"Shuffle").changed(){self.model.queue_dirty=true;}
                        egui::ComboBox::from_label("Repeat").selected_text(format!("{:?}",self.model.queue.queue.repeat)).show_ui(ui,|ui|{for mode in [bluefin_contract::RepeatMode::Off,bluefin_contract::RepeatMode::All,bluefin_contract::RepeatMode::One]{if ui.selectable_value(&mut self.model.queue.queue.repeat,mode,format!("{mode:?}")).changed(){self.model.queue_dirty=true;}}});
                        if ui.add_enabled(self.pending.is_none()&&self.model.capabilities.as_ref().is_some_and(|c|c.music_queue_sync),egui::Button::new("Save queue to account")).clicked(){let update=UpdateMusicQueue{protocol_version:PROTOCOL_VERSION,expected_revision:self.model.queue.revision,queue:self.model.queue.queue.clone()};self.call(ctx,"queue","PUT","Bluefin/Music/Queue".into(),vec![],Some(serde_json::to_value(update).unwrap()));}
                        if ui.button("Reload queue, discard local edits").clicked(){self.model.queue_dirty=false;self.browse(ctx,None);}
                    }else if self.model.section==Section::Discovery{
                        if let Some(page)=self.discovery.clone(){for item in page.results{ui.heading(item.title);ui.label(item.overview);ui.label(item.availability);for action in item.actions{if ui.button(action.label).clicked(){self.call(ctx,"form","GET",format!("Bluefin/Discovery/Actions/{}",action.id),vec![],None);}}ui.separator();}}
                        if let Some(form)=self.form.clone(){ui.heading(&form.title);ui.label(&form.notice);for choice in &form.choices{let mut checked=self.selection.contains(&choice.id);
if ui.checkbox(&mut checked,&choice.label).changed(){if checked{self.selection.push(choice.id.clone());}else{self.selection.retain(|s|s!=&choice.id);}}}ui.checkbox(&mut self.confirmed,"I confirm I am authorized to use this media");
if ui.add_enabled(self.pending.is_none()&&self.confirmed&&(!form.requires_selection||!self.selection.is_empty()),egui::Button::new("Submit server action")).clicked(){let body=bluefin_contract::discovery::SubmitAction{action_id:form.id,selections:self.selection.clone(),authorized_use_confirmed:self.confirmed};self.call(ctx,"receipt","POST","Bluefin/Discovery/Requests".into(),vec![],Some(serde_json::to_value(body).unwrap()));}}
                    }else{
                        if !self.previous_shelves.is_empty() && self.model.detail.is_none()
                            && ui.button("Back").clicked() { self.back_to_shelf(); }
                        if let Some(item)=self.model.detail.clone(){
                            egui::Frame::new().fill(ui.visuals().faint_bg_color).corner_radius(14).inner_margin(20).show(ui, |ui| {
                                ui.small("SELECTED ITEM");ui.heading(&item.name);ui.label(&item.overview);ui.add_space(8.0);
                                ui.horizontal_wrapped(|ui| {
                                    if item.playable(){if ui.button("Play").clicked(){self.play(item.clone());}
                                    if item.kind=="Audio"&&ui.button("Add to queue").clicked()&& let Err(e)=self.model.enqueue(&item){self.error=e;}}
                                    if item.folder()&&ui.button("Browse collection").clicked(){self.browse(ctx,Some(item.clone()));}
                                    if ui.button("Back").clicked(){self.back_to_shelf();}
                                });
                            });ui.add_space(16.0);
                        }
                        if self.model.section==Section::Home && self.previous_shelves.is_empty() && self.model.detail.is_none() && !self.home.shelves.is_empty() {
                            if let Some(item)=self.home.featured.clone() {self.featured(ui,&item);ui.add_space(20.0);}
                            for shelf in self.home.shelves.clone() {ui.heading(&shelf.title);ui.add_space(8.0);self.media_grid(ui,&shelf.items);ui.add_space(20.0);}
                        } else if self.model.section==Section::Search && self.previous_shelves.is_empty() && self.model.detail.is_none() {
                            for (index,shelf) in self.search_results.shelves.clone().into_iter().enumerate() {ui.heading(shelf.lane.title());self.media_grid(ui,&shelf.page.items);if !shelf.warning.is_empty(){ui.label(&shelf.warning);}if shelf.page.more() && ui.add_enabled(self.pending.is_none(),egui::Button::new("Load more")).clicked(){self.load_more(ctx,Some(index));}ui.add_space(16.0);}
                        } else {let rows=self.model.rows.clone();self.media_grid(ui,&rows);if self.page.more() && ui.add_enabled(self.pending.is_none(),egui::Button::new("Load more")).clicked(){self.load_more(ctx,None);} }
                        if self.model.rows.is_empty()&&self.pending.is_none(){ui.label(if self.model.section==Section::Search && self.query.is_empty(){"Enter a title, artist or keyword, or choose a refinement."}else{"No media to show for this account and view."});}
                    }
                });
            }
            #[cfg(not(target_arch="wasm32"))]
            if !self.model.fixture && personal_home_first {self.free_libraries_ui(ui);}
            for service in &self.retired { let status=service.snapshot(); ui.label(&status.message); }
            if !self.error.is_empty(){ui.colored_label(ui.visuals().error_fg_color,&self.error);}
            });
        });
    }
}
impl Drop for Bluefin {
    fn drop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.connected_device.retire();
        self.cancel();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.device_links.cancel_audio();
            if let Some(public) = &self.public_playback {
                public.send(PlaybackCommand::Stop);
            }
        }
        if let Some(service) = &self.playback {
            #[cfg(not(target_arch = "wasm32"))]
            if self
                .model
                .session
                .as_ref()
                .is_some_and(|s| crate::mesh::is_mesh(&s.token))
            {
                service.send(PlaybackCommand::Stop);
            } else {
                service.send(PlaybackCommand::Logout);
            }
            #[cfg(target_arch = "wasm32")]
            service.send(PlaybackCommand::Logout);
        }
        #[cfg(not(target_arch = "wasm32"))]
        crate::mesh::suspend();
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use eframe::App;

    fn frame(
        app: &mut Bluefin,
        ctx: &egui::Context,
        width: f32,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        frame_at(app, ctx, width, 800.0, events)
    }
    fn frame_at(
        app: &mut Bluefin,
        ctx: &egui::Context,
        width: f32,
        height: f32,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, height),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.update(ctx, &mut eframe::Frame::_new_kittest()),
        )
    }
    fn texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push((
                t.galley.text().to_owned(),
                t.galley.rect.translate(t.pos.to_vec2()),
            )),
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    texts(s, out);
                }
            }
            _ => {}
        }
    }
    fn labels(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        let mut result = vec![];
        for s in &output.shapes {
            texts(&s.shape, &mut result);
        }
        result
    }
    #[test]
    fn shipped_account_entry_exposes_code_and_recovery_without_server_or_browser_options() {
        let ctx = egui::Context::default();
        let mut app = Bluefin::default();
        app.model.section = Section::Account;
        let _ = frame(&mut app, &ctx, 1280.0, vec![]);
        let output = frame(&mut app, &ctx, 1280.0, vec![]);
        let labels = labels(&output);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Connect your Bluefin library")
        );
        for forbidden in [
            "Server address",
            "Open passkey page",
            "Quick Connect",
            "Legacy server connection",
        ] {
            assert!(!labels.iter().any(|(text, _)| text == forbidden));
        }
        assert!(
            app.pending.is_none(),
            "rendering the account entry does not dispatch an HTTP request"
        );
    }
    #[test]
    fn shipped_outcome_refuses_restored_bearer_session_before_loading_account_data() {
        let ctx = egui::Context::default();
        let mut app = Bluefin::default();
        let session = Session {
            base: url::Url::parse("https://old-nas.example/").unwrap(),
            token: "retired-bearer".into(),
            user: uuid::Uuid::from_u128(1),
        };
        app.tx
            .send((app.model.epoch, Ok(Outcome::Login(session))))
            .unwrap();
        app.poll(&ctx);
        assert!(app.model.session.is_none());
        assert!(app.pending.is_none());
        assert!(app.error.contains("Bluefin Connect"));
    }
    #[test]
    fn stale_qr_completion_preserves_the_newer_pending_operation() {
        let ctx = egui::Context::default();
        let mut app = Bluefin::default();
        app.model.section = Section::Account;
        app.mesh_code = "MC1-CURRENT".into();
        let retired = app.model.epoch;
        app.cancel();
        let current = app.model.epoch;
        let (handle, _registration) = AbortHandle::new_pair();
        app.pending = Some(handle);
        app.tx
            .send((
                retired,
                Ok(Outcome::Data(
                    "meshImage",
                    Value::String("MC1-RETIRED".into()),
                )),
            ))
            .unwrap();
        app.poll(&ctx);
        assert_eq!(app.model.epoch, current);
        assert_eq!(app.mesh_code, "MC1-CURRENT");
        assert!(app.pending.is_some());
        assert_eq!(app.auth_drains.load(Ordering::Acquire), 0);
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn qr_completion_requires_the_live_unclaimed_account_entry() {
        for retirement in ["screen", "account", "pairing", "drain"] {
            let ctx = egui::Context::default();
            let mut app = Bluefin::default();
            app.model.section = Section::Account;
            app.mesh_code = "MC1-CURRENT".into();
            match retirement {
                "screen" => app.model.section = Section::Home,
                "account" => {
                    app.model.session = Some(Session {
                        base: url::Url::parse("https://nas.example/").unwrap(),
                        token: format!("bluefin-mesh-v1:{}", "a".repeat(64)),
                        user: uuid::Uuid::from_u128(1),
                    });
                }
                "pairing" => {
                    app.mesh_step = Some(crate::mesh::PairingStep {
                        awaiting_password: false,
                        account_name: None,
                        awaiting_approval: false,
                        needs_begin_retry: true,
                        needs_finish_retry: false,
                        device_enrollment: false,
                        needs_fresh_code: false,
                        awaiting_device_approval: false,
                    });
                }
                "drain" => app.auth_drains.store(1, Ordering::Release),
                _ => unreachable!(),
            }
            let epoch = app.model.epoch;
            app.tx
                .send((
                    epoch,
                    Ok(Outcome::Data(
                        "meshImage",
                        Value::String("MC1-RETIRED".into()),
                    )),
                ))
                .unwrap();
            app.poll(&ctx);
            assert_eq!(app.model.epoch, epoch, "{retirement}");
            assert_eq!(app.mesh_code, "MC1-CURRENT", "{retirement}");
            assert!(app.pending.is_none(), "{retirement}");
            app.auth_drains.store(0, Ordering::Release);
        }
    }
    #[test]
    fn repeated_connect_does_not_replace_an_in_flight_operation() {
        let ctx = egui::Context::default();
        let mut app = Bluefin::default();
        app.mesh_code = "MC1-CURRENT".into();
        let epoch = app.model.epoch;
        let (handle, _registration) = AbortHandle::new_pair();
        app.pending = Some(handle);
        app.begin_mesh(&ctx);
        assert_eq!(app.model.epoch, epoch);
        assert_eq!(app.mesh_code, "MC1-CURRENT");
        assert!(app.pending.is_some());
        assert_eq!(app.auth_drains.load(Ordering::Acquire), 0);
        app.pending = None;
        app.auth_drains.store(1, Ordering::Release);
        app.begin_mesh(&ctx);
        assert_eq!(app.model.epoch, epoch);
        assert!(app.pending.is_none());
        assert_eq!(app.auth_drains.load(Ordering::Acquire), 1);
        app.auth_drains.store(0, Ordering::Release);
    }
    #[test]
    fn short_sidebar_keyboard_focus_reveals_and_activates_account() {
        for (width, height) in [(1280.0, 320.0), (760.0, 320.0), (1280.0, 220.0)] {
            let ctx = egui::Context::default();
            let mut app = Bluefin::default();
            app.model.fixture = true;
            app.model.rows = app.model.fixture_rows();
            let _ = frame_at(&mut app, &ctx, width, height, vec![]);
            let _ = frame_at(&mut app, &ctx, width, height, vec![]);
            let key = |key, pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let mut reached_account = false;
            for _ in 0..16 {
                let _ = frame_at(
                    &mut app,
                    &ctx,
                    width,
                    height,
                    vec![key(egui::Key::Tab, true)],
                );
                let _ = frame_at(
                    &mut app,
                    &ctx,
                    width,
                    height,
                    vec![key(egui::Key::Tab, false)],
                );
                for _ in 0..30 {
                    let _ = frame_at(&mut app, &ctx, width, height, vec![]);
                }
                let output = frame_at(&mut app, &ctx, width, height, vec![]);
                let response = ctx
                    .memory(|m| m.focused())
                    .and_then(|id| ctx.read_response(id))
                    .unwrap();
                let names: Vec<_> = labels(&output)
                    .into_iter()
                    .filter(|(_, rect)| response.rect.contains(rect.center()))
                    .map(|(label, _)| label)
                    .collect();
                if names.iter().any(|name| name == "Account") {
                    reached_account = true;
                    break;
                }
            }
            assert!(
                reached_account,
                "keyboard never revealed Account at {width}x{height}"
            );
            let focused = ctx.memory(|m| m.focused()).expect("keyboard focus lost");
            let response = ctx
                .read_response(focused)
                .expect("focused navigation absent");
            assert!(
                response
                    .interact_rect
                    .contains_rect(response.rect.shrink(1.0)),
                "focused navigation is clipped at {width}x{height}: {:?} vs {:?}",
                response.rect,
                response.interact_rect
            );
            let _ = frame_at(
                &mut app,
                &ctx,
                width,
                height,
                vec![key(egui::Key::Enter, true)],
            );
            let _ = frame_at(
                &mut app,
                &ctx,
                width,
                height,
                vec![key(egui::Key::Enter, false)],
            );
            assert!(
                app.model.section == Section::Account,
                "keyboard did not activate Account"
            );
        }
    }
    #[test]
    fn short_desktop_sidebar_scroll_exposes_and_activates_account() {
        for (width, height) in [
            (1280.0, 400.0),
            (760.0, 400.0),
            (1280.0, 220.0),
            (760.0, 220.0),
        ] {
            let ctx = egui::Context::default();
            let mut app = Bluefin::default();
            app.model.fixture = true;
            app.model.rows = app.model.fixture_rows();
            let _ = frame_at(&mut app, &ctx, width, height, vec![]);
            let _ = frame_at(
                &mut app,
                &ctx,
                width,
                height,
                vec![
                    egui::Event::PointerMoved(egui::pos2(100.0, height * 0.5)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -1000.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let mut output = frame_at(&mut app, &ctx, width, height, vec![]);
            for _ in 0..20 {
                output = frame_at(&mut app, &ctx, width, height, vec![]);
            }
            let rect = labels(&output)
                .into_iter()
                .find(|(text, _)| text == "Account")
                .unwrap_or_else(|| panic!("Account is unreachable at {width}x{height}"))
                .1;
            assert!(
                rect.top() >= 0.0 && rect.bottom() <= height,
                "clipped navigation at {width}x{height}: {rect:?}"
            );
            let pos = rect.center();
            let click = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = frame_at(
                &mut app,
                &ctx,
                width,
                height,
                vec![egui::Event::PointerMoved(pos), click(true)],
            );
            let _ = frame_at(&mut app, &ctx, width, height, vec![click(false)]);
            assert!(
                app.model.section == Section::Account,
                "Account did not activate at {width}x{height}"
            );
        }
    }
    #[test]
    fn narrow_and_desktop_layout_keep_navigation_and_labels_inside_viewport() {
        for width in [320.0, 390.0, 759.0, 760.0, 1280.0] {
            for (connected, account) in [(false, false), (false, true), (true, false)] {
                let ctx = egui::Context::default();
                let mut app = Bluefin::default();
                app.model.fixture = connected;
                if account {
                    app.model.section = Section::Account;
                }
                app.model.rows = app.model.fixture_rows();
                for item in &mut app.model.rows {
                    item.name = "A long library title with multiple words / Une très longue édition de la bibliothèque".into();
                }
                let _ = frame(&mut app, &ctx, width, vec![]);
                let output = frame(&mut app, &ctx, width, vec![]);
                let mut labels = labels(&output);
                // Bluefin Connect is an explicit Account destination. Its code
                // and recovery controls remain reachable by native scrolling.
                if account {
                    // The portrait tab bar can cover y=600. Aim native wheel
                    // events at the actual main-page clip that painted Free TV.
                    let main_scroll_point = output
                        .shapes
                        .iter()
                        .find_map(|shape| {
                            let mut painted = vec![];
                            texts(&shape.shape, &mut painted);
                            painted
                                .iter()
                                .any(|(text, _)| text == "Free TV")
                                .then_some(shape.clip_rect.center())
                        })
                        .expect("Account must render its main-page source controls");
                    for _ in 0..12 {
                        if [
                            "Connect your Bluefin library",
                            "Paste a connection code or launch link",
                            "Resume saved connection",
                            "Explore original fixtures",
                        ]
                        .iter()
                        .all(|required| labels.iter().any(|(text, _)| text == required))
                        {
                            break;
                        }
                        let _ = frame(
                            &mut app,
                            &ctx,
                            width,
                            vec![
                                egui::Event::PointerMoved(main_scroll_point),
                                egui::Event::MouseWheel {
                                    unit: egui::MouseWheelUnit::Point,
                                    delta: egui::vec2(0.0, -500.0),
                                    modifiers: egui::Modifiers::NONE,
                                },
                            ],
                        );
                        for _ in 0..4 {
                            let _ = frame(&mut app, &ctx, width, vec![]);
                        }
                        labels.extend(self::labels(&frame(&mut app, &ctx, width, vec![])));
                    }
                }
                for (text, rect) in &labels {
                    assert!(
                        rect.left() >= -1.0 && rect.right() <= width + 1.0,
                        "{width}: {text:?} overflows {rect:?}"
                    );
                }
                for required in if connected {
                    vec![
                        "Home",
                        "Sports",
                        "TV Shows",
                        "Movies",
                        "Live TV",
                        "Music",
                        "Search",
                        "Collections",
                        "Account",
                        "Sign out",
                    ]
                } else if account {
                    vec![
                        "Connect your Bluefin library",
                        "Paste a connection code or launch link",
                        "Resume saved connection",
                        "Explore original fixtures",
                    ]
                } else {
                    vec![
                        "Home",
                        "Sports",
                        "TV Shows",
                        "Movies",
                        "Live TV",
                        "Music",
                        "Search",
                        "Collections",
                        "Account",
                        "Connect",
                        "Free libraries",
                    ]
                } {
                    assert!(
                        labels.iter().any(|(text, _)| text == required),
                        "missing {required} at {width}"
                    );
                }
                let _ = frame(
                    &mut app,
                    &ctx,
                    width,
                    vec![egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
                assert!(
                    ctx.memory(|m| m.focused().is_some()),
                    "no keyboard focus at {width}"
                );
            }
        }
    }
    #[test]
    fn media_tile_click_selects_real_item_and_exposes_play_action() {
        let ctx = egui::Context::default();
        let mut app = Bluefin::default();
        app.model.fixture = true;
        app.model.rows = app.model.fixture_rows();
        let _ = frame(&mut app, &ctx, 1280.0, vec![]);
        let output = frame(&mut app, &ctx, 1280.0, vec![]);
        let pos = labels(&output)
            .into_iter()
            .find(|(text, _)| text == "Paper moon harbor")
            .unwrap()
            .1
            .center();
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(
            &mut app,
            &ctx,
            1280.0,
            vec![egui::Event::PointerMoved(pos), pointer(true)],
        );
        let _ = frame(&mut app, &ctx, 1280.0, vec![pointer(false)]);
        assert_eq!(app.model.detail.as_ref().unwrap().id, app.model.rows[0].id);
        let output = frame(&mut app, &ctx, 1280.0, vec![]);
        assert!(labels(&output).iter().any(|(text, _)| text == "Play"));
    }
}
