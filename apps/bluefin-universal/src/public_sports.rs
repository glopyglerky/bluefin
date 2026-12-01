//! Native public scores use the same portable parser as Apple, browser and television.
use crate::public_preferences::Preferences;
use eframe::egui;
use futures_util::future::{AbortHandle, Abortable};
use serde_json::{Value, json};
use std::{
    sync::mpsc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const LEAGUES: [(&str, &str); 7] = [
    ("nhl", "NHL"),
    ("nfl", "NFL"),
    ("nba", "NBA"),
    ("mlb", "MLB"),
    ("wnba", "WNBA"),
    ("epl", "Premier League"),
    ("mls", "MLS"),
];
fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn today() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|time| bluefin_catalog::sports::utc_date(time.as_secs()).ok())
        .unwrap_or_default()
}
fn selection(event: &Value, league: &str) -> Value {
    json!({"id":event["id"],"league":league,"name":event["name"],"shortName":event["shortName"],"date":event["date"],
    "homeId":event["home"]["id"],"awayId":event["away"]["id"],"venue":event["venue"],"broadcasts":event["broadcasts"].as_array().cloned().unwrap_or_default()})
}

#[derive(Default)]
struct DetailInformation {
    rows: Vec<(String, String)>,
    offers: Vec<(String, String, String)>,
    observed_at: Option<String>,
}
fn same_game(expected: &Value, actual: &Value) -> bool {
    ["id", "league"]
        .iter()
        .all(|key| expected[*key] == actual[*key])
        && ["home", "away"]
            .iter()
            .all(|side| expected[*side]["id"] == actual[*side]["id"])
}
fn detail_information(detail: &Value) -> Result<DetailInformation, &'static str> {
    let mut result = DetailInformation::default();
    let event = &detail["event"];
    let league = text(detail, "league");
    let (sport, provider_path) = match league {
        "nhl" => ("hockey", "hockey/nhl"),
        "nfl" => ("football", "football/nfl"),
        "nba" => ("basketball", "basketball/nba"),
        "mlb" => ("baseball", "baseball/mlb"),
        "wnba" => ("basketball", "basketball/wnba"),
        "epl" => ("soccer", "soccer/eng.1"),
        "mls" => ("soccer", "soccer/usa.1"),
        _ => return Err("Unknown reported sport"),
    };
    let team = |id: &str| -> Result<String, &'static str> {
        for side in ["home", "away"] {
            if text(&event[side], "id") == id {
                return Ok(text(&event[side], "name").to_owned());
            }
        }
        Err("The reported possession belongs to another team")
    };
    let bounded = |value: &Value, max: usize| -> Result<Option<String>, &'static str> {
        if value.is_null() {
            return Ok(None);
        }
        let s = value.as_str().ok_or("Invalid reported game text")?;
        if s.trim().is_empty() || s.len() > max || s.chars().any(char::is_control) {
            return Err("Invalid reported game text");
        }
        Ok(Some(s.to_owned()))
    };
    let count = |value: &Value, minimum: u64, maximum: u64| -> Result<Option<u64>, &'static str> {
        if value.is_null() {
            return Ok(None);
        }
        let n = value
            .as_u64()
            .filter(|n| (minimum..=maximum).contains(n))
            .ok_or("Invalid reported game count")?;
        Ok(Some(n))
    };
    let event_phase = match text(&event["status"], "state") {
        "pre" => "pre",
        "in" => "in",
        "post" => "post",
        _ => "unknown",
    };
    let valid_id = |value: &Value| {
        value.as_str().is_some_and(|id| {
            (1..=20).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_digit())
        })
    };
    if let Some(periods) = detail["progression"]["periods"].as_array() {
        if periods.len() > 50 {
            return Err("Too many reported periods");
        }
        for (index, period) in periods.iter().enumerate() {
            result.rows.push((
                format!("Period {}", index + 1),
                format!(
                    "{}: {} · {}: {}",
                    text(&event["away"], "name"),
                    bounded(&period["away"], 64)?.unwrap_or_else(|| "Not reported".into()),
                    text(&event["home"], "name"),
                    bounded(&period["home"], 64)?.unwrap_or_else(|| "Not reported".into())
                ),
            ));
        }
    }
    let football = &detail["progression"]["football"];
    if !football.is_null() {
        if sport != "football" || event_phase != "in" {
            return Err("Non-current reported football state");
        }
        result.rows.push((
            "Possession".into(),
            team(text(football, "possessionTeamId"))?,
        ));
        if let Some(value) = bounded(&football["downAndDistance"], 256)? {
            result.rows.push(("Down and distance".into(), value));
        }
        if let Some(n) = count(&football["yardsToEndzone"], 0, 100)? {
            result
                .rows
                .push(("Ball".into(), format!("{n} yards to the end zone")));
        }
        let first = &football["firstDown"];
        if !first.is_null() {
            if let (Some(gain), Some(line)) = (
                count(&first["yardsToGain"], 0, 100)?,
                count(&first["yardsToEndzone"], 0, 100)?,
            ) {
                result.rows.push((
                    "First-down line".into(),
                    format!("{gain} yards to gain · {line} yards to the end zone"),
                ));
            }
        }
    }
    let state = &detail["progression"]["state"];
    if !state.is_null() {
        if text(state, "sport") != sport || text(state, "phase") != event_phase {
            return Err("Wrong reported game state");
        }
        let phase = match text(state, "phase") {
            "pre" => "Before the game",
            "in" => "In progress",
            "post" => "Completed",
            "unknown" => "Not reported",
            _ => return Err("Unknown game phase"),
        };
        result.rows.push(("Game state".into(), phase.into()));
        if !state["possessionTeamId"].is_null() {
            if event_phase != "in" {
                return Err("Possession is not current outside a live game");
            }
            let name = team(text(state, "possessionTeamId"))?;
            if !result.rows.iter().any(|(name, _)| name == "Possession") {
                result.rows.push(("Possession".into(), name));
            }
        }
        let latest = &state["latestPlay"];
        if !latest.is_null() {
            let last = event["plays"]
                .as_array()
                .and_then(|plays| plays.last())
                .ok_or("This event has no latest reported play")?;
            if !valid_id(&latest["id"])
                || !latest["scoring"].is_boolean()
                || [
                    "id",
                    "text",
                    "period",
                    "clock",
                    "homeScore",
                    "awayScore",
                    "scoring",
                    "teamId",
                ]
                .iter()
                .any(|key| latest[*key] != last[*key])
            {
                return Err("The reported latest play differs from this event");
            }
            if !latest["teamId"].is_null() {
                team(text(latest, "teamId"))?;
            }
            count(&latest["period"], 0, 50)?;
            bounded(&latest["clock"], 64)?;
            bounded(&latest["homeScore"], 64)?;
            bounded(&latest["awayScore"], 64)?;
            result.rows.push((
                "Latest reported play".into(),
                bounded(&latest["text"], 2048)?.ok_or("Missing latest play text")?,
            ));
        }
        if let Some(metrics) = state["metrics"].as_array() {
            if metrics.len() > 6 {
                return Err("Too many reported metrics");
            }
            for metric in metrics {
                let label = bounded(&metric["label"], 512)?.ok_or("Missing metric label")?;
                let (away, home) = (
                    bounded(&metric["away"], 512)?,
                    bounded(&metric["home"], 512)?,
                );
                if away.is_some() || home.is_some() {
                    result.rows.push((
                        label,
                        format!(
                            "{}: {} · {}: {}",
                            text(&event["away"], "name"),
                            away.unwrap_or_else(|| "Not reported".into()),
                            text(&event["home"], "name"),
                            home.unwrap_or_else(|| "Not reported".into())
                        ),
                    ));
                }
            }
        }
        let baseball = &state["baseball"];
        if !baseball.is_null() {
            if sport != "baseball"
                || !valid_id(&baseball["playId"])
                || latest.is_null()
                || baseball["playId"] != latest["id"]
            {
                return Err("Wrong reported baseball state");
            }
            let inning = count(&baseball["inning"], 1, 50)?;
            let half = bounded(&baseball["half"], 16)?;
            if half
                .as_deref()
                .is_some_and(|v| !["top", "bottom"].contains(&v))
            {
                return Err("Invalid reported inning");
            }
            if inning.is_some() || half.is_some() {
                result.rows.push((
                    "Inning".into(),
                    [half, inning.map(|n| n.to_string())]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" "),
                ));
            }
            for (key, label, max) in [
                ("balls", "Balls", 4),
                ("strikes", "Strikes", 3),
                ("outs", "Outs", 3),
            ] {
                if let Some(n) = count(&baseball[key], 0, max)? {
                    result.rows.push((label.into(), n.to_string()));
                }
            }
            for (key, label) in [
                ("onFirst", "First base"),
                ("onSecond", "Second base"),
                ("onThird", "Third base"),
            ] {
                if !baseball[key].is_null() {
                    let occupied = baseball[key]
                        .as_bool()
                        .ok_or("Invalid reported base state")?;
                    result.rows.push((
                        label.into(),
                        if occupied { "Occupied" } else { "Empty" }.into(),
                    ));
                }
            }
        }
    }
    let coverage = &detail["coverage"];
    if !coverage.is_null() {
        let selected = &coverage["event"];
        let id = text(event, "id");
        if text(selected, "providerId") != "espn"
            || text(selected, "league") != league
            || text(selected, "id") != id
            || text(selected, "homeId") != text(&event["home"], "id")
            || text(selected, "awayId") != text(&event["away"], "id")
            || text(coverage, "sourceUrl")
                != format!(
                    "https://site.api.espn.com/apis/site/v2/sports/{provider_path}/summary?event={id}"
                )
        {
            return Err("The coverage belongs to a different game");
        }
        result.observed_at = bounded(&coverage["observedAt"], 64)?;
        let offers = coverage["offers"]
            .as_array()
            .ok_or("Invalid coverage listings")?;
        if offers.len() > 32 {
            return Err("Too many coverage listings");
        }
        let path = if sport == "soccer" {
            "soccer/match".to_owned()
        } else {
            format!("{league}/game")
        };
        let link = format!("https://www.espn.com/{path}/_/gameId/{id}");
        for offer in offers {
            if text(offer, "sourceUrl") != link
                || text(offer, "territory") != "unverified"
                || text(offer, "carriage") != "providerListing"
                || text(offer, "entitlement") != "unknown"
                || text(offer, "playback") != "sourceOnly"
                || !["television", "radio", "online", "unknown"].contains(&text(offer, "medium"))
            {
                return Err("Invalid provider coverage listing");
            }
            let broadcaster = bounded(&offer["broadcaster"], 256)?.ok_or("Missing broadcaster")?;
            let mut notes = Vec::new();
            if let Some(v) = bounded(&offer["market"], 256)? {
                notes.push(v);
            }
            if let Some(v) = bounded(&offer["reportedCountry"], 128)? {
                notes.push(format!("Reported region: {v}"));
            }
            if let Some(v) = bounded(&offer["language"], 128)? {
                notes.push(v);
            }
            notes.push("Access and territory unverified".into());
            result.offers.push((
                format!("{broadcaster} · {}", text(offer, "medium")),
                notes.join(" · "),
                link.clone(),
            ));
        }
    }
    Ok(result)
}

type Completion = (u64, String, Result<Value, String>);
pub struct Sports {
    generation: u64,
    pending: Option<AbortHandle>,
    tx: mpsc::Sender<Completion>,
    rx: mpsc::Receiver<Completion>,
    league: String,
    date: String,
    tab: String,
    board: Value,
    standings: Value,
    teams: Value,
    event: Option<Value>,
    detail: Value,
    error: String,
    last: Option<Instant>,
    initialized: bool,
    discovery: Option<crate::public_sports_discovery::Discovery>,
}
impl Default for Sports {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            generation: 0,
            pending: None,
            tx,
            rx,
            league: "nhl".into(),
            date: today(),
            tab: "Games".into(),
            board: Value::Null,
            standings: Value::Null,
            teams: Value::Null,
            event: None,
            detail: Value::Null,
            error: String::new(),
            last: None,
            initialized: false,
            discovery: None,
        }
    }
}
impl Drop for Sports {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl Sports {
    pub fn cancel(&mut self) {
        if let Some(discovery) = &mut self.discovery {
            discovery.suspend();
        }
        if let Some(handle) = self.pending.take() {
            handle.abort();
        }
        self.generation = self.generation.wrapping_add(1);
    }
    pub fn reset(&mut self) {
        self.cancel();
        self.discovery = None;
        self.initialized = false;
        self.event = None;
        self.detail = Value::Null;
        self.board = Value::Null;
        self.standings = Value::Null;
        self.teams = Value::Null;
    }
    fn request(&mut self, ctx: &egui::Context) {
        self.cancel();
        self.error.clear();
        let mut input = json!({"league":self.league});
        let op = if self.tab == "Standings" {
            "publicSportsStandings"
        } else if self.tab == "Teams" {
            "publicSportsTeams"
        } else if let Some(event) = &self.event {
            input["event"] = selection(event, &self.league);
            "publicSportsEvent"
        } else {
            input["date"] = self.date.clone().into();
            "publicSportsScoreboard"
        };
        input["operation"] = op.into();
        if let Err(error) = bluefin_catalog::sports::prepare(&input) {
            self.error = error;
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
        self.last = Some(Instant::now());
        let (tx, ctx, generation, op) =
            (self.tx.clone(), ctx.clone(), self.generation, op.to_owned());
        runtime.spawn(async move {
            if let Ok(result) =
                Abortable::new(bluefin_catalog::sports_http::read(&input), registration).await
            {
                let _ = tx.send((generation, op, result));
                ctx.request_repaint();
            }
        });
    }
    fn poll(&mut self) {
        while let Ok((generation, op, result)) = self.rx.try_recv() {
            if generation != self.generation {
                continue;
            }
            self.pending = None;
            match result {
                Err(error) => self.error = error,
                Ok(value) => match op.as_str() {
                    "publicSportsEvent" => {
                        if value["schema"] == 1
                            && value["provider"] == "ESPN"
                            && value["league"] == self.league
                            && self
                                .event
                                .as_ref()
                                .is_some_and(|expected| same_game(expected, &value["event"]))
                        {
                            self.event = Some(value["event"].clone());
                            self.detail = value;
                        } else {
                            self.error = "The provider returned a different game.".into();
                        }
                    }
                    "publicSportsStandings" => self.standings = value,
                    "publicSportsTeams" => self.teams = value,
                    _ => self.board = value,
                },
            }
        }
    }
    fn follow(&mut self, ui: &mut egui::Ui, preferences: &mut Preferences, team: &Value) {
        let key = format!("espn:{}:{}", self.league, text(team, "id"));
        let Some(target) = bluefin_catalog::sports::discovery::legacy_follow_target(&key) else {
            return;
        };
        let follows = preferences.sports_followed(&target);
        if ui
            .button(if follows { "Following" } else { "Follow" })
            .clicked()
        {
            self.error = preferences
                .save_sports_followed(&target, !follows)
                .err()
                .unwrap_or_default();
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui, preferences: &mut Preferences) {
        if let Some(discovery) = &mut self.discovery {
            if discovery.show(ui, preferences) {
                self.discovery = None;
            }
            return;
        }
        if !self.initialized {
            self.league = preferences.sports_league.clone();
            self.initialized = true;
            self.request(&ui.ctx().clone());
        }
        self.poll();
        ui.heading("Sports");
        if ui.button("Explore sports").clicked() {
            self.cancel();
            self.discovery = Some(crate::public_sports_discovery::Discovery::default());
            return;
        }
        ui.small("Scores and game information · ESPN. Followed teams are saved on this device.");
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("public-sports-league")
                .selected_text(
                    LEAGUES
                        .iter()
                        .find(|(key, _)| *key == self.league)
                        .map(|(_, name)| *name)
                        .unwrap_or("League"),
                )
                .show_ui(ui, |ui| {
                    for (key, title) in LEAGUES {
                        if ui
                            .selectable_value(&mut self.league, key.into(), title)
                            .changed()
                        {
                            preferences.sports_league = self.league.clone();
                            if let Err(error) = preferences.save() {
                                self.error = error;
                            }
                            self.event = None;
                            self.detail = Value::Null;
                            self.board = Value::Null;
                            self.standings = Value::Null;
                            self.teams = Value::Null;
                            refresh = true;
                        }
                    }
                });
            ui.label("Date (UTC)");
            ui.add(
                egui::TextEdit::singleline(&mut self.date)
                    .char_limit(10)
                    .desired_width(130.0),
            );
            if ui.button("Today").clicked() {
                self.date = today();
                self.event = None;
                self.detail = Value::Null;
                self.tab = "Games".into();
                refresh = true;
            }
            if ui.button("Refresh").clicked() {
                refresh = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            for tab in ["Games", "Standings", "Teams"] {
                if ui
                    .selectable_value(&mut self.tab, tab.into(), tab)
                    .changed()
                {
                    refresh = true;
                }
            }
        });
        if refresh {
            self.request(&ui.ctx().clone());
        }
        if self.pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading scores…");
                if ui.button("Cancel").clicked() {
                    self.cancel();
                }
            });
        }
        if !self.error.is_empty() {
            ui.label(&self.error);
            if ui.button("Try again").clicked() {
                self.request(&ui.ctx().clone());
            }
        }
        if self.tab == "Standings" {
            self.show_standings(ui);
        } else if self.tab == "Teams" {
            for team in self.teams["teams"].as_array().cloned().unwrap_or_default() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(text(&team, "name"));
                    self.follow(ui, preferences, &team);
                });
            }
        } else if let Some(event) = self.event.clone() {
            if ui.button("Back to games").clicked() {
                self.event = None;
                self.detail = Value::Null;
                self.cancel();
                return;
            }
            ui.heading(text(&event, "name"));
            ui.label(text(&event["status"], "detail"));
            ui.label(text(&event, "date"));
            for side in ["away", "home"] {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(text(&event[side], "name"));
                    ui.label(text(&event[side], "score"));
                    self.follow(ui, preferences, &event[side]);
                });
            }
            if !text(&event, "venue").is_empty() {
                ui.label(text(&event, "venue"));
            }
            if !self.detail.is_null() {
                ui.small(format!(
                    "ESPN · updated {}{}",
                    text(&self.detail, "fetchedAt"),
                    if self.detail["stale"] == true {
                        " · saved response"
                    } else {
                        ""
                    }
                ));
                match detail_information(&self.detail) {
                    Ok(information) => {
                        if !information.rows.is_empty() {
                            ui.heading("Reported game state");
                        }
                        for (label, value) in information.rows {
                            ui.horizontal_wrapped(|ui| {
                                ui.strong(label);
                                ui.label(value);
                            });
                        }
                        if !information.offers.is_empty() {
                            ui.heading("Reported coverage");
                            ui.label("Provider listings do not establish a playable stream or subscription access.");
                            if let Some(observed) = information.observed_at {
                                ui.small(format!("ESPN · {observed}"));
                            }
                            for (title, note, url) in information.offers {
                                ui.strong(title);
                                ui.small(note);
                                ui.hyperlink_to("Open provider listing", url);
                            }
                        }
                    }
                    Err(error) => {
                        ui.label(error);
                    }
                }
            }
            ui.heading("Team stats");
            for stat in event["stats"].as_array().cloned().unwrap_or_default() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(text(&stat, "label"));
                    ui.label(format!(
                        "{}  ·  {}",
                        text(&stat, "away"),
                        text(&stat, "home")
                    ));
                });
            }
            if event["stats"].as_array().is_none_or(Vec::is_empty) {
                ui.label("The provider has not reported team comparisons for this game.");
            }
            ui.heading("Play-by-play");
            let plays = event["plays"].as_array().cloned().unwrap_or_default();
            if plays.is_empty() {
                ui.label("No plays have been reported for this game.");
            }
            egui::ScrollArea::vertical()
                .id_salt("public-game-plays")
                .max_height(420.0)
                .show_rows(ui, 64.0, plays.len(), |ui, range| {
                    for index in range {
                        let play = &plays[index];
                        ui.label(format!("{}  {}", text(play, "clock"), text(play, "text")));
                    }
                });
        } else {
            let mut events = self.board["events"].as_array().cloned().unwrap_or_default();
            events.sort_by_key(|event| {
                !(["home", "away"].iter().any(|side| {
                    bluefin_catalog::sports::discovery::legacy_follow_target(&format!(
                        "espn:{}:{}",
                        self.league,
                        text(&event[*side], "id")
                    ))
                    .is_some_and(|target| preferences.sports_followed(&target))
                }))
            });
            if events.is_empty() && self.pending.is_none() && self.error.is_empty() {
                ui.label("No games on this day. Choose another date or league.");
            }
            let mut selected = None;
            egui::ScrollArea::vertical()
                .id_salt("public-scoreboard")
                .max_height(ui.available_height().max(300.0))
                .show_rows(ui, 112.0, events.len(), |ui, range| {
                    for index in range {
                        let event = &events[index];
                        ui.vertical(|ui| {
                            if ui.button(text(event, "name")).clicked() {
                                selected = Some(event.clone());
                            }
                            ui.label(format!(
                                "{} {}   ·   {} {}",
                                text(&event["away"], "name"),
                                text(&event["away"], "score"),
                                text(&event["home"], "name"),
                                text(&event["home"], "score")
                            ));
                            ui.small(format!(
                                "{} · {}",
                                text(&event["status"], "detail"),
                                text(event, "date")
                            ));
                        });
                    }
                });
            if let Some(event) = selected {
                self.event = Some(event);
                self.detail = Value::Null;
                self.request(&ui.ctx().clone());
            }
        }
        if self.pending.is_none()
            && self.error.is_empty()
            && self.tab == "Games"
            && self
                .last
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(30))
            && ui.ctx().input(|i| i.focused)
            && (self.date == today()
                || self
                    .event
                    .as_ref()
                    .is_some_and(|event| event["status"]["state"] == "in"))
        {
            self.request(&ui.ctx().clone());
        }
        ui.add_space(24.0);
    }
    fn show_standings(&self, ui: &mut egui::Ui) {
        for group in self.standings["groups"]
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            ui.heading(text(&group, "name"));
            for entry in group["entries"].as_array().cloned().unwrap_or_default() {
                ui.horizontal_wrapped(|ui| {
                    if let Some(rank) = entry["rank"].as_i64() {
                        ui.label(rank.to_string());
                    }
                    ui.strong(text(&entry["team"], "name"));
                    if let Some(stats) = entry["stats"].as_object() {
                        for (name, value) in stats.iter().take(8) {
                            ui.small(format!("{name}: {}", value.as_str().unwrap_or("")));
                        }
                    }
                });
            }
        }
        if self.standings["groups"]
            .as_array()
            .is_some_and(Vec::is_empty)
        {
            ui.label("No standings have been reported for this league.");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn details_keep_both_exact_team_ids_and_never_carry_account_authority() {
        let value = json!({"id":"123","name":"Away at Home","home":{"id":"4"},"away":{"id":"30"},"date":"2026-11-29T19:00:00Z","token":"not-forwarded"});
        let detail = selection(&value, "nhl");
        assert_eq!(detail["homeId"], "4");
        assert_eq!(detail["awayId"], "30");
        assert!(detail.get("token").is_none());
        assert!(
            bluefin_catalog::sports::prepare(
                &json!({"operation":"publicSportsEvent","league":"nhl","event":detail})
            )
            .is_ok()
        );
    }
    #[test]
    fn canceled_account_or_page_completion_does_not_publish() {
        let mut model = Sports::default();
        let generation = model.generation;
        model.cancel();
        model
            .tx
            .send((
                generation,
                "publicSportsScoreboard".into(),
                Ok(json!({"events":[{"id":"123"}]})),
            ))
            .unwrap();
        model.poll();
        assert!(model.board.is_null());
    }

    fn state_fixture() -> Value {
        let play = json!({"id":"456","text":"Reported pitch","period":4,"clock":null,
            "homeScore":"2","awayScore":"3","scoring":false,"teamId":"2"});
        json!({"schema":1,"provider":"ESPN","league":"mlb","fetchedAt":"2026-11-29T13:00:00Z","stale":false,
            "event":{"id":"123","league":"mlb","status":{"state":"in"},"plays":[play.clone()],
                "home":{"id":"1","name":"Home club"},"away":{"id":"2","name":"Away club"}},
            "progression":{"periods":[{"away":"2","home":null}],"state":{"sport":"baseball","phase":"in","metrics":[],
                "latestPlay":play,
                "baseball":{"playId":"456","inning":4,"half":"bottom","balls":0,"onFirst":true,"onSecond":false}}},
            "coverage":{"event":{"providerId":"espn","league":"mlb","id":"123","homeId":"1","awayId":"2"},
                "sourceUrl":"https://site.api.espn.com/apis/site/v2/sports/baseball/mlb/summary?event=123",
                "observedAt":"2026-11-29T13:00:00Z","offers":[{"id":"radio","broadcaster":"Reported radio","medium":"radio",
                    "reportedCountry":"US","territory":"unverified","carriage":"providerListing","entitlement":"unknown",
                    "playback":"sourceOnly","sourceUrl":"https://www.espn.com/mlb/game/_/gameId/123"}]}})
    }
    #[test]
    fn reported_baseball_preserves_unknown_and_explicit_base_states() {
        let information = detail_information(&state_fixture()).unwrap();
        assert!(
            information
                .rows
                .iter()
                .any(|(name, value)| name == "Period 1" && value.contains("Not reported"))
        );
        for (name, value) in [
            ("Balls", "0"),
            ("First base", "Occupied"),
            ("Second base", "Empty"),
        ] {
            assert!(
                information
                    .rows
                    .iter()
                    .any(|(n, v)| n == name && v == value)
            );
        }
        assert!(
            !information
                .rows
                .iter()
                .any(|(name, _)| ["Third base", "Strikes", "Outs"].contains(&name.as_str()))
        );
    }
    #[test]
    fn reported_state_rejects_phase_play_and_baseball_identity_substitution() {
        let fixture = state_fixture();
        for (pointer, bad) in [
            ("/progression/state/phase", json!("post")),
            ("/progression/state/latestPlay/id", json!("999")),
            ("/progression/state/latestPlay/text", json!("Another play")),
            ("/progression/state/latestPlay/period", json!(5)),
            ("/progression/state/latestPlay/clock", json!("0:30")),
            ("/progression/state/latestPlay/homeScore", json!("9")),
            ("/progression/state/latestPlay/awayScore", json!("9")),
            ("/progression/state/latestPlay/scoring", json!(true)),
            ("/progression/state/latestPlay/teamId", json!("1")),
            ("/progression/state/baseball/playId", json!("999")),
        ] {
            let mut altered = fixture.clone();
            *altered.pointer_mut(pointer).unwrap() = bad;
            assert!(detail_information(&altered).is_err(), "{pointer}");
        }
    }
    #[test]
    fn completed_game_reports_cannot_promote_current_possession() {
        let mut fixture = state_fixture();
        fixture["event"]["status"]["state"] = "post".into();
        fixture["progression"]["state"]["phase"] = "post".into();
        fixture["progression"]["state"]["possessionTeamId"] = "1".into();
        assert!(detail_information(&fixture).is_err());
        fixture["progression"]["state"]
            .as_object_mut()
            .unwrap()
            .remove("possessionTeamId");
        let details = detail_information(&fixture).unwrap();
        assert!(!details.rows.iter().any(|(name, _)| name == "Possession"));
        assert!(
            details
                .rows
                .iter()
                .any(|(name, value)| name == "Game state" && value == "Completed")
        );
    }
    #[test]
    fn coverage_retains_exact_source_only_identity_and_rejects_media_substitution() {
        let fixture = state_fixture();
        let information = detail_information(&fixture).unwrap();
        assert!(information.offers[0].0.contains("radio"));
        assert!(
            information.offers[0]
                .1
                .contains("Access and territory unverified")
        );
        assert_eq!(
            information.offers[0].2,
            "https://www.espn.com/mlb/game/_/gameId/123"
        );
        for (pointer, bad) in [
            ("/coverage/event/homeId", "99"),
            (
                "/coverage/offers/0/sourceUrl",
                "https://private.invalid/stream",
            ),
            ("/coverage/offers/0/playback", "play"),
            ("/coverage/offers/0/territory", "worldwide"),
        ] {
            let mut altered = fixture.clone();
            *altered.pointer_mut(pointer).unwrap() = bad.into();
            assert!(detail_information(&altered).is_err());
        }
    }
    #[test]
    fn a_different_game_response_cannot_replace_the_selected_detail() {
        let mut model = Sports::default();
        let fixture = state_fixture();
        model.league = "mlb".into();
        model.event = Some(fixture["event"].clone());
        let mut wrong = fixture.clone();
        wrong["event"]["away"]["id"] = "99".into();
        model
            .tx
            .send((model.generation, "publicSportsEvent".into(), Ok(wrong)))
            .unwrap();
        model.poll();
        assert_eq!(model.event.as_ref().unwrap()["away"]["id"], "2");
        assert!(model.detail.is_null());
        assert!(model.error.contains("different game"));
    }
}
