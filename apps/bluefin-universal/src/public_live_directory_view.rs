//! Native public directory presentation. Provider parsing and transport remain shared.
use crate::public_preferences::Preferences;
use eframe::egui;
use futures_util::future::{AbortHandle, Abortable};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::mpsc,
};

#[path = "public_programme_view.rs"]
pub(crate) mod programmes;

type Result<T> = std::result::Result<T, String>;
const PAGE: usize = bluefin_catalog::public_live_directory::PAGE_SIZE;
const MAX_ROWS: usize = 50_000;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    owner: u64,
    epoch: u64,
    enabled: bool,
    country: String,
}
impl Scope {
    fn current(&self, preferences: &Preferences, epoch: u64) -> bool {
        self.enabled
            && preferences.free_tv
            && preferences.tv_directory
            && self.epoch == epoch
            && self.country == preferences.tv_country
    }
    fn request(&self, operation: &str) -> Value {
        json!({"operation":operation,"providerId":"iptv-org",
            "enabled":self.enabled,"freeTVEnabled":self.enabled,"country":self.country})
    }
}
#[derive(Clone)]
pub struct Selection {
    scope: Scope,
    revision: u64,
    pub channel: Value,
}
#[derive(Clone)]
enum Task {
    Page(usize),
    Plan(String),
}
struct Completion {
    scope: Scope,
    generation: u64,
    task: Task,
    result: Result<Value>,
}
struct Window {
    query: String,
    cursors: BTreeMap<usize, Option<String>>,
    pages: BTreeMap<usize, Vec<Value>>,
    lru: VecDeque<usize>,
    counts: BTreeMap<usize, usize>,
    total: Option<usize>,
}
impl Window {
    fn new(query: String) -> Self {
        Self {
            query,
            cursors: BTreeMap::from([(0, None)]),
            pages: BTreeMap::new(),
            lru: VecDeque::new(),
            counts: BTreeMap::new(),
            total: None,
        }
    }
    fn row(&self, index: usize) -> Option<&Value> {
        let start = index / PAGE * PAGE;
        self.pages.get(&start)?.get(index - start)
    }
    fn missing(&self, index: usize) -> Option<usize> {
        if self.total.is_some_and(|total| index >= total) || self.row(index).is_some() {
            return None;
        }
        let start = index / PAGE * PAGE;
        if self.cursors.contains_key(&start) {
            return Some(start);
        }
        self.cursors
            .range(..=start)
            .rev()
            .find_map(|(start, _)| (!self.pages.contains_key(start)).then_some(*start))
    }
    fn accept(&mut self, start: usize, value: Value, scope: &Scope) -> Result<()> {
        if value["schema"] != 1
            || value["providerId"] != "iptv-org"
            || value["sourceUrl"] != bluefin_catalog::public_live_directory::SOURCE_URL
            || !self.cursors.contains_key(&start)
        {
            return Err("The public channel page changed.".into());
        }
        let total = value["total"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .filter(|v| *v <= MAX_ROWS)
            .ok_or("Invalid public channel count.")?;
        let rows = value["items"]
            .as_array()
            .ok_or("Invalid public channel page.")?;
        if start > total
            || rows.len() != PAGE.min(total - start)
            || self.total.is_some_and(|old| old != total)
            || self
                .counts
                .get(&start)
                .is_some_and(|old| *old != rows.len())
        {
            return Err("The channel directory changed. Refresh channels.".into());
        }
        let mut seen = BTreeSet::new();
        for row in rows {
            crate::public_playback::Source::directory(row)?;
            if !seen.insert(row["id"].as_str().unwrap_or(""))
                || scope.country != "unselected" && row["country"] != scope.country
            {
                return Err("The channel page no longer matches its filter.".into());
            }
        }
        let end = start + rows.len();
        if end < total {
            let next = value["nextCursor"]
                .as_str()
                .ok_or("Missing public channel page.")?;
            let mut request = scope.request("publicLiveDirectoryBrowse");
            request["cursor"] = next.into();
            bluefin_catalog::public_live_directory::Request::parse(&request)
                .map_err(str::to_owned)?;
            if next.split(':').nth(1).and_then(|v| v.parse::<usize>().ok()) != Some(end) {
                return Err("The channel page range changed.".into());
            }
            if !self.cursors.contains_key(&end) {
                if self.cursors.len() >= 2048
                    || self.cursors.values().any(|v| v.as_deref() == Some(next))
                {
                    return Err("The public channel directory repeated a page.".into());
                }
                self.cursors.insert(end, Some(next.to_owned()));
            }
        } else if !value["nextCursor"].is_null() {
            return Err("The terminal channel page changed.".into());
        }
        self.total = Some(total);
        self.counts.insert(start, rows.len());
        self.pages.insert(start, rows.clone());
        self.lru.retain(|old| *old != start);
        self.lru.push_back(start);
        while self.pages.len() > 4 {
            if let Some(old) = self.lru.pop_front() {
                self.pages.remove(&old);
            }
        }
        Ok(())
    }
}
pub struct View {
    pub(crate) guide: programmes::Guide,
    owner: u64,
    generation: u64,
    play_revision: u64,
    scope: Option<Scope>,
    pending: Option<AbortHandle>,
    pending_task: Option<Task>,
    paused: bool,
    resume_task: Option<Task>,
    failed: Option<Task>,
    ready: Option<Selection>,
    window: Option<Window>,
    tx: mpsc::Sender<Completion>,
    rx: mpsc::Receiver<Completion>,
    query: String,
    country: String,
    error: String,
}
impl Default for View {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            guide: programmes::Guide::default(),
            owner: 0,
            generation: 0,
            play_revision: 0,
            scope: None,
            pending: None,
            pending_task: None,
            paused: false,
            resume_task: None,
            failed: None,
            ready: None,
            window: None,
            tx,
            rx,
            query: String::new(),
            country: String::new(),
            error: String::new(),
        }
    }
}
impl Drop for View {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl View {
    fn cancel(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.abort();
        }
        self.pending_task = None;
        self.generation = self.generation.wrapping_add(1);
    }
    pub fn suspend(&mut self) {
        self.cancel();
        self.ready = None;
    }
    fn pause_loading(&mut self) {
        self.resume_task = self.pending_task.clone();
        self.suspend();
        self.paused = true;
    }
    fn resume_loading(&mut self) -> Option<Task> {
        self.paused = false;
        self.resume_task.take()
    }
    pub fn retire_selection(&mut self) {
        self.cancel();
        self.play_revision = self.play_revision.wrapping_add(1);
        self.ready = None;
    }
    pub fn invalidate(&mut self) {
        self.retire_selection();
        self.owner = self.owner.wrapping_add(1);
        self.scope = None;
        self.window = None;
        self.paused = false;
        self.resume_task = None;
        self.failed = None;
        self.error.clear();
    }
    fn reconcile(&mut self, preferences: &Preferences, epoch: u64) {
        let enabled = preferences.free_tv && preferences.tv_directory;
        if self.scope.as_ref().is_none_or(|old| {
            old.epoch != epoch || old.enabled != enabled || old.country != preferences.tv_country
        }) {
            self.invalidate();
            self.country = preferences.tv_country.clone();
            self.scope = Some(Scope {
                owner: self.owner,
                epoch,
                enabled,
                country: preferences.tv_country.clone(),
            });
        }
    }
    pub fn admits(&self, preferences: &Preferences, epoch: u64, selection: &Selection) -> bool {
        selection.scope.owner == self.owner
            && selection.scope.current(preferences, epoch)
            && selection.revision == self.play_revision
    }
    pub fn take_play(&mut self) -> Option<Selection> {
        self.ready.take()
    }
    fn launch(&mut self, ctx: &egui::Context, task: Task, input: Value) {
        self.cancel();
        self.paused = false;
        self.resume_task = None;
        self.failed = None;
        self.error.clear();
        let Some(scope) = self.scope.clone().filter(|scope| scope.enabled) else {
            return;
        };
        if let Err(error) = bluefin_catalog::public_live_directory::Request::parse(&input) {
            self.error = error.into();
            return;
        }
        let runtime = match crate::public_transport::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.error = error;
                return;
            }
        };
        let (handle, registration) = AbortHandle::new_pair();
        self.pending = Some(handle);
        self.pending_task = Some(task.clone());
        let (generation, tx, ctx) = (self.generation, self.tx.clone(), ctx.clone());
        runtime.spawn(async move {
            let result = Abortable::new(
                bluefin_catalog::public_live_directory_http::dispatch(&input),
                registration,
            )
            .await;
            if let Ok(result) = result {
                let _ = tx.send(Completion {
                    scope,
                    generation,
                    task,
                    result: result.map_err(str::to_owned),
                });
                ctx.request_repaint();
            }
        });
    }
    fn request_page(&mut self, ctx: &egui::Context, start: usize) {
        if self.pending.is_some() || self.paused {
            return;
        }
        let (Some(scope), Some(window)) = (&self.scope, &self.window) else {
            return;
        };
        let Some(cursor) = window.cursors.get(&start) else {
            return;
        };
        let mut input = scope.request("publicLiveDirectoryBrowse");
        if !window.query.is_empty() {
            input["query"] = window.query.clone().into();
        }
        if let Some(cursor) = cursor {
            input["cursor"] = cursor.clone().into();
        }
        self.launch(ctx, Task::Page(start), input);
    }
    fn resolve(&mut self, ctx: &egui::Context, id: String) {
        let Some(scope) = &self.scope else {
            return;
        };
        let mut input = scope.request("publicLiveDirectoryPlan");
        input["channelId"] = id.clone().into();
        self.play_revision = self.play_revision.wrapping_add(1);
        self.ready = None;
        self.launch(ctx, Task::Plan(id), input);
    }
    pub fn poll(&mut self, preferences: &Preferences, epoch: u64) {
        self.reconcile(preferences, epoch);
        while let Ok(completion) = self.rx.try_recv() {
            if self.scope.as_ref() != Some(&completion.scope)
                || self.generation != completion.generation
                || !completion.scope.current(preferences, epoch)
            {
                continue;
            }
            self.pending = None;
            self.pending_task = None;
            let result = match completion.result {
                Ok(value) => match &completion.task {
                    Task::Page(start) => self
                        .window
                        .as_mut()
                        .ok_or_else(|| "The channel page closed.".to_owned())
                        .and_then(|window| window.accept(*start, value, &completion.scope)),
                    Task::Plan(id) => {
                        if value["id"] != id.as_str()
                            || completion.scope.country != "unselected"
                                && value["country"] != completion.scope.country
                        {
                            Err("The selected channel changed.".into())
                        } else {
                            crate::public_playback::Source::directory(&value).map(|_| {
                                self.ready = Some(Selection {
                                    scope: completion.scope,
                                    revision: self.play_revision,
                                    channel: value,
                                });
                            })
                        }
                    }
                },
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                self.error = error;
                self.failed = Some(completion.task);
            }
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        preferences: &mut Preferences,
        epoch: u64,
        settings: bool,
    ) {
        self.poll(preferences, epoch);
        ui.heading("Public channel directory");
        let mut changed = ui
            .checkbox(
                &mut preferences.tv_directory,
                "Show public channel directory",
            )
            .changed();
        ui.horizontal_wrapped(|ui| {
            ui.label("Broadcaster country");
            ui.add(
                egui::TextEdit::singleline(&mut self.country)
                    .char_limit(10)
                    .desired_width(100.0),
            );
            if ui.button("Apply country filter").clicked() {
                let country = self.country.trim().to_ascii_uppercase();
                if country.is_empty() || country == "UNSELECTED" {
                    preferences.tv_country = "unselected".into();
                    changed = true;
                } else if bluefin_catalog::CountryCode::parse(&country).is_ok() {
                    preferences.tv_country = country;
                    changed = true;
                } else {
                    self.error = "Choose a two-letter country, or unselected.".into();
                }
            }
        });
        ui.small("Country filters the broadcaster's location. Viewing rights and regional restrictions still apply.");
        ui.hyperlink_to(
            "Directory and broadcast-rights policy",
            bluefin_catalog::public_live_directory::RIGHTS_URL,
        );
        if changed {
            self.reconcile(preferences, epoch);
            if let Err(error) = preferences.save() {
                self.error = error;
            }
        }
        if settings || !preferences.free_tv || !preferences.tv_directory {
            if !self.error.is_empty() {
                ui.label(&self.error);
            }
            return;
        }
        let mut search = false;
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .char_limit(256)
                    .hint_text("Search channels and categories")
                    .desired_width(ui.available_width().min(320.0)),
            );
            search = ui.button("Search channels").clicked()
                || field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            if ui.button("Refresh channels").clicked() {
                search = true;
            }
        });
        if self.window.is_none() || search {
            self.cancel();
            self.paused = false;
            self.resume_task = None;
            self.error.clear();
            self.failed = None;
            self.window = Some(Window::new(self.query.trim().to_owned()));
        }
        if !self.error.is_empty() {
            ui.label(&self.error);
            if ui.button("Retry the failed request").clicked() {
                match self.failed.clone() {
                    Some(Task::Page(start)) => self.request_page(&ui.ctx().clone(), start),
                    Some(Task::Plan(id)) => self.resolve(&ui.ctx().clone(), id),
                    None => {}
                }
            }
        }
        if self.paused {
            ui.label("Channel loading is paused.");
            if ui.button("Resume loading").clicked() {
                match self.resume_loading() {
                    Some(Task::Page(start)) => self.request_page(&ui.ctx().clone(), start),
                    Some(Task::Plan(id)) => self.resolve(&ui.ctx().clone(), id),
                    None => {}
                }
            }
        }
        if self.pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading public channels…");
                if ui.button("Cancel loading").clicked() {
                    self.pause_loading();
                }
            });
        }
        let mut missing = None;
        let mut selected = None;
        if let Some(window) = &self.window {
            if window.total == Some(0) {
                ui.label("No public channels match this filter.");
            }
            let count = window.total.unwrap_or(PAGE);
            let row_height = (ui.text_style_height(&egui::TextStyle::Body) * 12.0).max(250.0);
            egui::ScrollArea::vertical().id_salt("public-live-directory")
                .max_height((ui.ctx().content_rect().height() * 0.6).max(180.0))
                .show_rows(ui, row_height, count, |ui, range| {
                    for index in range {
                        if let Some(channel) = window.row(index) {
                            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), row_height), egui::Layout::top_down(egui::Align::Min), |ui| {
                                egui::ScrollArea::vertical().id_salt(("public-channel-description", index))
                                    .max_height(row_height - 8.0).show(ui, |ui| {
                                        let id = channel["id"].as_str().unwrap_or_default();
                                        self.guide.station(ui, id, channel["name"].as_str().unwrap_or("Public channel"), channel["artworkUrl"].as_str());
                                        ui.label(channel["description"].as_str().unwrap_or(""));
                                        self.guide.listings(ui, id);
                                        if ui.button("Watch channel").clicked() { selected = channel["id"].as_str().map(str::to_owned); }
                                        ui.small(channel["credit"].as_str().unwrap_or(""));
                                        ui.hyperlink_to("Broadcaster", channel["sourceUrl"].as_str().unwrap_or(bluefin_catalog::public_live_directory::SOURCE_URL));
                                        ui.hyperlink_to("Broadcast-rights policy", bluefin_catalog::public_live_directory::RIGHTS_URL);
                                    });
                            });
                        } else {
                            missing = missing.or_else(|| window.missing(index));
                            ui.allocate_ui(egui::vec2(ui.available_width(), row_height), |ui| { ui.label("Loading channel…"); });
                        }
                    }
                });
        }
        if let Some(id) = selected {
            self.resolve(&ui.ctx().clone(), id);
        } else if !self.paused
            && self.pending.is_none()
            && self.error.is_empty()
            && let Some(start) = missing
        {
            self.request_page(&ui.ctx().clone(), start);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn channel(index: usize) -> Value {
        json!({"id":format!("public-live-iptv-{index:024x}"),"name":format!("Channel {index}"),
            "description":"Current public broadcaster","streamUrl":format!("https://media.example.org/{index}/index.m3u8"),
            "sourceUrl":"https://broadcaster.example.org/","licenseUrl":bluefin_catalog::public_live_directory::RIGHTS_URL,
            "credit":"Broadcast rights remain with the broadcaster.","country":"US","categories":["news"]})
    }
    fn page(start: usize, total: usize) -> Value {
        let end = (start + PAGE).min(total);
        json!({"schema":1,"providerId":"iptv-org","sourceUrl":bluefin_catalog::public_live_directory::SOURCE_URL,
            "notice":"Broadcaster rights and regional restrictions apply.","total":total,
            "items":(start..end).map(channel).collect::<Vec<_>>(),
            "nextCursor":(end<total).then(|| format!("iptv:{end}:aaaaaaaaaaaaaaaa"))})
    }
    fn scope() -> Scope {
        Scope {
            owner: 1,
            epoch: 2,
            enabled: true,
            country: "US".into(),
        }
    }
    #[test]
    fn channel_window_keeps_four_pages_and_reloads_the_original_range() {
        let mut window = Window::new(String::new());
        for start in [0, 40, 80, 120, 160] {
            window.accept(start, page(start, 200), &scope()).unwrap();
        }
        assert_eq!(window.pages.len(), 4);
        assert!(window.row(0).is_none());
        assert_eq!(window.row(199).unwrap()["name"], "Channel 199");
        assert_eq!(window.missing(0), Some(0));
        window.accept(0, page(0, 200), &scope()).unwrap();
        assert_eq!(window.total, Some(200));
        assert_eq!(window.pages.len(), 4);
        assert_eq!(window.row(0).unwrap()["name"], "Channel 0");
    }
    #[test]
    fn channel_window_rejects_changed_ranges_duplicate_identity_and_filter() {
        for change in ["count", "identity", "country", "cursor"] {
            let mut window = Window::new(String::new());
            let mut value = page(0, 80);
            match change {
                "count" => {
                    value["items"].as_array_mut().unwrap().pop();
                }
                "identity" => value["items"][1] = value["items"][0].clone(),
                "country" => value["items"][0]["country"] = "CA".into(),
                "cursor" => value["nextCursor"] = "iptv:80:aaaaaaaaaaaaaaaa".into(),
                _ => unreachable!(),
            }
            assert!(window.accept(0, value, &scope()).is_err(), "{change}");
            assert!(window.pages.is_empty());
        }
    }
    #[test]
    fn late_channel_plan_and_active_selection_retire_on_source_country_account_and_stop() {
        for change in ["none", "source", "master", "country", "account", "stop"] {
            let mut preferences = Preferences::default();
            preferences.tv_country = "US".into();
            let mut view = View::default();
            view.poll(&preferences, 2);
            let selected = Selection {
                scope: view.scope.clone().unwrap(),
                revision: view.play_revision,
                channel: channel(0),
            };
            let completion = Completion {
                scope: selected.scope.clone(),
                generation: view.generation,
                task: Task::Plan(selected.channel["id"].as_str().unwrap().into()),
                result: Ok(selected.channel.clone()),
            };
            let epoch = match change {
                "source" => {
                    preferences.tv_directory = false;
                    2
                }
                "master" => {
                    preferences.free_tv = false;
                    2
                }
                "country" => {
                    preferences.tv_country = "CA".into();
                    2
                }
                "account" => 3,
                "stop" => {
                    view.retire_selection();
                    2
                }
                _ => 2,
            };
            view.tx.send(completion).unwrap();
            view.poll(&preferences, epoch);
            assert_eq!(view.take_play().is_some(), change == "none", "{change}");
            assert_eq!(
                view.admits(&preferences, epoch, &selected),
                change == "none",
                "{change}"
            );
        }
    }
    #[test]
    fn cancelled_directory_loading_stays_idle_across_frames_until_explicit_resume() {
        let mut preferences = Preferences::default();
        preferences.tv_country = "US".into();
        let mut view = View::default();
        view.poll(&preferences, 2);
        let current = view.scope.clone().unwrap();
        let mut window = Window::new(String::new());
        for start in [0, 40, 80, 120, 160] {
            window.accept(start, page(start, 200), &current).unwrap();
        }
        view.window = Some(window);
        let (handle, _) = AbortHandle::new_pair();
        view.pending = Some(handle);
        view.pending_task = Some(Task::Page(0));
        let late_generation = view.generation;
        view.pause_loading();
        view.tx
            .send(Completion {
                scope: current,
                generation: late_generation,
                task: Task::Page(0),
                result: Ok(page(0, 200)),
            })
            .unwrap();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| view.show(ui, &mut preferences, 2, false));
            });
            assert!(view.paused);
            assert!(
                view.pending.is_none(),
                "Cancel must not relaunch automatic viewport loading"
            );
            assert!(
                view.window.as_ref().unwrap().row(0).is_none(),
                "Late reply must stay retired"
            );
            assert_eq!(view.window.as_ref().unwrap().total, Some(200));
            assert_eq!(view.window.as_ref().unwrap().pages.len(), 4);
        }
        assert!(matches!(view.resume_loading(), Some(Task::Page(0))));
        assert!(!view.paused);
        assert_eq!(view.window.as_ref().unwrap().missing(0), Some(0));
    }
    #[test]
    fn paused_plan_keeps_its_exact_retry_but_source_country_and_account_changes_retire_it() {
        for change in ["resume", "source", "master", "country", "account"] {
            let mut preferences = Preferences::default();
            preferences.tv_country = "US".into();
            let mut view = View::default();
            view.poll(&preferences, 2);
            let id = channel(7)["id"].as_str().unwrap().to_owned();
            let (handle, _) = AbortHandle::new_pair();
            view.pending = Some(handle);
            view.pending_task = Some(Task::Plan(id.clone()));
            view.pause_loading();
            view.suspend();
            let epoch = match change {
                "source" => {
                    preferences.tv_directory = false;
                    2
                }
                "master" => {
                    preferences.free_tv = false;
                    2
                }
                "country" => {
                    preferences.tv_country = "CA".into();
                    2
                }
                "account" => 3,
                _ => 2,
            };
            view.poll(&preferences, epoch);
            if change == "resume" {
                assert!(
                    matches!(view.resume_loading(), Some(Task::Plan(selected)) if selected == id)
                );
            } else {
                assert!(view.resume_loading().is_none(), "{change}");
                assert!(view.pending.is_none(), "{change}");
                assert!(view.take_play().is_none(), "{change}");
            }
        }
    }
}
