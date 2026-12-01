//! Native presentation for the shared public catalog. Account state never enters its transport.
use crate::{protocol::Result, public_preferences::Preferences};
use eframe::egui;
use futures_util::future::{AbortHandle, Abortable};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::mpsc};

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}
fn action(value: &Value, name: &str) -> bool {
    value["permittedActions"]
        .as_array()
        .is_some_and(|a| a.iter().any(|v| v == name))
}
fn complete_book(value: &Value) -> bool {
    text(value, "kind") == "book" && value["hasChildren"] == false && action(value, "read")
}
fn pinned_book(value: &Value) -> bool {
    text(value, "sourceId") == "gutenberg"
        && complete_book(value)
        && matches!(text(value, "id"), "book-11" | "book-1342")
}
fn items(value: &Value) -> Vec<Value> {
    value["items"].as_array().cloned().unwrap_or_default()
}
fn local(input: &Value) -> Result<Option<Value>> {
    let request = bluefin_catalog::free_libraries::Request::parse(input).map_err(str::to_owned)?;
    bluefin_catalog::free_libraries::local_response(&request).map_err(str::to_owned)
}
pub(crate) async fn dispatch(input: &Value) -> Result<Value> {
    if text(input, "operation").starts_with("externalSource") {
        bluefin_catalog::external_sources_http::ExternalSourceClient::new()
            .dispatch(input)
            .await
            .map_err(str::to_owned)
    } else {
        bluefin_catalog::free_libraries_http::FreeLibraryClient::new()
            .map_err(|_| "The public catalog transport is unavailable".to_owned())?
            .dispatch(input)
            .await
            .map_err(str::to_owned)
    }
}

#[derive(Clone, Debug)]
pub struct Selection {
    pub source_id: String,
    pub item_id: String,
    pub owner: u64,
    pub item: Value,
}
#[derive(Clone)]
pub struct Resolved {
    pub selection: Selection,
    pub plan: Value,
    pub audio_revision: Option<u64>,
}
#[derive(Clone)]
struct BrowseRequest {
    source: String,
    parent: Option<String>,
    cursor: Option<String>,
    query: String,
}
struct Window {
    request: BrowseRequest,
    pages: BTreeMap<usize, Vec<Value>>,
    cursors: BTreeMap<usize, Option<String>>,
    frontier: usize,
    total: Option<usize>,
    desired: usize,
}
impl Window {
    fn new(request: BrowseRequest) -> Self {
        Self {
            cursors: BTreeMap::from([(0, request.cursor.clone())]),
            request,
            pages: BTreeMap::new(),
            frontier: 0,
            total: None,
            desired: 0,
        }
    }
    fn at(&self, index: usize) -> Option<&Value> {
        self.pages
            .range(..=index)
            .next_back()
            .and_then(|(start, rows)| rows.get(index - start))
    }
    fn missing(&self, index: usize) -> Option<usize> {
        if self.at(index).is_some() || self.total.is_some_and(|total| index >= total) {
            return None;
        }
        self.cursors
            .range(..=index)
            .next_back()
            .map(|(start, _)| *start)
    }
    fn insert(&mut self, start: usize, page: Value) -> Result<()> {
        if text(&page, "sourceId") != self.request.source || page["schema"] != 1 {
            return Err("The source returned a different catalog".into());
        }
        let rows = items(&page);
        if rows.len() > 50
            || rows
                .iter()
                .any(|v| text(v, "sourceId") != self.request.source)
        {
            return Err("The source returned an invalid page".into());
        }
        let end = start
            .checked_add(rows.len())
            .filter(|end| *end <= 100_000)
            .ok_or("This catalog reached its browsing limit")?;
        if let Some(cursor) = page["nextCursor"].as_str().filter(|v| !v.is_empty()) {
            if rows.is_empty() || cursor.len() > 4096 || self.cursors.len() >= 2048 {
                return Err("This source page made no progress; refine the search".into());
            }
            self.cursors.insert(end, Some(cursor.to_owned()));
        } else {
            self.total = Some(end);
        }
        self.frontier = self.frontier.max(end);
        self.pages.insert(start, rows);
        while self.pages.len() > 4 {
            let remove = self
                .pages
                .keys()
                .copied()
                .filter(|key| *key != start)
                .max_by_key(|key| key.abs_diff(self.desired))
                .ok_or("Catalog window is invalid")?;
            self.pages.remove(&remove);
        }
        Ok(())
    }
}
enum Reply {
    Page(usize, Value),
    Plan(Selection, String, Value),
    Book(Selection, Value),
    Reader(Selection, String, crate::desktop_book_reader::Reader),
}
struct OpenReader {
    selection: Selection,
    country: String,
    reader: crate::desktop_book_reader::Reader,
}
type Completion = (u64, u64, Result<Reply>);

pub struct Libraries {
    owner: u64,
    generation: u64,
    initialized: bool,
    sources: Vec<Value>,
    descriptors: BTreeMap<String, Value>,
    seeds: BTreeMap<String, Vec<Value>>,
    window: Option<Window>,
    history: Vec<BrowseRequest>,
    selected: Option<Value>,
    ready: Option<Resolved>,
    audio: Option<Selection>,
    link: Option<(String, String)>,
    reader: Option<OpenReader>,
    pending: Option<AbortHandle>,
    tx: mpsc::Sender<Completion>,
    rx: mpsc::Receiver<Completion>,
    error: String,
    query: String,
    country: String,
    add_kind: String,
    add_url: String,
    add_title: String,
}
impl Default for Libraries {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            owner: 1,
            generation: 0,
            initialized: false,
            sources: vec![],
            descriptors: BTreeMap::new(),
            seeds: BTreeMap::new(),
            window: None,
            history: vec![],
            selected: None,
            ready: None,
            audio: None,
            link: None,
            reader: None,
            pending: None,
            tx,
            rx,
            error: String::new(),
            query: String::new(),
            country: String::new(),
            add_kind: "rss".into(),
            add_url: String::new(),
            add_title: String::new(),
        }
    }
}
impl Drop for Libraries {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl Libraries {
    pub fn owner(&self) -> u64 {
        self.owner
    }
    pub fn cancel(&mut self) {
        if let Some(handle) = self.pending.take() {
            handle.abort();
        }
        self.generation = self.generation.wrapping_add(1);
        self.ready = None;
        self.audio = None;
        self.link = None;
        self.reader = None;
    }
    pub fn leave_page(&mut self) {
        self.cancel();
        self.window = None;
        self.history.clear();
        self.selected = None;
        self.query.clear();
    }
    pub fn invalidate(&mut self) {
        self.leave_page();
        self.owner = self.owner.wrapping_add(1);
        self.initialized = false;
    }
    fn enabled(&self, preferences: &Preferences, source: &Value) -> bool {
        preferences.enabled
            && preferences
                .sources
                .get(text(source, "id"))
                .copied()
                .unwrap_or(source["defaultEnabled"].as_bool().unwrap_or(false))
            && source["eligibility"]["eligible"] == true
    }
    fn allowed(&self, preferences: &Preferences, item: &Value) -> bool {
        let source_id = text(item, "sourceId");
        self.sources
            .iter()
            .any(|s| text(s, "id") == source_id && self.enabled(preferences, s))
            && !preferences
                .removed
                .contains(&format!("{source_id}|{}", text(item, "id")))
            && !preferences.removed.contains(text(item, "id"))
            && item["allowedCountries"]
                .as_array()
                .is_some_and(|countries| {
                    countries.is_empty()
                        || countries
                            .iter()
                            .any(|country| country.as_str() == Some(preferences.country.as_str()))
                })
    }
    pub fn admits(&self, preferences: &Preferences, selection: &Selection) -> bool {
        selection.owner == self.owner
            && text(&selection.item, "sourceId") == selection.source_id
            && text(&selection.item, "id") == selection.item_id
            && self.allowed(preferences, &selection.item)
    }
    pub fn take_audio(&mut self) -> Option<Selection> {
        self.audio.take()
    }
    pub fn take_play(&mut self) -> Option<Resolved> {
        self.ready.take()
    }
    pub(crate) fn refresh(&mut self, preferences: &Preferences) -> Result<()> {
        self.sources.clear();
        self.descriptors.clear();
        self.seeds.clear();
        let response =
            local(&json!({"operation":"freeLibrarySources","country":preferences.country}))?
                .ok_or("The bundled source registry is unavailable")?;
        self.sources = response["sources"]
            .as_array()
            .cloned()
            .ok_or("Invalid source registry")?;
        for descriptor in &preferences.custom_sources {
            let inspected = bluefin_catalog::external_sources::inspect(
                &json!({"operation":"externalSourceInspect",
                "source":descriptor,"country":preferences.country}),
            )
            .map_err(str::to_owned)?;
            let source = inspected["source"].clone();
            self.descriptors.insert(
                text(&source, "id").to_owned(),
                inspected["descriptor"].clone(),
            );
            self.sources.push(source);
        }
        self.sources
            .sort_by_key(|source| !text(source, "id").starts_with("custom-"));
        for source in &self.sources {
            let id = text(source, "id");
            if !self.enabled(preferences, source) || self.descriptors.contains_key(id) {
                continue;
            }
            if let Some(page) = local(&json!({"operation":"freeLibraryBrowse","sourceId":id,
                "enabled":true,"freeLibrariesEnabled":true,"country":preferences.country}))?
            {
                self.seeds.insert(id.to_owned(), items(&page));
            }
        }
        self.country = preferences.country.clone();
        self.initialized = true;
        Ok(())
    }
    pub(crate) fn input(&self, preferences: &Preferences, source: &str, suffix: &str) -> Value {
        let mut value = json!({"operation":format!("freeLibrary{suffix}"),"sourceId":source,
            "enabled":true,"freeLibrariesEnabled":true,"country":preferences.country});
        if let Some(descriptor) = self.descriptors.get(source) {
            value["operation"] = format!("externalSource{suffix}").into();
            value["source"] = descriptor.clone();
        }
        value
    }
    fn launch(
        &mut self,
        ctx: &egui::Context,
        work: impl std::future::Future<Output = Result<Reply>> + Send + 'static,
    ) {
        self.cancel();
        self.error.clear();
        let runtime = match crate::public_transport::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.error = error;
                return;
            }
        };
        let (handle, registration) = AbortHandle::new_pair();
        self.pending = Some(handle);
        let (owner, generation, tx, ctx) =
            (self.owner, self.generation, self.tx.clone(), ctx.clone());
        runtime.spawn(async move {
            if let Ok(result) = Abortable::new(work, registration).await {
                let _ = tx.send((owner, generation, result));
                ctx.request_repaint();
            }
        });
    }
    fn request_page(&mut self, ctx: &egui::Context, preferences: &Preferences, start: usize) {
        if self.pending.is_some() {
            return;
        }
        let Some(window) = &self.window else {
            return;
        };
        let Some(cursor) = window.cursors.get(&start) else {
            return;
        };
        let mut input = self.input(preferences, &window.request.source, "Browse");
        if let Some(cursor) = cursor {
            input["cursor"] = cursor.clone().into();
        }
        if let Some(parent) = &window.request.parent {
            input["parentItemId"] = parent.clone().into();
        }
        if !window.request.query.is_empty() {
            input["query"] = window.request.query.clone().into();
        }
        self.launch(ctx, async move {
            // A filtered provider page may be empty but have a valid next cursor.
            // Bound the work and avoid treating that page as a terminal catalog.
            for _ in 0..5 {
                let page = dispatch(&input).await?;
                if !items(&page).is_empty() || page["nextCursor"].as_str().is_none() {
                    return Ok(Reply::Page(start, page));
                }
                let next = page["nextCursor"].as_str().ok_or("Invalid source cursor")?;
                if input["cursor"] == next {
                    return Err("The source repeated its page cursor".into());
                }
                input["cursor"] = next.into();
            }
            Err("These source pages contain no available works; refine the search".into())
        });
    }
    fn open(&mut self, ctx: &egui::Context, preferences: &Preferences, request: BrowseRequest) {
        self.cancel();
        self.selected = None;
        self.query = request.query.clone();
        self.window = Some(Window::new(request));
        self.request_page(ctx, preferences, 0);
    }
    fn resolve(
        &mut self,
        ctx: &egui::Context,
        preferences: &Preferences,
        item: Value,
        choice: &str,
    ) {
        let view_image =
            choice == "viewImage" && text(&item, "kind") == "image" && item["hasChildren"] == false;
        let choice = if view_image { "download" } else { choice };
        if !self.allowed(preferences, &item) || !action(&item, choice) {
            self.error = "This action is not available for the selected source".into();
            return;
        }
        if choice == "play" && matches!(text(&item, "kind"), "audio" | "audiobook") {
            self.queue_audio(preferences, item);
            return;
        }
        let source = text(&item, "sourceId").to_owned();
        let id = text(&item, "id").to_owned();
        let mut input = self.input(preferences, &source, "Plan");
        input["itemId"] = id.clone().into();
        input["action"] = choice.into();
        if self.descriptors.contains_key(&source)
            && let Some(cursor) = item["catalogCursor"].as_str()
        {
            input["cursor"] = cursor.into();
        }
        let selection = Selection {
            source_id: source,
            item_id: id,
            owner: self.owner,
            item,
        };
        if choice == "read" && pinned_book(&selection.item) {
            let input = json!({"operation":"freeLibraryReadText","sourceId":selection.source_id,
                "itemId":selection.item_id,"country":preferences.country,"enabled":true,"freeLibrariesEnabled":true});
            self.launch(ctx, async move {
                let value = bluefin_catalog::free_books_http::FreeBookClient::new()
                    .read(&input)
                    .await
                    .map_err(str::to_owned)?;
                Ok(Reply::Book(selection, value))
            });
            return;
        }
        let native_resource = view_image || choice == "read" && complete_book(&selection.item);
        let country = preferences.country.clone();
        let choice = choice.to_owned();
        self.launch(ctx, async move {
            let plan = dispatch(&input).await?;
            let mime = text(&plan, "mimeType")
                .split(';')
                .next()
                .unwrap_or("")
                .trim();
            if native_resource
                && (choice == "read" && mime == "text/plain"
                    || view_image && matches!(mime, "image/png" | "image/jpeg"))
            {
                input["operation"] = if input["operation"] == "externalSourcePlan" {
                    "externalSourceResource"
                } else {
                    "freeLibraryResource"
                }
                .into();
                let value = bluefin_catalog::public_resources_http::PublicResourceClient::new()
                    .read(&input)
                    .await
                    .map_err(str::to_owned)?;
                // Decode bounded pixels/text on the catalog worker, before the UI receives it.
                let reader = crate::desktop_book_reader::Reader::decode(&input, value)?;
                Ok(Reply::Reader(selection, country, reader))
            } else {
                // PDF and unsupported image formats retain the freshly resolved explicit handoff.
                Ok(Reply::Plan(selection, choice, plan))
            }
        });
    }
    pub fn poll(&mut self, preferences: &Preferences) {
        if self.reader.as_ref().is_some_and(|open| {
            preferences.country != open.country
                || !self.admits(preferences, &open.selection)
                || self.selected.as_ref().is_none_or(|item| {
                    text(item, "id") != open.selection.item_id
                        || text(item, "sourceId") != open.selection.source_id
                })
        }) {
            self.reader = None;
        }
        while let Ok((owner, generation, result)) = self.rx.try_recv() {
            if owner != self.owner || generation != self.generation {
                continue;
            }
            self.pending = None;
            match result {
                Ok(Reply::Page(start, page)) => {
                    if let Some(window) = &mut self.window {
                        if let Err(error) = window.insert(start, page) {
                            self.error = error;
                        }
                    }
                }
                Ok(Reply::Book(selection, value)) => {
                    if !self.admits(preferences, &selection)
                        || preferences.country != "US"
                        || self.selected.as_ref().is_none_or(|item| {
                            text(item, "id") != selection.item_id
                                || text(item, "sourceId") != selection.source_id
                        })
                    {
                        continue;
                    }
                    match crate::desktop_book_reader::Book::decode(
                        value,
                        &selection.source_id,
                        &selection.item_id,
                    ) {
                        Ok(book) if self.allowed(preferences, &book.item) => {
                            self.reader = Some(OpenReader {
                                selection,
                                country: preferences.country.clone(),
                                reader: crate::desktop_book_reader::Reader::Book(book),
                            })
                        }
                        Ok(_) => {
                            self.error =
                                "This book is unavailable under the current source settings.".into()
                        }
                        Err(error) => self.error = error,
                    }
                }
                Ok(Reply::Reader(selection, country, reader)) => {
                    if country != preferences.country
                        || !self.admits(preferences, &selection)
                        || !self.allowed(preferences, reader.item())
                        || self.selected.as_ref().is_none_or(|item| {
                            text(item, "id") != selection.item_id
                                || text(item, "sourceId") != selection.source_id
                        })
                    {
                        continue;
                    }
                    self.reader = Some(OpenReader {
                        selection,
                        country,
                        reader,
                    });
                }
                Ok(Reply::Plan(selection, choice, plan)) => {
                    if !self.admits(preferences, &selection) {
                        continue;
                    }
                    if plan["schema"] != 1
                        || text(&plan, "sourceId") != selection.source_id
                        || text(&plan, "itemId") != selection.item_id
                        || text(&plan["item"], "sourceId") != selection.source_id
                        || text(&plan["item"], "id") != selection.item_id
                        || !self.allowed(preferences, &plan["item"])
                        || !action(&plan["item"], &choice)
                    {
                        self.error =
                            "The publisher changed this title; open its source again".into();
                        continue;
                    }
                    match bluefin_catalog::external_sources::public_url(text(&plan, "streamUrl")) {
                        Err(error) => self.error = error.into(),
                        Ok(_) if choice == "play" => {
                            self.ready = Some(Resolved {
                                selection,
                                plan,
                                audio_revision: None,
                            })
                        }
                        Ok(url) => {
                            let label = if choice == "read" {
                                "Open in the system reader"
                            } else {
                                "Save the original file"
                            };
                            self.link = Some((label.into(), url.into()));
                        }
                    }
                }
                Err(error) => self.error = error,
            }
        }
    }
    fn queue_audio(&mut self, preferences: &Preferences, item: Value) {
        if !self.allowed(preferences, &item) {
            return;
        }
        self.cancel();
        self.audio = Some(Selection {
            source_id: text(&item, "sourceId").into(),
            item_id: text(&item, "id").into(),
            owner: self.owner,
            item,
        });
    }
    fn save(&mut self, preferences: &Preferences) {
        self.invalidate();
        if let Err(error) = preferences.save() {
            self.error = error;
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        preferences: &mut Preferences,
        scope: &str,
        settings: bool,
    ) {
        if !self.initialized
            && let Err(error) = self.refresh(preferences)
        {
            self.error = error;
            self.initialized = true;
        }
        if settings {
            self.settings(ui, preferences);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading("Free libraries");
            ui.small("Independent films, music and books from their publishers");
        });
        if !preferences.enabled {
            ui.label("Free libraries are off. Change Libraries & sources to restore them.");
            return;
        }
        if let Some(open) = &mut self.reader {
            if open.reader.show(ui) {
                self.reader = None;
            }
            return;
        }
        if self.pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Opening the selected source…");
                if ui.button("Cancel").clicked() {
                    self.cancel();
                }
            });
        }
        if !self.error.is_empty() {
            ui.label(&self.error);
            if ui.button("Retry this page").clicked() {
                self.error.clear();
                if let Some(window) = &self.window {
                    let start = window.missing(window.desired).unwrap_or(0);
                    self.request_page(&ui.ctx().clone(), preferences, start);
                }
            }
        }
        if let Some((label, url)) = &self.link {
            ui.hyperlink_to(label, url);
            ui.small("The publisher's file opens with your device's reader or download handler.");
        }
        if let Some(item) = self.selected.clone() {
            self.detail(ui, preferences, item);
            return;
        }
        if self.window.is_some() {
            self.browse(ui, preferences);
            return;
        }
        for source in self.sources.clone() {
            let id = text(&source, "id").to_owned();
            if !preferences
                .sources
                .get(&id)
                .copied()
                .unwrap_or(source["defaultEnabled"] == true)
            {
                continue;
            }
            let media = source["mediaTypes"].as_array().cloned().unwrap_or_default();
            if scope == "music"
                && !media
                    .iter()
                    .any(|v| matches!(v.as_str(), Some("audio" | "audiobook" | "book")))
            {
                continue;
            }
            if scope == "movies" && !media.iter().any(|v| v == "movie") {
                continue;
            }
            ui.add_space(14.0);
            ui.heading(text(&source, "title"));
            ui.label(text(&source, "description"));
            if !self.enabled(preferences, &source) {
                ui.label(text(&source["eligibility"], "reason"));
                continue;
            }
            if ui
                .button(format!("Browse {}", text(&source, "title")))
                .clicked()
            {
                self.history.clear();
                self.open(
                    &ui.ctx().clone(),
                    preferences,
                    BrowseRequest {
                        source: id.clone(),
                        parent: None,
                        cursor: None,
                        query: String::new(),
                    },
                );
                return;
            }
            for item in self.seeds.get(&id).cloned().unwrap_or_default() {
                if !self.allowed(preferences, &item) {
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button(text(&item, "title")).clicked() {
                        self.selected = Some(item.clone());
                    }
                    ui.small(text(&item, "creator"));
                    ui.small(text(&item["license"], "label"));
                });
            }
        }
    }
    fn browse(&mut self, ui: &mut egui::Ui, preferences: &Preferences) {
        if ui.button("Back").clicked() {
            if let Some(request) = self.history.pop() {
                self.open(&ui.ctx().clone(), preferences, request);
            } else {
                self.leave_page();
            }
            return;
        }
        let source = self.window.as_ref().unwrap().request.source.clone();
        let title = self
            .sources
            .iter()
            .find(|s| text(s, "id") == source)
            .map(|s| text(s, "title").to_owned())
            .unwrap_or(source.clone());
        ui.heading(title);
        let searchable = self
            .sources
            .iter()
            .any(|s| text(s, "id") == source && s["supportsSearch"] == true);
        if searchable {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Search this source")
                        .char_limit(200),
                );
                if ui.button("Search").clicked() {
                    let mut request = self.window.as_ref().unwrap().request.clone();
                    request.query = self.query.trim().to_owned();
                    request.cursor = None;
                    self.open(&ui.ctx().clone(), preferences, request);
                }
            });
        }
        let total = self
            .window
            .as_ref()
            .unwrap()
            .total
            .unwrap_or(self.window.as_ref().unwrap().frontier + 1);
        let mut missing = None;
        let mut select = None;
        egui::ScrollArea::vertical()
            .id_salt(("public-catalog", &source))
            .max_height(ui.available_height().max(240.0))
            .show_rows(ui, 72.0, total, |ui, range| {
                let window = self.window.as_mut().unwrap();
                window.desired = range.start;
                for index in range {
                    if let Some(item) = window.at(index).cloned() {
                        if preferences.removed.contains(&format!(
                            "{}|{}",
                            text(&item, "sourceId"),
                            text(&item, "id")
                        )) {
                            ui.label("Title removed from this device");
                            continue;
                        }
                        ui.vertical(|ui| {
                            if ui.button(text(&item, "title")).clicked() {
                                select = Some(item.clone());
                            }
                            ui.small(text(&item, "creator"));
                        });
                    } else {
                        ui.label("Loading this range…");
                        if missing.is_none() {
                            missing = window.missing(index);
                        }
                    }
                }
            });
        if let Some(item) = select {
            self.cancel();
            self.selected = Some(item);
        } else if self.error.is_empty()
            && let Some(start) = missing
        {
            self.request_page(&ui.ctx().clone(), preferences, start);
        }
        if total == 0 && self.pending.is_none() {
            ui.label("No available titles in this source page.");
        }
    }
    fn detail(&mut self, ui: &mut egui::Ui, preferences: &mut Preferences, item: Value) {
        if ui.button("Back").clicked() {
            self.cancel();
            self.selected = None;
            return;
        }
        ui.heading(text(&item, "title"));
        ui.label(text(&item, "creator"));
        ui.label(text(&item, "description"));
        ui.label(text(&item, "attribution"));
        ui.small(text(&item["license"], "label"));
        for (label, url) in [
            ("Original source", text(&item, "sourceUrl")),
            ("License and use terms", text(&item["license"], "url")),
        ] {
            if bluefin_catalog::external_sources::public_url(url).is_ok() {
                ui.hyperlink_to(label, url);
            }
        }
        if let Some(art) = item.get("artwork").filter(|v| !v.is_null()) {
            ui.small(text(art, "attribution"));
            for key in ["sourceUrl", "licenseUrl"] {
                let url = text(art, key);
                if bluefin_catalog::external_sources::public_url(url).is_ok() {
                    ui.hyperlink_to(
                        if key == "sourceUrl" {
                            "Artwork source"
                        } else {
                            "Artwork license"
                        },
                        url,
                    );
                }
            }
        }
        if !self.allowed(preferences, &item) {
            ui.label("This title is unavailable under the current source settings.");
            return;
        }
        if item["hasChildren"] == true
            && text(&item, "kind") == "audiobook"
            && ui.button("Play audiobook").clicked()
        {
            self.queue_audio(preferences, item.clone());
        }
        if item["hasChildren"] == true && ui.button("Browse chapters or collection").clicked() {
            if self.history.len() >= 16 {
                self.error = "Return to an earlier collection before opening another".into();
                return;
            }
            if let Some(window) = &self.window {
                self.history.push(window.request.clone());
            }
            let source = text(&item, "sourceId").to_owned();
            let external = self.descriptors.contains_key(&source);
            self.open(
                &ui.ctx().clone(),
                preferences,
                BrowseRequest {
                    source,
                    parent: (!external).then(|| text(&item, "id").to_owned()),
                    cursor: external.then(|| text(&item, "catalogCursor").to_owned()),
                    query: String::new(),
                },
            );
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if text(&item, "kind") == "image"
                && item["hasChildren"] == false
                && action(&item, "download")
                && ui
                    .add_enabled(self.pending.is_none(), egui::Button::new("View image"))
                    .clicked()
            {
                self.resolve(&ui.ctx().clone(), preferences, item.clone(), "viewImage");
            }
            for (choice, label) in [
                ("play", "Play"),
                (
                    "read",
                    if complete_book(&item) {
                        "Read"
                    } else {
                        "Open in external reader"
                    },
                ),
                ("download", "Prepare download"),
            ] {
                if action(&item, choice)
                    && ui
                        .add_enabled(self.pending.is_none(), egui::Button::new(label))
                        .clicked()
                {
                    self.resolve(&ui.ctx().clone(), preferences, item.clone(), choice);
                }
            }
        });
        if ui
            .button("Remove from this device's free library")
            .clicked()
        {
            preferences.removed.insert(format!(
                "{}|{}",
                text(&item, "sourceId"),
                text(&item, "id")
            ));
            self.save(preferences);
        }
    }
    fn settings(&mut self, ui: &mut egui::Ui, preferences: &mut Preferences) {
        ui.heading("Libraries & sources");
        ui.label(
            "Source choices are saved on this device. Your connected library remains separate.",
        );
        let mut changed = ui
            .checkbox(&mut preferences.enabled, "Show free libraries")
            .changed();
        ui.horizontal_wrapped(|ui| {
            ui.label("Country (two-letter code)");
            ui.add(
                egui::TextEdit::singleline(&mut self.country)
                    .char_limit(10)
                    .desired_width(140.0),
            );
            if ui.button("Apply country").clicked() {
                let country = self.country.trim().to_ascii_uppercase();
                if country == "UNSELECTED" {
                    preferences.country = "unselected".into();
                    changed = true;
                } else if country.len() == 2 && country.bytes().all(|b| b.is_ascii_uppercase()) {
                    preferences.country = country;
                    changed = true;
                } else {
                    self.error = "Use a two-letter country code, or unselected".into();
                }
            }
        });
        ui.small("Choose your actual country before enabling region-limited public-domain works.");
        for source in self.sources.clone() {
            let id = text(&source, "id").to_owned();
            let mut enabled = preferences
                .sources
                .get(&id)
                .copied()
                .unwrap_or(source["defaultEnabled"] == true);
            ui.horizontal_wrapped(|ui| {
                if ui.checkbox(&mut enabled, text(&source, "title")).changed() {
                    preferences.sources.insert(id.clone(), enabled);
                    changed = true;
                }
                if self.descriptors.contains_key(&id) && ui.button("Remove source").clicked() {
                    if let Some(descriptor) = self.descriptors.get(&id) {
                        preferences.custom_sources.retain(|d| d != descriptor);
                    }
                    preferences.sources.remove(&id);
                    changed = true;
                }
            });
            ui.small(text(&source, "description"));
            if source["eligibility"]["eligible"] != true {
                ui.label(text(&source["eligibility"], "reason"));
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Restore removed titles").clicked() {
                preferences.removed.clear();
                changed = true;
            }
            if ui.button("Restore source defaults").clicked() {
                preferences.sources.clear();
                changed = true;
            }
        });
        ui.separator();
        ui.heading("Add a public source");
        egui::ComboBox::from_id_salt("public-source-kind")
            .selected_text(&self.add_kind)
            .show_ui(ui, |ui| {
                for kind in [
                    "rss", "opds", "peertube", "catalog", "m3u", "website", "youtube",
                ] {
                    ui.selectable_value(&mut self.add_kind, kind.into(), kind);
                }
            });
        ui.add(
            egui::TextEdit::singleline(&mut self.add_url)
                .hint_text("Public HTTPS feed or website URL")
                .char_limit(3072)
                .desired_width(f32::INFINITY),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.add_title)
                .hint_text("Optional source title")
                .char_limit(120),
        );
        ui.small("RSS, OPDS, public PeerTube and M3U playlists are browsed on demand. Websites and YouTube open at the publisher.");
        if ui.button("Add source").clicked() {
            let descriptor = json!({"kind":self.add_kind,"url":self.add_url.trim(),"title":if self.add_title.trim().is_empty(){None}else{Some(self.add_title.trim())}});
            match bluefin_catalog::external_sources::inspect(
                &json!({"operation":"externalSourceInspect","source":descriptor,"country":preferences.country}),
            ) {
                Ok(value) => {
                    let descriptor = value["descriptor"].clone();
                    if preferences.custom_sources.len() >= 32 {
                        self.error = "This device supports up to 32 added sources".into();
                    } else if !preferences.custom_sources.contains(&descriptor) {
                        preferences.custom_sources.push(descriptor);
                        preferences
                            .sources
                            .insert(text(&value["source"], "id").into(), true);
                        self.add_url.clear();
                        self.add_title.clear();
                        changed = true;
                    }
                }
                Err(error) => self.error = error.into(),
            }
        }
        if changed {
            self.save(preferences);
        }
        if !self.error.is_empty() {
            ui.label(&self.error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> BrowseRequest {
        BrowseRequest {
            source: "blender".into(),
            parent: None,
            cursor: None,
            query: String::new(),
        }
    }
    fn page(start: usize, count: usize, more: bool) -> Value {
        json!({"schema":1,"sourceId":"blender","items":(start..start+count).map(|i|json!({"sourceId":"blender","id":format!("item-{i}")})).collect::<Vec<_>>(),"nextCursor":more.then(||format!("cursor-{}",start+count))})
    }
    #[test]
    fn variable_pages_evict_and_reload_by_exact_cursor() {
        let mut window = Window::new(request());
        let mut start = 0;
        for count in [3, 20, 7, 20, 4, 20] {
            window.desired = start;
            window.insert(start, page(start, count, true)).unwrap();
            start += count;
        }
        assert_eq!(window.pages.len(), 4);
        assert!(window.at(0).is_none());
        assert_eq!(window.missing(3), Some(3));
        assert_eq!(window.cursors.get(&3), Some(&Some("cursor-3".into())));
        window.desired = 0;
        window.insert(0, page(0, 3, true)).unwrap();
        assert_eq!(text(window.at(0).unwrap(), "id"), "item-0");
        assert_eq!(window.frontier, 74);
        window.insert(74, page(74, 2, false)).unwrap();
        assert_eq!(window.total, Some(76));
        window.insert(3, page(3, 20, true)).unwrap();
        assert_eq!(window.total, Some(76));
    }
    #[test]
    fn source_and_oversized_page_are_rejected() {
        let mut window = Window::new(request());
        let mut bad = page(0, 1, false);
        bad["sourceId"] = "other".into();
        assert!(window.insert(0, bad).is_err());
        assert!(window.insert(0, page(0, 51, false)).is_err());
    }
    #[test]
    fn empty_nonterminal_page_cannot_loop() {
        let mut window = Window::new(request());
        assert!(window.insert(0, page(0, 0, true)).is_err());
    }
    #[test]
    fn switch_removal_country_and_account_revision_fence_selected_work() {
        let mut libraries = Libraries::default();
        let mut prefs = Preferences::default();
        libraries.refresh(&prefs).unwrap();
        let item = libraries.seeds["blender"][0].clone();
        let selection = Selection {
            source_id: "blender".into(),
            item_id: text(&item, "id").into(),
            owner: libraries.owner,
            item,
        };
        assert!(libraries.admits(&prefs, &selection));
        prefs.enabled = false;
        assert!(!libraries.admits(&prefs, &selection));
        prefs.enabled = true;
        prefs
            .removed
            .insert(format!("blender|{}", selection.item_id));
        assert!(!libraries.admits(&prefs, &selection));
        prefs.removed.clear();
        libraries.invalidate();
        assert!(!libraries.admits(&prefs, &selection));
    }
    #[test]
    fn startup_does_not_fetch_added_sources() {
        let mut libraries = Libraries::default();
        let mut prefs = Preferences::default();
        prefs
            .custom_sources
            .push(json!({"kind":"rss","url":"https://feeds.example.org/show.xml"}));
        libraries.refresh(&prefs).unwrap();
        assert_eq!(libraries.descriptors.len(), 1);
        assert!(libraries.seeds.keys().all(|id| !id.starts_with("custom-")));
        assert!(libraries.pending.is_none());
    }
    #[test]
    fn canceled_completion_cannot_reopen_a_source_or_start_playback() {
        let mut libraries = Libraries::default();
        let prefs = Preferences::default();
        libraries.refresh(&prefs).unwrap();
        let owner = libraries.owner;
        let generation = libraries.generation;
        libraries.window = Some(Window::new(request()));
        libraries.cancel();
        libraries
            .tx
            .send((owner, generation, Ok(Reply::Page(0, page(0, 3, false)))))
            .unwrap();
        libraries.poll(&prefs);
        assert!(libraries.window.as_ref().unwrap().pages.is_empty());
        assert!(libraries.take_play().is_none());
    }
    #[test]
    fn complete_book_reply_is_fenced_by_cancel_selection_source_country_and_account() {
        use sha2::{Digest, Sha256};
        let mut libraries = Libraries::default();
        let mut prefs = Preferences::default();
        prefs.country = "US".into();
        prefs.sources.insert("gutenberg".into(), true);
        libraries.refresh(&prefs).unwrap();
        // The full source is remote; preserve the old pinned-read contract with an explicit fixture.
        let (_, resource) = crate::desktop_book_reader::tests::resource_fixture("Fixture");
        let mut item = resource["item"].clone();
        item["id"] = "book-11".into();
        let selection = Selection {
            source_id: "gutenberg".into(),
            item_id: "book-11".into(),
            owner: libraries.owner,
            item: item.clone(),
        };
        let body = "Complete synthetic UI fixture text";
        let digest = Sha256::digest(body.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let response = json!({"schema":1,"sourceId":"gutenberg","itemId":"book-11","mimeType":"text/plain","byteCount":body.len(),"contentSha256":digest,"item":item,"text":body});
        libraries.selected = Some(selection.item.clone());
        libraries
            .tx
            .send((
                libraries.owner,
                libraries.generation,
                Ok(Reply::Book(selection.clone(), response.clone())),
            ))
            .unwrap();
        libraries.poll(&prefs);
        assert!(libraries.reader.is_some());
        prefs.sources.insert("gutenberg".into(), false);
        libraries.poll(&prefs);
        assert!(libraries.reader.is_none());
        prefs.sources.insert("gutenberg".into(), true);
        let generation = libraries.generation;
        libraries.cancel();
        libraries
            .tx
            .send((
                libraries.owner,
                generation,
                Ok(Reply::Book(selection.clone(), response.clone())),
            ))
            .unwrap();
        libraries.poll(&prefs);
        assert!(libraries.reader.is_none());
        libraries.selected = None;
        libraries
            .tx
            .send((
                libraries.owner,
                libraries.generation,
                Ok(Reply::Book(selection.clone(), response.clone())),
            ))
            .unwrap();
        libraries.poll(&prefs);
        assert!(libraries.reader.is_none());
        libraries.selected = Some(selection.item.clone());
        prefs.country = "GB".into();
        libraries
            .tx
            .send((
                libraries.owner,
                libraries.generation,
                Ok(Reply::Book(selection.clone(), response.clone())),
            ))
            .unwrap();
        libraries.poll(&prefs);
        assert!(libraries.reader.is_none());
        prefs.country = "US".into();
        let owner = libraries.owner;
        let generation = libraries.generation;
        libraries.invalidate();
        libraries
            .tx
            .send((owner, generation, Ok(Reply::Book(selection, response))))
            .unwrap();
        libraries.poll(&prefs);
        assert!(libraries.reader.is_none());
    }

    #[test]
    fn dynamic_reader_reply_rechecks_country_source_selection_and_account() {
        use crate::desktop_book_reader::{Reader, tests::resource_fixture};
        for retirement in [
            "none",
            "country",
            "source",
            "selection",
            "account",
            "cancel",
            "remove",
        ] {
            let mut libraries = Libraries::default();
            let mut prefs = Preferences::default();
            prefs.country = "US".into();
            prefs.sources.insert("gutenberg".into(), true);
            libraries.refresh(&prefs).unwrap();
            let (input, response) = resource_fixture("Complete dynamic catalog fixture");
            let selection = Selection {
                source_id: "gutenberg".into(),
                item_id: "ebook-42".into(),
                owner: libraries.owner,
                item: response["item"].clone(),
            };
            libraries.selected = Some(selection.item.clone());
            let owner = libraries.owner;
            let generation = libraries.generation;
            let reader = Reader::decode(&input, response).unwrap();
            match retirement {
                "country" => prefs.country = "GB".into(),
                "source" => {
                    prefs.sources.insert("gutenberg".into(), false);
                }
                "selection" => libraries.selected = None,
                "account" => libraries.invalidate(),
                "cancel" => libraries.cancel(),
                "remove" => {
                    prefs.removed.insert("gutenberg|ebook-42".into());
                }
                _ => {}
            }
            libraries
                .tx
                .send((
                    owner,
                    generation,
                    Ok(Reply::Reader(selection, "US".into(), reader)),
                ))
                .unwrap();
            libraries.poll(&prefs);
            assert_eq!(
                libraries.reader.is_some(),
                retirement == "none",
                "{retirement}"
            );
            if retirement == "none" {
                prefs.sources.insert("gutenberg".into(), false);
                libraries.poll(&prefs);
                assert!(
                    libraries.reader.is_none(),
                    "an already open reader retires on opt-out"
                );
            }
        }
    }
}
