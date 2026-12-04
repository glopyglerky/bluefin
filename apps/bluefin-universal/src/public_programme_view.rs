//! Anonymous guide and station logos for the visible native channel rows.
use chrono::{DateTime, Local, Utc};
use eframe::egui;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::mpsc,
    time::{Duration, Instant},
};

enum Reply {
    Guide(Vec<String>, Option<Value>),
    Logo(String, Option<egui::ColorImage>),
}

pub(crate) struct Guide {
    rows: BTreeMap<String, (Instant, Vec<Value>)>,
    wanted: BTreeSet<String>,
    busy: bool,
    logos: BTreeMap<String, Option<egui::TextureHandle>>,
    loading: BTreeSet<String>,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
}

impl Default for Guide {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            rows: BTreeMap::new(),
            wanted: BTreeSet::new(),
            busy: false,
            logos: BTreeMap::new(),
            loading: BTreeSet::new(),
            tx,
            rx,
        }
    }
}

impl Guide {
    pub(crate) fn station(&mut self, ui: &mut egui::Ui, id: &str, name: &str, url: Option<&str>) {
        if ui.is_rect_visible(egui::Rect::from_min_size(
            ui.next_widget_position(),
            egui::vec2(ui.available_width(), 220.0),
        )) {
            self.wanted.insert(id.to_owned());
            if let Some(url) = url {
                self.request_logo(ui.ctx(), url);
            }
        }
        ui.horizontal(|ui| {
            let texture = url.and_then(|u| self.logos.get(u)).and_then(Option::as_ref);
            if let Some(texture) = texture {
                ui.add(
                    egui::Image::new(texture)
                        .fit_to_exact_size(egui::vec2(66.0, 42.0))
                        .maintain_aspect_ratio(true),
                );
            } else {
                let mut words = name.split_whitespace();
                let first = words.next().unwrap_or("TV");
                let letters = if words.clone().next().is_none() {
                    first.chars().take(3).collect::<String>()
                } else {
                    std::iter::once(first)
                        .chain(words)
                        .take(3)
                        .filter_map(|w| w.chars().next())
                        .collect()
                };
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.strong(letters.to_uppercase());
                });
            }
            ui.heading(name);
        });
    }
    pub(crate) fn listings(&self, ui: &mut egui::Ui, id: &str) {
        let stamp = Utc::now();
        let mut current = None;
        let mut next = None;
        if let Some((_, programs)) = self.rows.get(id) {
            for row in programs {
                let Some(start) = row["start"]
                    .as_str()
                    .and_then(|s| s.parse::<DateTime<Utc>>().ok())
                else {
                    continue;
                };
                let Some(end) = row["end"]
                    .as_str()
                    .and_then(|s| s.parse::<DateTime<Utc>>().ok())
                else {
                    continue;
                };
                if end <= start {
                    continue;
                }
                if start <= stamp && stamp < end && current.is_none_or(|(was, _)| was < start) {
                    current = Some((start, row));
                }
                if stamp < start && next.is_none_or(|(was, _)| start < was) {
                    next = Some((start, row));
                }
            }
        }
        ui.columns(2, |columns| {
            for (column, (label, slot)) in
                columns.iter_mut().zip([("Now", current), ("Next", next)])
            {
                if let Some((start, row)) = slot {
                    column.small(format!(
                        "{label} · {}",
                        start.with_timezone(&Local).format("%H:%M")
                    ));
                    column.strong(row["title"].as_str().unwrap_or(""));
                    if let Some(text) = row["description"].as_str() {
                        column.label(text);
                    }
                } else {
                    column.small(label);
                    column.label("No listing");
                }
            }
        });
    }
    pub(crate) fn refresh(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        while let Ok(reply) = self.rx.try_recv() {
            match reply {
                Reply::Logo(url, image) => {
                    self.loading.remove(&url);
                    if self.logos.len() >= 96 {
                        self.logos.pop_first();
                    }
                    self.logos.insert(
                        url.clone(),
                        image.map(|img| ctx.load_texture(url, img, egui::TextureOptions::LINEAR)),
                    );
                }
                Reply::Guide(ids, value) => {
                    self.busy = false;
                    let success = value
                        .as_ref()
                        .and_then(|v| v["programs"].as_array())
                        .filter(|a| a.len() <= 4096);
                    if self.rows.len() > 240 {
                        self.rows.retain(|id, _| self.wanted.contains(id));
                    }
                    for id in ids {
                        let row = self.rows.entry(id.clone()).or_insert_with(|| (now, vec![]));
                        row.0 =
                            now + Duration::from_secs(if success.is_some() { 300 } else { 120 });
                        if let Some(programs) = success {
                            row.1 = programs
                                .iter()
                                .filter(|p| {
                                    p["channelId"] == id
                                        && p["title"].as_str().is_some_and(|s| !s.is_empty())
                                })
                                .cloned()
                                .collect();
                        }
                    }
                }
            }
        }
        let ids: Vec<_> = std::mem::take(&mut self.wanted)
            .into_iter()
            .filter(|id| self.rows.get(id).is_none_or(|(refresh, _)| *refresh <= now))
            .take(40)
            .collect();
        if !self.busy
            && !ids.is_empty()
            && let Ok(runtime) = crate::public_transport::runtime()
        {
            self.busy = true;
            let (tx, context) = (self.tx.clone(), ctx.clone());
            runtime.spawn(async move {
                let input = json!({"operation":"publicLiveGuide","channelIds":ids});
                let response = bluefin_catalog::public_live_guide_http::dispatch(&input)
                    .await
                    .ok();
                let _ = tx.send(Reply::Guide(ids, response));
                context.request_repaint();
            });
        }
        ctx.request_repaint_after(Duration::from_secs(30));
    }
    fn request_logo(&mut self, ctx: &egui::Context, url: &str) {
        if self.logos.contains_key(url) || self.loading.contains(url) || self.loading.len() >= 3 {
            return;
        }
        let Ok(runtime) = crate::public_transport::runtime() else {
            return;
        };
        self.loading.insert(url.to_owned());
        let (url, tx, context) = (url.to_owned(), self.tx.clone(), ctx.clone());
        runtime.spawn(async move {
            let image = load_logo(&url).await;
            let _ = tx.send(Reply::Logo(url, image));
            context.request_repaint();
        });
    }
}

async fn load_logo(url: &str) -> Option<egui::ColorImage> {
    let url = bluefin_catalog::external_sources::public_url(url).ok()?;
    let addresses = bluefin_catalog::external_sources_http::resolve_public(&url)
        .await
        .ok()?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .resolve_to_addrs(url.host_str()?, &addresses)
        .build()
        .ok()?;
    let mut response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    if response
        .content_length()
        .is_some_and(|len| len > 2 * 1024 * 1024)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    crate::ui::artwork::decode_station(bytes).ok()
}
