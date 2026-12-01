//! Bounded public audio queues contain catalog metadata, never resolved media URLs.
//! Every chapter change resolves a new shared plan under the current source owner.
use crate::{
    protocol::Result,
    public_libraries::{Libraries, Resolved, Selection, dispatch},
    public_preferences::Preferences,
};
use eframe::egui;
use futures_util::future::{AbortHandle, Abortable};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeSet, sync::mpsc};

const MAX_TRACKS: usize = 500;
const MAX_PAGES: usize = 128;
const MAX_SAVED_BYTES: usize = 1024 * 1024;

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}
fn playable(item: &Value) -> bool {
    matches!(text(item, "kind"), "audio" | "audiobook")
        && item["hasChildren"] != true
        && item["permittedActions"]
            .as_array()
            .is_some_and(|actions| actions.iter().any(|action| action == "play"))
}
fn metadata(item: &Value) -> Value {
    let mut result = serde_json::Map::new();
    for key in [
        "id",
        "sourceId",
        "kind",
        "title",
        "creator",
        "description",
        "sourceUrl",
        "license",
        "attribution",
        "allowedCountries",
        "durationSeconds",
        "language",
        "artwork",
        "permittedActions",
        "hasChildren",
        "catalogCursor",
    ] {
        if let Some(value) = item.get(key) {
            result.insert(key.into(), value.clone());
        }
    }
    Value::Object(result)
}
fn selection(item: &Value, owner: u64) -> Selection {
    Selection {
        source_id: text(item, "sourceId").into(),
        item_id: text(item, "id").into(),
        owner,
        item: item.clone(),
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u8,
    tracks: Vec<Value>,
    index: usize,
    collection: Option<Value>,
    repeat_mode: String,
}
impl Saved {
    fn validate(&self) -> Result<()> {
        let source = self
            .tracks
            .first()
            .map(|item| text(item, "sourceId"))
            .unwrap_or("");
        let mut ids = BTreeSet::new();
        if self.version != 1
            || self.tracks.is_empty()
            || self.tracks.len() > MAX_TRACKS
            || self.index >= self.tracks.len()
            || !["off", "all", "one"].contains(&self.repeat_mode.as_str())
            || source.is_empty()
            || self.tracks.iter().any(|item| {
                !playable(item)
                    || text(item, "sourceId") != source
                    || text(item, "id").is_empty()
                    || text(item, "id").len() > 256
                    || text(item, "title").len() > 1024
                    || !ids.insert(text(item, "id"))
                    || metadata(item) != *item
            })
            || self.collection.as_ref().is_some_and(|item| {
                text(item, "sourceId") != source
                    || item["hasChildren"] != true
                    || text(item, "kind") != "audiobook"
                    || metadata(item) != *item
            })
        {
            return Err("The saved public audio queue is invalid".into());
        }
        Ok(())
    }
    fn load() -> Result<Option<Self>> {
        let path = crate::public_preferences::audio_queue_file()?;
        match std::fs::metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("The public audio queue could not be read".into()),
            Ok(value) if !value.is_file() || value.len() > MAX_SAVED_BYTES as u64 => {
                return Err("The public audio queue is too large".into());
            }
            Ok(_) => {}
        }
        let bytes = std::fs::read(path).map_err(|_| "The public audio queue could not be read")?;
        if bytes.len() > MAX_SAVED_BYTES {
            return Err("The public audio queue is too large".into());
        }
        let value: Self = serde_json::from_slice(&bytes)
            .map_err(|_| "The public audio queue could not be restored")?;
        value.validate()?;
        Ok(Some(value))
    }
    fn save(&self) -> Result<()> {
        use std::io::Write;
        self.validate()?;
        let bytes =
            serde_json::to_vec(self).map_err(|_| "The public audio queue could not be saved")?;
        if bytes.len() > MAX_SAVED_BYTES {
            return Err("The public audio queue is too large to save".into());
        }
        let path = crate::public_preferences::audio_queue_file()?;
        let parent = path
            .parent()
            .ok_or("The public queue directory is unavailable")?;
        std::fs::create_dir_all(parent).map_err(|_| "The public audio queue could not be saved")?;
        let temporary = parent.join(format!(".public-audio-{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut output = options.open(&temporary)?;
            output.write_all(&bytes)?;
            output.sync_all()?;
            std::fs::rename(&temporary, &path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result.map_err(|_: std::io::Error| {
            "The queue is available for this session but could not be saved".into()
        })
    }
    fn candidate(&self, forward: bool, automatic: bool, offset: usize) -> Option<usize> {
        if automatic && self.repeat_mode == "one" {
            return (offset == 1).then_some(self.index);
        }
        let n = self.tracks.len();
        if forward {
            let index = self.index.checked_add(offset)?;
            if index < n {
                Some(index)
            } else if self.repeat_mode == "all" {
                Some(index % n)
            } else {
                None
            }
        } else if offset <= self.index {
            Some(self.index - offset)
        } else if self.repeat_mode == "all" {
            Some((n + self.index - offset % n) % n)
        } else {
            None
        }
    }
}

struct Prepared {
    queue: Saved,
    resolved: Resolved,
}
type Completion = (u64, u64, Result<Prepared>);

pub struct Queue {
    current: Option<Saved>,
    candidate: Option<Saved>,
    revision: u64,
    pending: Option<AbortHandle>,
    ready: Option<Resolved>,
    active: bool,
    tx: mpsc::Sender<Completion>,
    rx: mpsc::Receiver<Completion>,
    error: String,
}
impl Default for Queue {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        let saved = Saved::load();
        let error = saved.as_ref().err().cloned().unwrap_or_default();
        Self {
            current: saved.ok().flatten(),
            candidate: None,
            revision: 0,
            pending: None,
            ready: None,
            active: false,
            tx,
            rx,
            error,
        }
    }
}
impl Drop for Queue {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Queue {
    pub fn stop(&mut self) {
        if let Some(handle) = self.pending.take() {
            handle.abort();
        }
        self.revision = self.revision.wrapping_add(1);
        self.candidate = None;
        self.ready = None;
        self.active = false;
    }
    fn admitted(queue: &Saved, libraries: &Libraries, prefs: &Preferences) -> bool {
        queue
            .collection
            .as_ref()
            .is_none_or(|item| libraries.admits(prefs, &selection(item, libraries.owner())))
            && queue
                .tracks
                .get(queue.index)
                .is_some_and(|item| libraries.admits(prefs, &selection(item, libraries.owner())))
    }
    pub fn start(
        &mut self,
        ctx: &egui::Context,
        libraries: &Libraries,
        prefs: &Preferences,
        item: Selection,
    ) {
        if !libraries.admits(prefs, &item) {
            self.error = "This public source is no longer enabled".into();
            return;
        }
        let collection =
            item.item["hasChildren"] == true && text(&item.item, "kind") == "audiobook";
        if !collection && !playable(&item.item) {
            self.error = "Choose a playable public audio track or audiobook".into();
            return;
        }
        let queue = Saved {
            version: 1,
            tracks: if collection {
                vec![]
            } else {
                vec![metadata(&item.item)]
            },
            index: 0,
            collection: collection.then(|| metadata(&item.item)),
            repeat_mode: "off".into(),
        };
        self.prepare(ctx, libraries, prefs, queue, Some(item));
    }
    fn prepare(
        &mut self,
        ctx: &egui::Context,
        libraries: &Libraries,
        prefs: &Preferences,
        queue: Saved,
        collection: Option<Selection>,
    ) {
        let source = collection
            .as_ref()
            .map(|v| v.source_id.clone())
            .unwrap_or_else(|| text(&queue.tracks[queue.index], "sourceId").to_owned());
        let browse = libraries.input(prefs, &source, "Browse");
        let plan = libraries.input(prefs, &source, "Plan");
        let preferences = prefs.clone();
        let owner = libraries.owner();
        self.stop();
        self.error.clear();
        let revision = self.revision;
        let runtime = match crate::public_transport::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.error = error;
                return;
            }
        };
        let (handle, registration) = AbortHandle::new_pair();
        self.pending = Some(handle);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        runtime.spawn(async move {
            let work = async move {
                let mut queue = queue;
                if queue.tracks.is_empty() {
                    let item = collection.ok_or("The audiobook selection is missing")?;
                    queue.tracks = chapters(browse, &item, &preferences).await?;
                }
                queue.validate()?;
                let item = queue.tracks[queue.index].clone();
                let mut input = plan;
                input["itemId"] = text(&item, "id").into();
                input["action"] = "play".into();
                if text(&input, "operation") == "externalSourcePlan"
                    && let Some(cursor) = item["catalogCursor"].as_str()
                {
                    input["cursor"] = cursor.into();
                }
                let plan = dispatch(&input).await?;
                Ok(Prepared {
                    queue,
                    resolved: Resolved {
                        selection: selection(&item, owner),
                        plan,
                        audio_revision: Some(revision),
                    },
                })
            };
            if let Ok(result) = Abortable::new(work, registration).await {
                let _ = tx.send((owner, revision, result));
                ctx.request_repaint();
            }
        });
    }
    pub fn poll(&mut self, libraries: &Libraries, prefs: &Preferences) {
        while let Ok((owner, revision, result)) = self.rx.try_recv() {
            if owner != libraries.owner() || revision != self.revision {
                continue;
            }
            self.pending = None;
            match result {
                Ok(mut value) => {
                    let plan = &value.resolved.plan;
                    let selected = &value.resolved.selection;
                    if !Self::admitted(&value.queue, libraries, prefs)
                        || plan["schema"] != 1
                        || text(plan, "sourceId") != selected.source_id
                        || text(plan, "itemId") != selected.item_id
                        || text(&plan["item"], "sourceId") != selected.source_id
                        || text(&plan["item"], "id") != selected.item_id
                        || !playable(&plan["item"])
                        || !libraries.admits(prefs, &selection(&plan["item"], owner))
                    {
                        self.error = "This public audio changed before playback could start".into();
                        continue;
                    }
                    value.queue.tracks[value.queue.index] = metadata(&plan["item"]);
                    value.resolved.selection.item = metadata(&plan["item"]);
                    self.candidate = Some(value.queue);
                    self.ready = Some(value.resolved);
                }
                Err(error) => self.error = error,
            }
        }
    }
    pub fn take_play(&mut self) -> Option<Resolved> {
        self.ready.take()
    }
    pub fn accepts(
        &self,
        revision: u64,
        selected: &Selection,
        libraries: &Libraries,
        prefs: &Preferences,
    ) -> bool {
        revision == self.revision
            && libraries.admits(prefs, selected)
            && self.candidate.as_ref().is_some_and(|queue| {
                Self::admitted(queue, libraries, prefs)
                    && text(&queue.tracks[queue.index], "id") == selected.item_id
                    && text(&queue.tracks[queue.index], "sourceId") == selected.source_id
            })
    }
    pub fn started(&mut self, revision: u64) {
        if revision != self.revision {
            return;
        }
        if let Some(queue) = self.candidate.take() {
            self.current = Some(queue);
            self.active = true;
            self.persist();
        }
    }
    fn persist(&mut self) {
        if let Some(queue) = &self.current
            && let Err(error) = queue.save()
        {
            self.error = error;
        }
    }
    pub fn owns(&self, selected: Option<&Selection>) -> bool {
        self.current
            .as_ref()
            .zip(selected)
            .is_some_and(|(queue, selected)| {
                text(&queue.tracks[queue.index], "id") == selected.item_id
                    && text(&queue.tracks[queue.index], "sourceId") == selected.source_id
            })
    }
    pub fn ended(
        &mut self,
        ctx: &egui::Context,
        libraries: &Libraries,
        prefs: &Preferences,
        selected: Option<&Selection>,
    ) {
        if !self.active
            || self.pending.is_some()
            || !self
                .current
                .as_ref()
                .zip(selected)
                .is_some_and(|(queue, selected)| {
                    text(&queue.tracks[queue.index], "id") == selected.item_id
                        && text(&queue.tracks[queue.index], "sourceId") == selected.source_id
                })
        {
            return;
        }
        self.active = false;
        self.advance(ctx, libraries, prefs, true, true);
    }
    fn advance(
        &mut self,
        ctx: &egui::Context,
        libraries: &Libraries,
        prefs: &Preferences,
        forward: bool,
        automatic: bool,
    ) {
        let Some(queue) = &self.current else {
            return;
        };
        if self.pending.is_some() || !Self::admitted(queue, libraries, prefs) {
            return;
        }
        let target = (1..=queue.tracks.len())
            .filter_map(|offset| queue.candidate(forward, automatic, offset))
            .find(|index| {
                libraries.admits(prefs, &selection(&queue.tracks[*index], libraries.owner()))
            });
        if let Some(index) = target {
            self.select(ctx, libraries, prefs, index);
        }
    }
    fn select(
        &mut self,
        ctx: &egui::Context,
        libraries: &Libraries,
        prefs: &Preferences,
        index: usize,
    ) {
        let Some(mut queue) = self.current.clone() else {
            return;
        };
        if index >= queue.tracks.len() {
            return;
        }
        queue.index = index;
        if !Self::admitted(&queue, libraries, prefs) {
            self.error =
                "This queued track is unavailable under the current source settings".into();
            return;
        }
        self.prepare(ctx, libraries, prefs, queue, None);
    }
    pub fn feedback(&self, ui: &mut egui::Ui) {
        if self.pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Preparing public audio");
            });
        }
        if !self.error.is_empty() {
            ui.label(&self.error);
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui, libraries: &Libraries, prefs: &Preferences) {
        self.feedback(ui);
        let Some(queue) = self.current.as_ref() else {
            return;
        };
        let count = queue.tracks.len();
        let index = queue.index;
        let admitted = Self::admitted(queue, libraries, prefs);
        let title = text(&queue.tracks[index], "title").to_owned();
        ui.separator();
        let unit = if queue.collection.is_some() {
            "Chapter"
        } else {
            "Track"
        };
        ui.label(format!("{} · {} {} of {}", title, unit, index + 1, count));
        let ctx = ui.ctx().clone();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    admitted && self.pending.is_none(),
                    egui::Button::new("Previous track"),
                )
                .clicked()
            {
                self.advance(&ctx, libraries, prefs, false, false);
            }
            if ui
                .add_enabled(
                    admitted && self.pending.is_none(),
                    egui::Button::new("Play selected chapter"),
                )
                .clicked()
            {
                self.select(&ctx, libraries, prefs, index);
            }
            if ui
                .add_enabled(
                    admitted && self.pending.is_none(),
                    egui::Button::new("Next track"),
                )
                .clicked()
            {
                self.advance(&ctx, libraries, prefs, true, false);
            }
            if self.pending.is_some() {
                ui.spinner();
                ui.label("Preparing the next chapter");
            }
        });
        let mut repeat = self.current.as_ref().unwrap().repeat_mode.clone();
        egui::ComboBox::from_id_salt("public-audio-repeat")
            .selected_text(format!("Repeat {repeat}"))
            .show_ui(ui, |ui| {
                for mode in ["off", "all", "one"] {
                    ui.selectable_value(&mut repeat, mode.into(), mode);
                }
            });
        if repeat != self.current.as_ref().unwrap().repeat_mode {
            self.current.as_mut().unwrap().repeat_mode = repeat;
            self.persist();
        }
        let mut selected = None;
        egui::CollapsingHeader::new("Playing Next")
            .id_salt("public-audio-queue")
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("public-audio-tracks")
                    .max_height(220.0)
                    .show_rows(ui, 34.0, count, |ui, range| {
                        let queue = self.current.as_ref().unwrap();
                        for index in range {
                            let item = &queue.tracks[index];
                            let enabled = admitted
                                && self.pending.is_none()
                                && libraries.admits(prefs, &selection(item, libraries.owner()));
                            if ui
                                .add_enabled(
                                    enabled,
                                    egui::Button::new(format!(
                                        "{}  {}",
                                        index + 1,
                                        text(item, "title")
                                    ))
                                    .selected(index == queue.index),
                                )
                                .clicked()
                            {
                                selected = Some(index);
                            }
                        }
                    });
            });
        if let Some(index) = selected {
            self.select(&ctx, libraries, prefs, index);
        }
        if !admitted {
            ui.label("Restore this source in Libraries & sources to play its saved queue.");
        }
        if !self.error.is_empty() {
            ui.label(&self.error);
        }
    }
}
async fn chapters(input: Value, selected: &Selection, prefs: &Preferences) -> Result<Vec<Value>> {
    chapters_with(input, selected, prefs, |input| async move {
        dispatch(&input).await
    })
    .await
}
async fn chapters_with<F, Fut>(
    mut input: Value,
    selected: &Selection,
    prefs: &Preferences,
    mut fetch: F,
) -> Result<Vec<Value>>
where
    F: FnMut(Value) -> Fut,
    Fut: std::future::Future<Output = Result<Value>>,
{
    if text(&input, "operation") == "externalSourceBrowse" {
        let cursor = selected.item["catalogCursor"]
            .as_str()
            .ok_or("This audiobook has no chapter catalog")?;
        input["cursor"] = cursor.into();
    } else {
        input["parentItemId"] = selected.item_id.clone().into();
    }
    let mut cursors = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut tracks = Vec::new();
    for _ in 0..MAX_PAGES {
        let cursor = input["cursor"].as_str().unwrap_or("").to_owned();
        if !cursors.insert(cursor) {
            return Err("The audiobook repeated a chapter cursor".into());
        }
        let page = fetch(input.clone()).await?;
        if page["schema"] != 1 || text(&page, "sourceId") != selected.source_id {
            return Err("The source returned a different audiobook".into());
        }
        let rows = page["items"]
            .as_array()
            .filter(|rows| rows.len() <= 50)
            .ok_or("The source returned an invalid audiobook page")?;
        for item in rows {
            if text(item, "sourceId") != selected.source_id
                || text(item, "id").is_empty()
                || !ids.insert(text(item, "id").to_owned())
            {
                return Err("The source repeated or changed an audiobook chapter".into());
            }
            if playable(item)
                && !prefs.removed.contains(text(item, "id"))
                && !prefs
                    .removed
                    .contains(&format!("{}|{}", selected.source_id, text(item, "id")))
            {
                tracks.push(metadata(item));
                if tracks.len() > MAX_TRACKS {
                    return Err("This audiobook exceeds 500 chapters".into());
                }
            }
        }
        match page["nextCursor"]
            .as_str()
            .filter(|cursor| !cursor.is_empty())
        {
            None if tracks.is_empty() => {
                return Err("This audiobook has no available audio chapters".into());
            }
            None => return Ok(tracks),
            Some(cursor) if cursor.len() <= 4096 => input["cursor"] = cursor.into(),
            Some(_) => return Err("The audiobook cursor is too large".into()),
        }
    }
    Err("This audiobook exceeds its chapter-page limit".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn chapter(id: &str) -> Value {
        json!({"sourceId":"librivox","id":id,"kind":"audiobook","title":id,
            "allowedCountries":["US"],"permittedActions":["play","openSource"],"hasChildren":false})
    }
    fn book() -> Value {
        json!({"sourceId":"librivox","id":"book-253","kind":"audiobook","title":"Pride and Prejudice",
            "allowedCountries":["US"],"permittedActions":["openSource"],"hasChildren":true})
    }
    fn prefs() -> Preferences {
        Preferences {
            country: "US".into(),
            ..Preferences::default()
        }
    }
    fn browse() -> Value {
        json!({"operation":"freeLibraryBrowse","sourceId":"librivox","enabled":true,
            "freeLibrariesEnabled":true,"country":"US"})
    }
    #[tokio::test]
    async fn reviewed_book_collects_every_chapter_and_excludes_a_removed_chapter() {
        let selected = selection(&book(), 1);
        let all = chapters(browse(), &selected, &prefs()).await.unwrap();
        assert_eq!(all.len(), 37);
        assert!(all.iter().all(playable));
        let mut preferences = prefs();
        preferences
            .removed
            .insert(format!("librivox|{}", text(&all[1], "id")));
        let kept = chapters(browse(), &selected, &preferences).await.unwrap();
        assert_eq!(kept.len(), 36);
        assert_eq!(kept[0]["id"], all[0]["id"]);
        assert_eq!(kept[1]["id"], all[2]["id"]);
        let saved = Saved {
            version: 1,
            tracks: kept,
            index: 0,
            collection: Some(book()),
            repeat_mode: "off".into(),
        };
        saved.validate().unwrap();
        let restored: Saved = serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
        restored.validate().unwrap();
        assert_eq!(restored.tracks.len(), 36);
    }
    #[tokio::test]
    async fn repeated_cursor_duplicate_chapter_and_wrong_source_are_rejected() {
        let selected = selection(&book(), 1);
        for pages in [
            vec![
                json!({"schema":1,"sourceId":"librivox","items":[chapter("one")],"nextCursor":"again"}),
                json!({"schema":1,"sourceId":"librivox","items":[chapter("two")],"nextCursor":"again"}),
            ],
            vec![
                json!({"schema":1,"sourceId":"librivox","items":[chapter("one")],"nextCursor":"next"}),
                json!({"schema":1,"sourceId":"librivox","items":[chapter("one")],"nextCursor":null}),
            ],
            vec![json!({"schema":1,"sourceId":"other","items":[chapter("one")],"nextCursor":null})],
        ] {
            let mut pages = std::collections::VecDeque::from(pages);
            assert!(
                chapters_with(browse(), &selected, &prefs(), |_| {
                    std::future::ready(
                        pages
                            .pop_front()
                            .ok_or_else(|| "Unexpected extra page".into()),
                    )
                })
                .await
                .is_err()
            );
        }
    }
    #[tokio::test]
    async fn whole_book_queue_refuses_more_than_five_hundred_tracks() {
        let selected = selection(&book(), 1);
        let mut page = 0;
        let result = chapters_with(browse(), &selected, &prefs(), |_| {
            page += 1;
            std::future::ready(Ok(json!({"schema":1,"sourceId":"librivox",
                "items":(0..50).map(|i|chapter(&format!("page-{page}-{i}"))).collect::<Vec<_>>(),
                "nextCursor":format!("page-{page}")})))
        })
        .await;
        assert!(result.is_err());
        assert_eq!(page, 11);
    }
    #[test]
    fn metadata_restore_has_no_resolved_stream_and_repeat_respects_manual_next() {
        let mut untrusted = chapter("one");
        untrusted["streamUrl"] = "https://media.example.org/temporary-token".into();
        untrusted["headers"] = json!({"Authorization":"never-persist"});
        let first = metadata(&untrusted);
        let mut queue = Saved {
            version: 1,
            tracks: vec![first, chapter("two"), chapter("three")],
            index: 1,
            collection: Some(book()),
            repeat_mode: "off".into(),
        };
        queue.validate().unwrap();
        let bytes = serde_json::to_string(&queue).unwrap();
        assert!(
            !bytes.contains("streamUrl")
                && !bytes.contains("Authorization")
                && !bytes.contains("temporary-token")
        );
        assert_eq!(queue.candidate(true, true, 1), Some(2));
        queue.index = 2;
        assert_eq!(queue.candidate(true, true, 1), None);
        queue.repeat_mode = "all".into();
        assert_eq!(queue.candidate(true, true, 1), Some(0));
        queue.index = 0;
        assert_eq!(queue.candidate(false, false, 1), Some(2));
        queue.repeat_mode = "one".into();
        assert_eq!(queue.candidate(true, true, 1), Some(0));
        assert_eq!(queue.candidate(true, false, 1), Some(1));
    }
    #[test]
    fn stop_source_change_and_owner_change_reject_a_resolved_audio_start() {
        let preferences = prefs();
        let mut libraries = Libraries::default();
        libraries.refresh(&preferences).unwrap();
        let selected = selection(&chapter("one"), libraries.owner());
        let saved = Saved {
            version: 1,
            tracks: vec![selected.item.clone()],
            index: 0,
            collection: Some(book()),
            repeat_mode: "off".into(),
        };
        let (tx, rx) = mpsc::channel();
        let mut queue = Queue {
            current: None,
            candidate: Some(saved.clone()),
            revision: 7,
            pending: None,
            ready: None,
            active: false,
            tx,
            rx,
            error: String::new(),
        };
        assert!(queue.accepts(7, &selected, &libraries, &preferences));
        let mut disabled = preferences.clone();
        disabled.enabled = false;
        assert!(!queue.accepts(7, &selected, &libraries, &disabled));
        libraries.invalidate();
        libraries.refresh(&preferences).unwrap();
        assert!(!queue.accepts(7, &selected, &libraries, &preferences));
        let selected = selection(&chapter("one"), libraries.owner());
        assert!(queue.accepts(7, &selected, &libraries, &preferences));
        queue.stop();
        assert!(!queue.accepts(7, &selected, &libraries, &preferences));
    }
}
