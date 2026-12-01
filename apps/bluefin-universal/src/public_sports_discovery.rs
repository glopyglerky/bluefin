//! Native discovery uses the shared Sports parser and transport, with bounded view state.
use crate::public_preferences::Preferences;
use bluefin_catalog::sports::discovery::{CompetitionKey, FollowTarget};
use eframe::egui;
use futures_util::future::{AbortHandle, Abortable};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::mpsc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
type Result<T> = std::result::Result<T, String>;
const PAGE: usize = 20;
const MAX_ROWS: usize = 100_000;
fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn id(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    })
}
fn today() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|t| bluefin_catalog::sports::utc_date(t.as_secs()).ok())
        .unwrap_or_default()
}
fn array<'a>(value: &'a Value, key: &str, max: usize) -> Result<&'a [Value]> {
    value[key]
        .as_array()
        .filter(|v| v.len() <= max)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("Invalid bounded sports {key}."))
}
fn valid_rows(rows: &[Value]) -> Result<()> {
    let mut ids = BTreeSet::new();
    for row in rows {
        if !id(&row["id"])
            || !ids.insert(text(row, "id"))
            || text(row, "name").is_empty() && row["name"].is_string()
        {
            return Err("The provider returned an invalid row identity.".into());
        }
    }
    Ok(())
}
fn status(v: &Value) -> String {
    let mut values = Vec::new();
    if !text(v, "detail").is_empty() {
        values.push(text(v, "detail").to_owned());
    }
    if let Some(period) = v["period"].as_u64() {
        values.push(format!("Period {period}"));
    }
    if !text(v, "clock").is_empty() {
        values.push(text(v, "clock").to_owned());
    }
    if values.is_empty() {
        values.push(
            match text(v, "state") {
                "pre" => "Scheduled",
                "in" => "In progress",
                "post" => "Completed",
                _ => "Status not reported",
            }
            .into(),
        );
    }
    values.join(" · ")
}
fn event_link(raw: &str, competition: &str, event: &str) -> bool {
    if raw.len() > 1024
        || !raw.is_ascii()
        || raw.contains('%')
        || raw.contains('\\')
        || raw.contains("..")
    {
        return false;
    }
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "https"
        || url.host_str() != Some("www.espn.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    let key: Vec<_> = competition.split(':').collect();
    if key.len() != 3 {
        return false;
    }
    let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
    let prefix = parts.first().copied().unwrap_or("");
    let allowed = match key[1] {
        "australian-football" => prefix == "afl",
        "racing" => prefix == key[2] || prefix == "racing",
        "soccer" | "rugby" | "tennis" | "golf" | "mma" => prefix == key[1],
        _ => prefix == key[1] || prefix == key[2],
    };
    if !allowed {
        return false;
    }
    if key[1] == "golf" {
        return url.path() == "/golf/leaderboard"
            && url.query() == Some(format!("tournamentId={event}").as_str());
    }
    url.query().is_none()
        && parts
            .windows(2)
            .any(|p| matches!(p[0], "gameId" | "eventId" | "id") && p[1] == event)
}
fn validate_coverage(input: &Value, value: &Value) -> Result<()> {
    let coverage = &value["coverage"];
    if coverage.is_null() {
        return Ok(());
    }
    if coverage["event"]["providerId"] != "espn"
        || coverage["event"]["competitionId"] != input["competitionId"]
        || coverage["event"]["eventId"] != input["eventId"]
        || coverage["scope"] != "event"
        || coverage["playback"] != "sourceOnly"
    {
        return Err("The coverage belongs to another event.".into());
    }
    let offers = array(coverage, "offers", 32)?;
    let source = text(&value["event"], "sourceUrl");
    let mut seen = BTreeSet::new();
    for offer in offers {
        if text(offer, "id").is_empty()
            || !seen.insert(text(offer, "id"))
            || text(offer, "broadcaster").is_empty()
            || !["television", "radio", "online", "unknown"].contains(&text(offer, "medium"))
            || offer["territory"] != "unverified"
            || offer["carriage"] != "providerListing"
            || offer["entitlement"] != "unknown"
            || offer["playback"] != "sourceOnly"
            || offer["sourceUrl"] != source
            || !event_link(source, text(input, "competitionId"), text(input, "eventId"))
        {
            return Err("Invalid event-only broadcast listing.".into());
        }
    }
    Ok(())
}
fn bounded(value: &Value, maximum: usize, required: bool) -> bool {
    if value.is_null() {
        return !required;
    }
    value
        .as_str()
        .is_some_and(|s| !s.is_empty() && s.len() <= maximum && !s.chars().any(char::is_control))
}
fn validate_stats(rows: &[Value]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for row in rows {
        if !bounded(&row["name"], 256, true)
            || !bounded(&row["label"], 512, true)
            || !bounded(&row["home"], 512, false)
            || !bounded(&row["away"], 512, false)
            || !seen.insert(text(row, "name"))
        {
            return Err("Invalid paired sports statistics.".into());
        }
    }
    Ok(())
}
fn validate_summary(input: &Value, contest: &Value) -> Result<()> {
    let caps = &contest["detailCapabilities"];
    if !caps["summary"].is_boolean() || !["scoreboard", "summary"].contains(&text(caps, "source")) {
        return Err("Invalid contest detail capabilities.".into());
    }
    let sport = text(input, "competitionId").split(':').nth(1).unwrap_or("");
    let participants = array(contest, "participants", PAGE)?;
    let numeric = |v: &Value| {
        v.as_str().is_some_and(|s| {
            !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit())
        })
    };
    let supported = contest["kind"] == "teamMatch"
        && ["football", "basketball", "baseball", "hockey", "soccer"].contains(&sport)
        && contest["id"] == input["eventId"]
        && numeric(&contest["id"])
        && contest["participantCount"] == 2
        && participants.len() == 2
        && participants
            .iter()
            .all(|p| p["kind"] == "team" && numeric(&p["id"]))
        && participants[0]["side"] == "home"
        && participants[1]["side"] == "away";
    if caps["summary"] != supported
        || caps["source"] == "summary" && !supported
        || input["detail"] == true && caps["source"] != "summary"
    {
        return Err("The selected contest summary is unavailable.".into());
    }
    validate_stats(array(contest, "stats", 50)?)?;
    let plays = array(contest, "plays", 1000)?;
    let drives = array(contest, "drives", 64)?;
    let latest = plays.last().unwrap_or(&Value::Null);
    if &contest["latestPlay"] != latest {
        return Err("The latest play differs from the reported sequence.".into());
    }
    let participant_ids: BTreeSet<_> = participants.iter().map(|p| text(p, "id")).collect();
    let mut play_ids = BTreeSet::new();
    for play in plays {
        if !numeric(&play["id"])
            || !play_ids.insert(text(play, "id"))
            || !bounded(&play["text"], 2048, true)
            || !bounded(&play["clock"], 64, false)
            || !bounded(&play["homeScore"], 64, false)
            || !bounded(&play["awayScore"], 64, false)
            || !play["scoring"].is_boolean()
            || !play["teamId"].is_null() && !participant_ids.contains(text(play, "teamId"))
        {
            return Err("A reported play belongs to another participant.".into());
        }
    }
    let state = &contest["reportedState"];
    if !state.is_null() {
        if state["sport"] != sport
            || state["phase"] != contest["status"]["state"]
            || !state["latestPlay"].is_null() && &state["latestPlay"] != latest
        {
            return Err("The reported state belongs to another phase or play.".into());
        }
        validate_stats(array(state, "metrics", 6)?)?;
        if !state["possessionTeamId"].is_null()
            && (state["phase"] != "in"
                || !participant_ids.contains(text(state, "possessionTeamId")))
        {
            return Err("Possession is not current for this contest.".into());
        }
        let baseball = &state["baseball"];
        if !baseball.is_null()
            && (sport != "baseball" || latest.is_null() || baseball["playId"] != latest["id"])
        {
            return Err("The reported baseball state has a different play identity.".into());
        }
    }
    if !contest["football"].is_null()
        && (sport != "football"
            || contest["status"]["state"] != "in"
            || !participant_ids.contains(text(&contest["football"], "possessionTeamId")))
    {
        return Err("The football position is not current for this contest.".into());
    }
    let mut assigned = BTreeSet::new();
    let mut drive_ids = BTreeSet::new();
    for drive in drives {
        if sport != "football"
            || !numeric(&drive["id"])
            || !drive_ids.insert(text(drive, "id"))
            || !bounded(&drive["description"], 240, false)
            || !bounded(&drive["result"], 64, false)
            || !drive["teamId"].is_null() && !participant_ids.contains(text(drive, "teamId"))
        {
            return Err("Invalid football drive identity.".into());
        }
        for play in array(drive, "playIds", 1000)? {
            let play = play.as_str().ok_or("Invalid drive play identity.")?;
            if !play_ids.contains(play) || !assigned.insert(play) {
                return Err("A drive substituted or repeated a play.".into());
            }
        }
    }
    let football = &contest["football"];
    if !football["firstDown"].is_null() {
        let position = football["yardsToEndzone"]
            .as_u64()
            .filter(|n| *n <= 100)
            .ok_or("Invalid field position.")?;
        let gain = football["firstDown"]["yardsToGain"]
            .as_u64()
            .filter(|n| *n > 0 && *n <= position)
            .ok_or("Invalid first-down gain.")?;
        if football["firstDown"]["yardsToEndzone"].as_u64() != Some(position - gain) {
            return Err("The first-down location differs from the reported gain.".into());
        }
    }
    Ok(())
}
struct Page {
    value: Value,
    rows: Vec<Value>,
    total: usize,
    next: Option<String>,
}
fn decode(input: &Value, value: Value) -> Result<Page> {
    let prepared = bluefin_catalog::sports::prepare(input)?;
    if value["schema"] != 1
        || value["provider"] != "ESPN"
        || value["stale"] != false
        || value["dataAuthorization"] != "operatorEvidenceRequired"
        || value["sourceUrl"] != prepared["url"]
        || text(&value, "fetchedAt").is_empty()
        || !["ready", "empty", "partial", "unsupported"].contains(&text(&value, "availability"))
    {
        return Err("Invalid current sports response.".into());
    }
    let op = text(input, "operation");
    if op != "publicSportsDirectory" && value["competition"]["id"] != input["competitionId"] {
        return Err("The competition identity changed.".into());
    }
    if op == "publicSportsCompetitionInfo" {
        return Ok(Page {
            value,
            rows: vec![],
            total: 0,
            next: None,
        });
    }
    if op != "publicSportsDirectory" && value["date"] != input["date"] {
        return Err("The selected date changed.".into());
    }
    let rows = match op {
        "publicSportsDirectory" => {
            let expected = if input["sport"].is_null() {
                "sports"
            } else {
                "competitions"
            };
            if value["kind"] != expected || value["sport"] != input["sport"] {
                return Err("The selected sport changed.".into());
            }
            let rows = array(&value, "items", PAGE)?;
            for row in rows {
                if row["providerId"] != "espn"
                    || row["dataAuthorization"] != "operatorEvidenceRequired"
                    || !input["sport"].is_null() && row["sport"] != input["sport"]
                {
                    return Err("The directory row belongs to another sport.".into());
                }
            }
            rows.to_vec()
        }
        "publicSportsCompetition" => array(&value, "events", PAGE)?.to_vec(),
        "publicSportsEventContests" | "publicSportsContest" => {
            if value["event"]["id"] != input["eventId"] {
                return Err("The parent event changed.".into());
            }
            validate_coverage(input, &value)?;
            if op == "publicSportsEventContests" {
                array(&value, "contests", PAGE)?.to_vec()
            } else {
                let contest = &value["contest"];
                let identity = &value["identity"];
                if contest["id"] != input["contestId"]
                    || identity["providerId"] != "espn"
                    || ["competitionId", "eventId", "contestId", "participantIds"]
                        .iter()
                        .any(|key| identity[*key] != input[*key])
                {
                    return Err("The selected contest identity changed.".into());
                }
                let rows = array(contest, "participants", PAGE)?;
                if contest["participantCount"]
                    .as_u64()
                    .is_none_or(|n| n < rows.len() as u64)
                {
                    return Err("The participant count differs from the page.".into());
                }
                let match_kind = matches!(text(contest, "kind"), "teamMatch" | "athleteMatch");
                if match_kind {
                    let pair = array(input, "participantIds", 2)?;
                    if contest["participantCount"] != 2
                        || pair.len() != 2
                        || rows.len() != 2
                        || rows.iter().zip(pair).any(|(row, id)| &row["id"] != id)
                    {
                        return Err("The selected participant pair changed.".into());
                    }
                } else if !input["participantIds"].is_null() {
                    return Err("A leaderboard has no opponent pair.".into());
                }
                validate_summary(input, contest)?;
                rows.to_vec()
            }
        }
        _ => return Err("Unsupported discovery operation.".into()),
    };
    if op == "publicSportsDirectory" {
        let mut seen = BTreeSet::new();
        for row in &rows {
            if text(row, "id").is_empty() || !seen.insert(text(row, "id")) {
                return Err("Repeated directory identity.".into());
            }
        }
    } else {
        valid_rows(&rows)?;
    }
    let total_value = if op == "publicSportsContest" {
        &value["contest"]["participantCount"]
    } else {
        &value["total"]
    };
    let total = total_value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n <= MAX_ROWS)
        .ok_or("Invalid sports result count.")?;
    if rows.len() > total {
        return Err("Invalid sports result range.".into());
    }
    let next = if value["nextCursor"].is_null() {
        None
    } else {
        Some(
            value["nextCursor"]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 1024)
                .ok_or("Invalid sports continuation.")?
                .to_owned(),
        )
    };
    Ok(Page {
        value,
        rows,
        total,
        next,
    })
}
#[derive(Default)]
struct Window {
    pages: BTreeMap<usize, Vec<Value>>,
    cursors: BTreeMap<usize, Option<String>>,
    identities: BTreeMap<usize, Vec<String>>,
    total: Option<usize>,
    desired: usize,
}
impl Window {
    fn new() -> Self {
        Self {
            cursors: BTreeMap::from([(0, None)]),
            ..Self::default()
        }
    }
    fn row(&self, index: usize) -> Option<&Value> {
        let (&start, rows) = self.pages.range(..=index).next_back()?;
        rows.get(index - start)
    }
    fn missing(&self, index: usize) -> Option<usize> {
        if self.total.is_some_and(|n| index >= n) || self.row(index).is_some() {
            return None;
        }
        let (&start, _) = self.cursors.range(..=index).next_back()?;
        match self.pages.get(&start) {
            Some(rows) if self.cursors.contains_key(&(start + rows.len())) => {
                Some(start + rows.len())
            }
            _ => Some(start),
        }
    }
    fn accept(
        &mut self,
        start: usize,
        cursor: &Option<String>,
        page: &Page,
    ) -> Result<Option<usize>> {
        let end = start
            .checked_add(page.rows.len())
            .ok_or("Invalid sports range.")?;
        let identities: Vec<_> = page.rows.iter().map(|r| text(r, "id").to_owned()).collect();
        if end > page.total
            || self.total.is_some_and(|n| n != page.total)
            || self
                .identities
                .get(&start)
                .is_some_and(|old| old != &identities)
        {
            return Err("Sports results changed. Refresh this selection.".into());
        }
        if page.next.is_none() && end != page.total
            || page.next.is_some() && end >= page.total
            || page.next.is_some() && &page.next == cursor
        {
            return Err("The sports continuation no longer matches the result range.".into());
        }
        let mut invalidated = None;
        if !page.rows.is_empty() {
            if let Some(next) = &page.next {
                if self
                    .cursors
                    .get(&end)
                    .is_some_and(|old| old.as_ref() != Some(next))
                {
                    self.cursors.retain(|at, _| *at < end);
                    invalidated = Some(end);
                }
                self.cursors.insert(end, Some(next.clone()));
            }
            self.pages.insert(start, page.rows.clone());
            self.identities.insert(start, identities);
            while self.pages.len() > 4 {
                let remove = self
                    .pages
                    .keys()
                    .copied()
                    .filter(|at| *at != start)
                    .max_by_key(|at| at.abs_diff(self.desired))
                    .ok_or("Invalid sports resident window.")?;
                self.pages.remove(&remove);
            }
        } else if let Some(next) = &page.next {
            self.cursors.insert(start, Some(next.clone()));
        }
        if self.cursors.len() > 5001 {
            return Err("Too many sports continuation markers.".into());
        }
        self.total = Some(page.total);
        Ok(invalidated)
    }
}
struct RefreshCandidate {
    input: Value,
    window: Window,
    error: String,
}
impl RefreshCandidate {
    fn request(&self) -> Option<(Value, Option<String>)> {
        let cursor = self.window.cursors.get(&0)?.clone();
        let mut input = self.input.clone();
        if let Some(cursor) = &cursor {
            input["cursor"] = cursor.clone().into();
        }
        Some((input, cursor))
    }
}
#[derive(Debug, PartialEq, Eq)]
enum NextRead {
    None,
    Page { start: usize, empty: usize },
    Refresh { empty: usize },
    Detail,
}
struct Frame {
    input: Value,
    title: String,
    window: Window,
    latest: Value,
    detail: Value,
    detail_error: String,
    follow_error: String,
    detail_stale: bool,
    detail_requested: bool,
    detail_due: bool,
    refresh: Option<RefreshCandidate>,
    errors: BTreeMap<usize, String>,
    participant: Option<String>,
    play: Option<String>,
    drive: Option<String>,
    scoring_drives: bool,
    scroll: f32,
    last: Option<Instant>,
    stale: bool,
    date_input: String,
    base_motion: ReportedMotion,
    detail_motion: ReportedMotion,
}
impl Frame {
    fn new(input: Value, title: String) -> Self {
        let date_input = text(&input, "date").to_owned();
        Self {
            input,
            title,
            date_input,
            base_motion: ReportedMotion::default(),
            detail_motion: ReportedMotion::default(),
            window: Window::new(),
            latest: Value::Null,
            detail: Value::Null,
            detail_error: String::new(),
            follow_error: String::new(),
            detail_stale: false,
            detail_requested: false,
            detail_due: false,
            refresh: None,
            errors: BTreeMap::new(),
            participant: None,
            play: None,
            drive: None,
            scoring_drives: false,
            scroll: 0.0,
            last: None,
            stale: false,
        }
    }
}
#[derive(Clone)]
enum Task {
    Page {
        start: usize,
        cursor: Option<String>,
        empty: usize,
    },
    Refresh {
        cursor: Option<String>,
        empty: usize,
    },
    Name(String),
    Detail,
}
struct Pending {
    task: Task,
    abort: AbortHandle,
}
struct Completion {
    generation: u64,
    id: u64,
    input: Value,
    result: Result<Value>,
}
pub struct Discovery {
    frames: Vec<Frame>,
    generation: u64,
    next_id: u64,
    pending: BTreeMap<u64, Pending>,
    tx: mpsc::Sender<Completion>,
    rx: mpsc::Receiver<Completion>,
    paused: bool,
    foreground: bool,
    refresh_visible: bool,
    names: BTreeMap<String, Value>,
    name_order: VecDeque<String>,
    name_errors: BTreeSet<String>,
    follow_names: BTreeMap<String, ObservedFollowName>,
    following_date: String,
    animate_reports: bool,
}
impl Default for Discovery {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            frames: vec![Frame::new(
                json!({"operation":"publicSportsDirectory"}),
                "Explore sports".into(),
            )],
            generation: 0,
            next_id: 0,
            pending: BTreeMap::new(),
            tx,
            rx,
            paused: false,
            foreground: true,
            refresh_visible: false,
            names: BTreeMap::new(),
            name_order: VecDeque::new(),
            name_errors: BTreeSet::new(),
            follow_names: BTreeMap::new(),
            following_date: today(),
            animate_reports: false,
        }
    }
}
impl Drop for Discovery {
    fn drop(&mut self) {
        self.cancel_tasks();
    }
}
impl Discovery {
    fn frame(&self) -> &Frame {
        self.frames
            .last()
            .expect("discovery always retains its root")
    }
    fn frame_mut(&mut self) -> &mut Frame {
        self.frames
            .last_mut()
            .expect("discovery always retains its root")
    }
    fn cancel_tasks(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        for (_, pending) in std::mem::take(&mut self.pending) {
            pending.abort.abort();
        }
        let frame = self.frame_mut();
        frame.stale = !frame.latest.is_null();
        frame.detail_stale = !frame.detail.is_null();
    }
    pub fn suspend(&mut self) {
        self.cancel_tasks();
        self.paused = true;
    }
    fn set_foreground(&mut self, focused: bool) {
        if self.foreground && !focused {
            self.cancel_tasks();
        } else if !self.foreground && focused && !self.paused {
            self.refresh_visible = true;
        }
        self.foreground = focused;
    }
    fn resume(&mut self) {
        self.paused = false;
        self.refresh_visible = true;
        if let Some(refresh) = &mut self.frame_mut().refresh {
            refresh.error.clear();
        }
    }
    fn begin_refresh(&mut self, input: Value) -> Result<()> {
        bluefin_catalog::sports::prepare(&input)?;
        self.cancel_tasks();
        self.paused = false;
        self.refresh_visible = true;
        self.name_errors.clear();
        self.frame_mut().refresh = Some(RefreshCandidate {
            input,
            window: Window::new(),
            error: String::new(),
        });
        Ok(())
    }
    fn accept_page(
        &mut self,
        start: usize,
        cursor: &Option<String>,
        empty: usize,
        page: Page,
    ) -> Result<NextRead> {
        let frame = self.frame_mut();
        let invalidated = frame.window.accept(start, cursor, &page)?;
        if let Some(end) = invalidated {
            frame.errors.retain(|at, _| *at < end);
        }
        frame.detail_stale = !frame.detail.is_null();
        frame.latest = page.value;
        frame.stale = false;
        frame.last = Some(Instant::now());
        frame.errors.remove(&start);
        if page.rows.is_empty() && page.next.is_some() {
            if empty + 1 < 5 {
                return Ok(NextRead::Page {
                    start,
                    empty: empty + 1,
                });
            }
            frame.errors.insert(
                start,
                "Five empty pages were reported. Continue to the next provider page.".into(),
            );
            return Ok(NextRead::None);
        }
        frame.detail_due = frame.detail_requested
            && frame.latest["contest"]["detailCapabilities"]["summary"] == true;
        Ok(if frame.detail_due {
            NextRead::Detail
        } else {
            NextRead::None
        })
    }
    fn accept_refresh(
        &mut self,
        cursor: &Option<String>,
        empty: usize,
        page: Page,
    ) -> Result<NextRead> {
        let refresh = self
            .frame_mut()
            .refresh
            .as_mut()
            .ok_or("This refresh was retired.")?;
        if refresh.window.cursors.get(&0) != Some(cursor) {
            return Err("The refresh continuation changed.".into());
        }
        refresh.window.accept(0, cursor, &page)?;
        if page.rows.is_empty() && page.next.is_some() {
            if empty + 1 < 5 {
                return Ok(NextRead::Refresh { empty: empty + 1 });
            }
            refresh.error =
                "Five empty pages were reported. Continue refresh to the next provider page."
                    .into();
            return Ok(NextRead::None);
        }
        let frame = self.frame_mut();
        let refresh = frame.refresh.take().ok_or("This refresh was retired.")?;
        let changed_selection = frame.input != refresh.input;
        frame.input = refresh.input;
        frame.date_input = text(&frame.input, "date").to_owned();
        frame.window = refresh.window;
        frame.latest = page.value;
        frame.errors.clear();
        frame.stale = false;
        frame.last = Some(Instant::now());
        frame.scroll = 0.0;
        if changed_selection {
            frame.detail = Value::Null;
            frame.participant = None;
            frame.play = None;
            frame.drive = None;
        }
        frame.detail_error.clear();
        frame.detail_stale = !frame.detail.is_null();
        frame.detail_due = frame.detail_requested
            && frame.latest["contest"]["detailCapabilities"]["summary"] == true;
        Ok(if frame.detail_due {
            NextRead::Detail
        } else {
            NextRead::None
        })
    }
    fn scheduled_read(&mut self, now: Instant) -> NextRead {
        if self.paused || !self.foreground || self.has_page() {
            return NextRead::None;
        }
        if let Some(refresh) = &self.frame().refresh {
            if !self.refresh_visible || !refresh.error.is_empty() {
                return NextRead::None;
            }
            self.refresh_visible = false;
            return NextRead::Refresh { empty: 0 };
        }
        let frame = self.frame();
        let live = frame.latest["event"]["status"]["state"] == "in"
            || frame.latest["contest"]["status"]["state"] == "in"
            || frame.input["date"] == today();
        let due = live
            && frame.errors.is_empty()
            && frame
                .last
                .is_some_and(|at| now.saturating_duration_since(at) >= Duration::from_secs(30));
        if !self.refresh_visible && !due {
            return NextRead::None;
        }
        let start = frame
            .window
            .cursors
            .range(..=frame.window.desired)
            .next_back()
            .map(|(at, _)| *at)
            .unwrap_or(0);
        self.refresh_visible = false;
        NextRead::Page { start, empty: 0 }
    }
    fn cancel_detail_tasks(&mut self) {
        let ids: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(id, pending)| matches!(pending.task, Task::Detail).then_some(*id))
            .collect();
        for id in ids {
            if let Some(pending) = self.pending.remove(&id) {
                pending.abort.abort();
            }
        }
        let saved = !self.frame().detail.is_null();
        self.frame_mut().detail_stale = saved;
    }
    fn cancel_details(&mut self) {
        self.cancel_detail_tasks();
        self.frame_mut().detail_requested = false;
        self.frame_mut().detail_due = false;
    }
    fn run_next(&mut self, ctx: &egui::Context, next: NextRead) {
        match next {
            NextRead::None => {}
            NextRead::Page { start, empty } => self.request_page(ctx, start, empty),
            NextRead::Refresh { empty } => self.request_refresh(ctx, empty),
            NextRead::Detail => {
                self.cancel_detail_tasks();
                self.request_detail(ctx);
            }
        }
    }
    fn has_page(&self) -> bool {
        self.pending
            .values()
            .any(|p| matches!(p.task, Task::Page { .. } | Task::Refresh { .. }))
    }
    fn has_detail(&self) -> bool {
        self.pending
            .values()
            .any(|p| matches!(p.task, Task::Detail))
    }
    fn error(&mut self, task: &Task, error: String) {
        match task {
            Task::Page { start, .. } => {
                let frame = self.frame_mut();
                frame.stale = !frame.latest.is_null();
                frame.errors.insert(*start, error);
            }
            Task::Refresh { .. } => {
                if let Some(refresh) = &mut self.frame_mut().refresh {
                    refresh.error = error;
                }
            }
            Task::Detail => self.frame_mut().detail_error = error,
            Task::Name(id) => {
                self.name_errors.insert(id.clone());
                while self.name_errors.len() > 128 {
                    self.name_errors.pop_first();
                }
            }
        }
    }
    fn start(&mut self, ctx: &egui::Context, task: Task, input: Value) {
        if self.paused || !self.foreground {
            return;
        }
        if let Err(error) = bluefin_catalog::sports::prepare(&input) {
            self.error(&task, error);
            return;
        }
        let runtime = match crate::public_transport::runtime() {
            Ok(r) => r,
            Err(e) => {
                self.error(&task, e);
                return;
            }
        };
        let (handle, registration) = AbortHandle::new_pair();
        self.next_id = self.next_id.wrapping_add(1);
        let (id, generation, tx, ctx) =
            (self.next_id, self.generation, self.tx.clone(), ctx.clone());
        self.pending.insert(
            id,
            Pending {
                task,
                abort: handle,
            },
        );
        runtime.spawn(async move {
            if let Ok(result) =
                Abortable::new(bluefin_catalog::sports_http::read(&input), registration).await
            {
                let _ = tx.send(Completion {
                    generation,
                    id,
                    input,
                    result,
                });
                ctx.request_repaint();
            }
        });
    }
    fn request_page(&mut self, ctx: &egui::Context, start: usize, empty: usize) {
        if self.has_page() || self.frame().refresh.is_some() || self.paused || !self.foreground {
            return;
        }
        let Some(cursor) = self.frame().window.cursors.get(&start).cloned() else {
            return;
        };
        let mut input = self.frame().input.clone();
        if let Some(cursor) = &cursor {
            input["cursor"] = cursor.clone().into();
        }
        self.frame_mut().errors.remove(&start);
        self.refresh_visible = false;
        self.start(
            ctx,
            Task::Page {
                start,
                cursor,
                empty,
            },
            input,
        );
    }
    fn request_refresh(&mut self, ctx: &egui::Context, empty: usize) {
        if self.has_page() || self.paused || !self.foreground {
            return;
        }
        let Some(refresh) = &mut self.frame_mut().refresh else {
            return;
        };
        let Some((input, cursor)) = refresh.request() else {
            return;
        };
        refresh.error.clear();
        self.refresh_visible = false;
        self.start(ctx, Task::Refresh { cursor, empty }, input);
    }
    fn request_detail(&mut self, ctx: &egui::Context) {
        self.frame_mut().detail_requested = true;
        if self.paused || !self.foreground || self.frame().refresh.is_some() {
            return;
        }
        if self.has_detail()
            || self.frame().latest["contest"]["detailCapabilities"]["summary"] != true
        {
            return;
        }
        let mut input = self.frame().input.clone();
        input["detail"] = true.into();
        self.frame_mut().detail_error.clear();
        self.frame_mut().detail_due = false;
        self.start(ctx, Task::Detail, input);
    }
    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(reply) = self.rx.try_recv() {
            if reply.generation != self.generation {
                continue;
            }
            let Some(pending) = self.pending.remove(&reply.id) else {
                continue;
            };
            let result = reply.result.and_then(|value| decode(&reply.input, value));
            match result {
                Err(error) => self.error(&pending.task, error),
                Ok(page) => match pending.task {
                    Task::Name(id) => {
                        self.names
                            .insert(id.clone(), page.value["competition"].clone());
                        self.name_order.retain(|old| old != &id);
                        self.name_order.push_back(id);
                        while self.name_order.len() > 128 {
                            if let Some(id) = self.name_order.pop_front() {
                                self.names.remove(&id);
                            }
                        }
                    }
                    Task::Detail => {
                        remember_follow_names(&mut self.follow_names, &page.value);
                        let frame = self.frame_mut();
                        frame.detail = page.value;
                        frame.detail_stale = false;
                        frame.detail_error.clear();
                    }
                    task @ Task::Page { .. } | task @ Task::Refresh { .. } => {
                        let result = match &task {
                            Task::Page {
                                start,
                                cursor,
                                empty,
                            } => self.accept_page(*start, cursor, *empty, page),
                            Task::Refresh { cursor, empty } => {
                                self.accept_refresh(cursor, *empty, page)
                            }
                            _ => unreachable!(),
                        };
                        match result {
                            Ok(next) => {
                                let value = self.frame().latest.clone();
                                remember_follow_names(&mut self.follow_names, &value);
                                self.run_next(ctx, next);
                            }
                            Err(error) => self.error(&task, error),
                        }
                    }
                },
            }
        }
    }
    fn hydrate(&mut self, ctx: &egui::Context, rows: &[Value]) {
        if self.frame().refresh.is_some()
            || self.frame().input["operation"] != "publicSportsDirectory"
            || self.frame().input["sport"].is_null()
        {
            return;
        }
        for row in rows {
            let count = self
                .pending
                .values()
                .filter(|p| matches!(p.task, Task::Name(_)))
                .count();
            if count >= 2 {
                break;
            }
            let id = text(row, "id");
            if row["nameStatus"] == "providerKey"
                && !self.names.contains_key(id)
                && !self.name_errors.contains(id)
                && !self
                    .pending
                    .values()
                    .any(|p| matches!(&p.task,Task::Name(other)if other==id))
            {
                self.start(
                    ctx,
                    Task::Name(id.into()),
                    json!({"operation":"publicSportsCompetitionInfo","competitionId":id}),
                );
            }
        }
    }
    fn open(&mut self, input: Value, title: String) {
        self.cancel_tasks();
        self.paused = false;
        if self.frames.len() < 5 {
            self.frames.push(Frame::new(input, title));
        }
    }
    fn open_following(&mut self, input: Value, title: String) {
        self.cancel_tasks();
        self.frames.truncate(1);
        self.paused = false;
        self.frames.push(Frame::new(input, title));
    }
    fn select(&mut self, row: &Value) {
        let input = &self.frame().input;
        let title = text(row, "name").to_owned();
        let next = match text(input, "operation") {
            "publicSportsDirectory" if input["sport"].is_null() => {
                Some(json!({"operation":"publicSportsDirectory","sport":row["sport"]}))
            }
            "publicSportsDirectory" => Some(
                json!({"operation":"publicSportsCompetition","competitionId":row["id"],"date":today()}),
            ),
            "publicSportsCompetition" => Some(
                json!({"operation":"publicSportsEventContests","competitionId":input["competitionId"],"date":input["date"],"eventId":row["id"]}),
            ),
            "publicSportsEventContests" => {
                let mut next = json!({"operation":"publicSportsContest","competitionId":input["competitionId"],"date":input["date"],"eventId":input["eventId"],"contestId":row["id"]});
                if matches!(text(row, "kind"), "teamMatch" | "athleteMatch") {
                    let pair = row["participants"].as_array().filter(|p| p.len() == 2);
                    let Some(pair) = pair else {
                        return;
                    };
                    next["participantIds"] = pair
                        .iter()
                        .map(|p| p["id"].clone())
                        .collect::<Vec<_>>()
                        .into();
                }
                Some(next)
            }
            _ => None,
        };
        if let Some(next) = next {
            self.open(next, title);
        } else {
            self.frame_mut().participant = Some(text(row, "id").to_owned());
        }
    }
    /// Returns true only for the explicit exit to the retained seven shortcuts.
    pub fn show(&mut self, ui: &mut egui::Ui, preferences: &mut Preferences) -> bool {
        let focused = ui.ctx().input(|i| i.focused);
        self.set_foreground(focused);
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let mut back = false;
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.frames.len() > 1 {
                    "Back"
                } else {
                    "Back to sports shortcuts"
                })
                .clicked()
            {
                back = true;
            }
            ui.heading(&self.frame().title);
            if ui.button("Refresh").clicked() {
                refresh = true;
            }
            if self.paused {
                if ui.button("Resume loading").clicked() {
                    self.resume();
                }
            } else if !self.pending.is_empty() && ui.button("Cancel loading").clicked() {
                self.suspend();
            }
        });
        if back {
            self.cancel_tasks();
            if self.frames.len() == 1 {
                return true;
            }
            self.frames.pop();
            self.resume();
            return false;
        }
        let mut date = self.frame().date_input.clone();
        if !date.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Date (UTC)");
                ui.add(
                    egui::TextEdit::singleline(&mut date)
                        .char_limit(10)
                        .desired_width(130.0),
                );
                if ui.button("Show date").clicked() {
                    refresh = true;
                }
                if ui.button("Today").clicked() {
                    date = today();
                    refresh = true;
                }
            });
        }
        self.frame_mut().date_input = date.clone();
        if refresh {
            let mut input = self.frame().input.clone();
            if !date.is_empty() {
                input["date"] = date.into();
            }
            if let Err(error) = self.begin_refresh(input) {
                self.frame_mut().errors.insert(0, error);
            }
        }
        if let Some(candidate) = &self.frame().refresh {
            ui.label(if self.paused {
                "Refresh paused. Saved results remain available."
            } else {
                "Refreshing this selection. Saved results remain available."
            });
            if candidate.input["date"] != self.frame().input["date"] {
                ui.small(format!(
                    "Showing saved results for {} while loading {}.",
                    text(&self.frame().input, "date"),
                    text(&candidate.input, "date")
                ));
            }
            let error = candidate.error.clone();
            if !error.is_empty() {
                ui.label(&error);
                if ui
                    .button(if error.starts_with("Five empty") {
                        "Continue refresh"
                    } else {
                        "Retry refresh"
                    })
                    .clicked()
                {
                    self.resume();
                }
            }
        }
        match following_ui(
            ui,
            preferences,
            &self.follow_names,
            &mut self.following_date,
        ) {
            FollowingAction::None => {}
            FollowingAction::Edited(result) => {
                self.frame_mut().follow_error = result.err().unwrap_or_default();
            }
            FollowingAction::Open { input, title } => {
                self.open_following(input, title);
                return false;
            }
        }
        ui.checkbox(&mut self.animate_reports, "Animate reported changes in this session")
            .on_hover_text("Off by default. This desktop view does not receive a system reduced-motion signal. Animation also stays off when the application animation duration is zero.");
        let animate_reports = self.animate_reports;
        let value = self.frame().latest.clone();
        if !value.is_null() {
            if !value["competition"].is_null() {
                ui.heading(text(&value["competition"], "name"));
            }
            if !value["event"].is_null() {
                ui.heading(text(&value["event"], "name"));
                ui.label(status(&value["event"]["status"]));
            }
            if !value["contest"].is_null() {
                let contest = &value["contest"];
                if !text(contest, "name").is_empty() {
                    ui.heading(text(contest, "name"));
                }
                ui.label(status(&contest["status"]));
                if !text(&contest["grouping"], "name").is_empty() {
                    ui.label(text(&contest["grouping"], "name"));
                }
                if !text(contest, "round").is_empty() {
                    ui.label(text(contest, "round"));
                }
                if contest["kind"] == "leaderboard" {
                    ui.small("Provider display order. Positions are shown only when reported in participant statistics.");
                }
                show_state(ui, &contest["state"], &contest["participants"]);
                let visual_input = self.frame().input.clone();
                let saved = self.frame().stale || self.paused || !self.foreground;
                show_visual(
                    ui,
                    &visual_input,
                    &value,
                    saved,
                    &mut self.frame_mut().base_motion,
                    animate_reports,
                );
            }
            match text(&value, "availability") {
                "unsupported" => {
                    ui.label("The provider returned an unsupported event format. This does not mean no events are taking place.");
                }
                "partial" => {
                    ui.label(
                        "Some records lack a usable identity. Identifiable results appear below.",
                    );
                }
                _ => {}
            }
            if self.frame().stale || self.paused || !self.foreground {
                ui.label("Saved results. Resume or refresh to check the current response.");
            }
        }
        let errors: Vec<_> = self
            .frame()
            .errors
            .iter()
            .map(|(at, error)| (*at, error.clone()))
            .collect();
        for (start, error) in errors {
            ui.label(&error);
            if ui
                .add_enabled(
                    self.frame().refresh.is_none(),
                    egui::Button::new(if error.starts_with("Five empty") {
                        "Continue provider pages"
                    } else {
                        "Retry this page"
                    }),
                )
                .clicked()
            {
                self.paused = false;
                self.request_page(&ctx, start, 0);
            }
        }
        let total = self.frame().window.total.unwrap_or(PAGE);
        let mut selected = None;
        let mut visible = Vec::new();
        let mut missing = None;
        let row_height = ui.text_style_height(&egui::TextStyle::Body) * 6.0 + 16.0;
        let scroll = self.frame().scroll;
        let output = egui::ScrollArea::vertical()
            .id_salt(("sports-discovery", self.frames.len()))
            .vertical_scroll_offset(scroll)
            .max_height(440.0)
            .show_rows(ui, row_height, total, |ui, range| {
                self.frame_mut().window.desired = range.start;
                for index in range {
                    if let Some(row) = self.frame().window.row(index).cloned() {
                        let mut display = row.clone();
                        if let Some(metadata) = self.names.get(text(&row, "id")) {
                            display["name"] = metadata["name"].clone();
                            display["nameStatus"] = metadata["nameStatus"].clone();
                        }
                        let label = row_label(&display, text(&display, "name"));
                        ui.push_id(text(&row, "id"), |ui| {
                            if ui
                                .add_sized(
                                    [ui.available_width(), row_height],
                                    egui::Button::new(label),
                                )
                                .clicked()
                            {
                                selected = Some(row.clone());
                            }
                        });
                        visible.push(row);
                    } else {
                        if missing.is_none() {
                            missing = self.frame().window.missing(index);
                        }
                        ui.add_sized(
                            [ui.available_width(), row_height],
                            egui::Label::new("Loading this sports page…"),
                        );
                    }
                }
            });
        self.frame_mut().scroll = output.state.offset.y;
        if let Some(row) = selected {
            self.select(&row);
            return false;
        }
        if !self.paused && self.foreground {
            if let Some(start) = missing.filter(|at| !self.frame().errors.contains_key(at)) {
                self.request_page(&ctx, start, 0);
            }
            self.hydrate(&ctx, &visible);
        }
        if total == 0 && self.frame().errors.is_empty() && value["availability"] != "unsupported" {
            ui.label("No results reported for this selection.");
        }
        if let Some(selected) = self.frame().participant.clone() {
            let row = self
                .frame()
                .window
                .pages
                .values()
                .flatten()
                .find(|row| text(row, "id") == selected)
                .cloned();
            if let Some(row) = row {
                let competition = text(&self.frame().input, "competitionId").to_owned();
                if let Some(result) = show_participant(ui, &row, &competition, preferences) {
                    self.frame_mut().follow_error = result.err().unwrap_or_default();
                }
            } else {
                ui.label("Return to this participant's page for current details.");
            }
            if ui.button("Close participant details").clicked() {
                self.frame_mut().participant = None;
            }
        }
        if !self.frame().follow_error.is_empty() {
            ui.label(&self.frame().follow_error);
        }
        let loading = self.has_detail();
        match summary_ui(ui, self.frame_mut(), loading, animate_reports) {
            SummaryAction::Load => self.request_detail(&ctx),
            SummaryAction::Cancel => self.cancel_details(),
            SummaryAction::None => {}
        }
        show_coverage(ui, &value);
        if !value.is_null() {
            ui.small(format!("ESPN · updated {}", text(&value, "fetchedAt")));
        }
        let live = value["event"]["status"]["state"] == "in"
            || value["contest"]["status"]["state"] == "in"
            || self.frame().input["date"] == today();
        let next = self.scheduled_read(Instant::now());
        self.run_next(&ctx, next);
        if live || !self.pending.is_empty() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        false
    }
}
fn row_label(row: &Value, name: &str) -> String {
    let mut lines = vec![name.to_owned()];
    let kind = match text(row, "kind") {
        "teamMatch" => "Team match",
        "athleteMatch" => "Athlete match",
        "leaderboard" => "Leaderboard",
        "tournament" => "Tournament or multiple sessions",
        "unsupported" => "Unsupported format",
        "team" => "Team",
        "athlete" => "Athlete",
        "roster" => "Roster",
        _ => "",
    };
    if !kind.is_empty() {
        lines.push(kind.into());
    }
    if row["nameStatus"] == "providerKey" {
        lines.push("Provider key; publisher name is not loaded".into());
    }
    if !row["status"].is_null() {
        lines.push(status(&row["status"]));
    }
    if !row["score"].is_null() {
        lines.push(format!("Score: {}", text(row, "score")));
    }
    if let Some(p) = row["participants"].as_array() {
        if !p.is_empty() {
            lines.push(
                p.iter()
                    .map(|v| format!("{} {}", text(v, "name"), text(v, "score")))
                    .collect::<Vec<_>>()
                    .join(" · "),
            );
        }
    }
    lines.join("\n")
}
fn show_segments(ui: &mut egui::Ui, segments: &Value, depth: usize) {
    if depth > 2 {
        return;
    }
    for value in segments.as_array().into_iter().flatten().take(100) {
        let label = if !text(value, "label").is_empty() {
            text(value, "label").to_owned()
        } else if let Some(period) = value["period"].as_u64() {
            format!("Period {period}")
        } else {
            "Reported score".into()
        };
        ui.label(format!(
            "{label}: {}{}",
            text(value, "value"),
            value["tiebreak"]
                .as_str()
                .map(|v| format!(" · Tiebreak {v}"))
                .unwrap_or_default()
        ));
        if value["children"].as_array().is_some_and(|v| !v.is_empty()) {
            ui.indent((depth, label), |ui| {
                show_segments(ui, &value["children"], depth + 1)
            });
        }
    }
}

fn participant_target(competition: &str, row: &Value) -> Option<FollowTarget> {
    let target = FollowTarget {
        competition_id: competition.into(),
        participant_kind: text(row, "kind").into(),
        participant_id: text(row, "id").into(),
    };
    target.valid().then_some(target)
}
fn roster_member_target(competition: &str, row: &Value, member_id: &str) -> Option<FollowTarget> {
    if row["kind"] != "roster"
        || !row["members"]
            .as_array()?
            .iter()
            .any(|member| text(member, "id") == member_id && id(&member["id"]))
    {
        return None;
    }
    let target = FollowTarget {
        competition_id: competition.into(),
        participant_kind: "athlete".into(),
        participant_id: member_id.into(),
    };
    target.valid().then_some(target)
}
fn follow_control(
    ui: &mut egui::Ui,
    prefs: &mut Preferences,
    target: &FollowTarget,
    name: &str,
) -> Option<Result<()>> {
    let following = prefs.sports_followed(target);
    let clicked = ui
        .push_id(
            (
                &target.competition_id,
                &target.participant_kind,
                &target.participant_id,
                "follow",
            ),
            |ui| {
                ui.button(format!(
                    "{} {name}",
                    if following { "Unfollow" } else { "Follow" }
                ))
                .clicked()
            },
        )
        .inner;
    clicked.then(|| prefs.save_sports_followed(target, !following))
}
#[derive(Clone)]
struct ObservedFollowName {
    name: String,
    competition: String,
}
fn target_key(target: &FollowTarget) -> String {
    format!(
        "{}|{}|{}",
        target.competition_id, target.participant_kind, target.participant_id
    )
}
fn remember_follow_names(cache: &mut BTreeMap<String, ObservedFollowName>, value: &Value) {
    let competition_id = text(&value["competition"], "id");
    if CompetitionKey::parse(competition_id).is_err() {
        return;
    }
    let competition = if value["competition"]["nameStatus"] == "publisherName"
        && bounded(&value["competition"]["name"], 256, true)
    {
        text(&value["competition"], "name")
    } else {
        competition_id
    };
    for row in value["contest"]["participants"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let mut remember = |target: FollowTarget, name: &Value| {
            if bounded(name, 256, true) {
                cache.insert(
                    target_key(&target),
                    ObservedFollowName {
                        name: name.as_str().unwrap_or_default().to_owned(),
                        competition: competition.to_owned(),
                    },
                );
            }
        };
        if let Some(target) = participant_target(competition_id, row) {
            remember(target, &row["name"]);
        }
        for member in row["members"].as_array().into_iter().flatten() {
            if let Some(target) = roster_member_target(competition_id, row, text(member, "id")) {
                remember(target, &member["name"]);
            }
        }
    }
    while cache.len() > 256 {
        cache.pop_first();
    }
}
fn following_request(target: &FollowTarget, date: &str) -> Result<Value> {
    if !target.valid() {
        return Err("This followed participant is invalid.".into());
    }
    let input = json!({"operation":"publicSportsCompetition","competitionId":target.competition_id,"date":date});
    bluefin_catalog::sports::prepare(&input)?;
    Ok(input)
}
enum FollowingAction {
    None,
    Edited(Result<()>),
    Open { input: Value, title: String },
}

fn following_ui(
    ui: &mut egui::Ui,
    prefs: &mut Preferences,
    names: &BTreeMap<String, ObservedFollowName>,
    date: &mut String,
) -> FollowingAction {
    let targets = match prefs.sports_targets() {
        Ok(targets) => targets,
        Err(error) => {
            ui.label(error);
            return FollowingAction::None;
        }
    };
    let mut action = FollowingAction::None;
    ui.collapsing(
        format!("Following on this device ({})", targets.len()),
        |ui| {
            ui.small("These participant selections stay on this device.");
            if targets.is_empty() {
                ui.label("Open a participant to follow a team, athlete, or roster.");
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Date (UTC)");
                    ui.add(
                        egui::TextEdit::singleline(date)
                            .char_limit(10)
                            .desired_width(130.0),
                    );
                    if ui.button("Today").clicked() {
                        *date = today();
                    }
                });
            }
            let row_height = ui.text_style_height(&egui::TextStyle::Body) * 5.0 + 24.0;
            egui::ScrollArea::vertical()
                .id_salt("discovery-following")
                .max_height(260.0)
                .show_rows(ui, row_height, targets.len(), |ui, range| {
                    for index in range {
                        let target = &targets[index];
                        let observed = names.get(&target_key(target));
                        let title = observed
                            .map(|row| row.competition.clone())
                            .unwrap_or_else(|| target.competition_id.clone());
                        let label = observed.map(|row| row.name.clone()).unwrap_or_else(|| {
                            format!("{} · {}", target.participant_kind, target.participant_id)
                        });
                        ui.push_id(target_key(target), |ui| {
                            ui.add(egui::Label::new(&title).truncate())
                                .on_hover_text(&title);
                            ui.add(egui::Label::new(&label).truncate())
                                .on_hover_text(&label);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button("Open competition").clicked() {
                                    action = match following_request(target, date) {
                                        Ok(input) => FollowingAction::Open {
                                            input,
                                            title: title.clone(),
                                        },
                                        Err(error) => FollowingAction::Edited(Err(error)),
                                    };
                                }
                                if ui.button("Unfollow").clicked() {
                                    action = FollowingAction::Edited(
                                        prefs.save_sports_followed(target, false),
                                    );
                                }
                            });
                        });
                    }
                });
        },
    );
    action
}

fn show_participant(
    ui: &mut egui::Ui,
    row: &Value,
    competition: &str,
    prefs: &mut Preferences,
) -> Option<Result<()>> {
    ui.separator();
    ui.heading(text(row, "name"));
    let mut action = participant_target(competition, row)
        .and_then(|target| follow_control(ui, prefs, &target, text(row, "name")));
    if !row["score"].is_null() {
        ui.label(format!("Score: {}", text(row, "score")));
    }
    if !text(row, "side").is_empty() {
        ui.label(text(row, "side"));
    }
    if row["winner"] == true {
        ui.strong("Winner");
    }
    for member in row["members"].as_array().into_iter().flatten() {
        ui.label(text(member, "name"));
        if let Some(target) = roster_member_target(competition, row, text(member, "id")) {
            if let Some(result) = follow_control(ui, prefs, &target, text(member, "name")) {
                action = Some(result);
            }
        }
    }
    for metric in row["metrics"].as_array().into_iter().flatten() {
        ui.horizontal_wrapped(|ui| {
            ui.strong(text(metric, "label"));
            ui.label(text(metric, "value"));
        });
    }
    show_segments(ui, &row["segments"], 0);
    if row["metrics"].as_array().is_none_or(Vec::is_empty)
        && row["segments"].as_array().is_none_or(Vec::is_empty)
    {
        ui.label("Detailed participant statistics have not been reported.");
    }
    action
}

#[derive(Default)]
struct ReportedMotion {
    scope: String,
    observed: String,
    target: Option<GameVisual>,
    previous: Option<GameVisual>,
    started: f64,
}
#[derive(Debug, PartialEq)]
struct VisualSample {
    ball: Option<f32>,
    first_down: Option<f32>,
    bases: [f32; 3],
    active: bool,
}
impl ReportedMotion {
    fn sample(
        &mut self,
        scope: String,
        observed: &str,
        visual: &GameVisual,
        enabled: bool,
        now: f64,
        duration: f32,
    ) -> VisualSample {
        let mut sample = VisualSample {
            ball: None,
            first_down: None,
            bases: [0.0; 3],
            active: false,
        };
        if let GameVisual::Football {
            yards_to_endzone,
            first_down,
            ..
        } = visual
        {
            sample.ball = Some(f32::from(*yards_to_endzone));
            sample.first_down = first_down.map(f32::from);
        }
        let same = self.scope == scope;
        let allowed = enabled && same && now.is_finite() && duration.is_finite() && duration > 0.0;
        if !allowed {
            self.previous = None;
        } else if self.target.as_ref() != Some(visual) {
            self.previous = (observed >= self.observed.as_str())
                .then(|| self.target.clone())
                .flatten();
            self.started = now;
        }
        self.scope = scope;
        self.observed = observed.to_owned();
        self.target = Some(visual.clone());
        let progress = if allowed {
            ((now - self.started) / f64::from(duration)).clamp(0.0, 1.0) as f32
        } else {
            1.0
        };
        let mix = |from: u8, to: u8| f32::from(from) + (f32::from(to) - f32::from(from)) * progress;
        if let Some(previous) = &self.previous {
            match (previous, visual) {
                (
                    GameVisual::Football {
                        yards_to_endzone: old,
                        first_down: old_line,
                        ..
                    },
                    GameVisual::Football {
                        yards_to_endzone: new,
                        first_down: new_line,
                        ..
                    },
                ) => {
                    if old != new {
                        sample.ball = Some(mix(*old, *new));
                        sample.active = progress < 1.0;
                    }
                    if let (Some(old), Some(new)) = (old_line, new_line) {
                        if old != new {
                            sample.first_down = Some(mix(*old, *new));
                            sample.active |= progress < 1.0;
                        }
                    }
                }
                (
                    GameVisual::Baseball { bases: old, .. },
                    GameVisual::Baseball { bases: new, .. },
                ) => {
                    for index in 0..3 {
                        if old[index] != new[index] {
                            sample.bases[index] = 1.0 - progress;
                            sample.active |= progress < 1.0;
                        }
                    }
                }
                _ => {}
            }
        }
        if !sample.active {
            self.previous = None;
        }
        sample
    }
}

#[derive(Clone, Debug, PartialEq)]
enum GameVisual {
    Football {
        yards_to_endzone: u8,
        first_down: Option<u8>,
        description: Option<String>,
    },
    Baseball {
        bases: [Option<bool>; 3],
        balls: Option<u8>,
        strikes: Option<u8>,
        outs: Option<u8>,
        inning: Option<u8>,
        half: Option<String>,
    },
}
fn visual_count(value: &Value, minimum: u8, maximum: u8) -> Result<Option<u8>> {
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_u64()
        .filter(|n| (u64::from(minimum)..=u64::from(maximum)).contains(n))
        .map(|n| Some(n as u8))
        .ok_or_else(|| "Invalid reported visual count.".into())
}
fn visual_base(value: &Value) -> Result<Option<bool>> {
    if value.is_null() {
        Ok(None)
    } else {
        value
            .as_bool()
            .map(Some)
            .ok_or_else(|| "Invalid reported base occupancy.".into())
    }
}
fn game_visual(input: &Value, value: &Value) -> Result<Option<GameVisual>> {
    if input["operation"] != "publicSportsContest" {
        return Ok(None);
    }
    let contest = &value["contest"];
    if value["competition"]["id"] != input["competitionId"]
        || value["event"]["id"] != input["eventId"]
        || value["identity"]["providerId"] != "espn"
        || contest["id"] != input["contestId"]
        || ["competitionId", "eventId", "contestId", "participantIds"]
            .iter()
            .any(|key| value["identity"][*key] != input[*key])
    {
        return Err("The reported visual belongs to another contest.".into());
    }
    if contest["status"]["state"] != "in" {
        return Ok(None);
    }
    let key = CompetitionKey::parse(text(input, "competitionId"))?;
    match key.sport.as_str() {
        "football" => {
            let field = if contest["football"].is_null() {
                &contest["state"]
            } else {
                &contest["football"]
            };
            let Some(position) = visual_count(&field["yardsToEndzone"], 0, 100)? else {
                return Ok(None);
            };
            let possession = field["possessionTeamId"]
                .as_str()
                .or_else(|| field["possessionParticipantId"].as_str());
            if possession.is_some_and(|id| {
                !contest["participants"]
                    .as_array()
                    .is_some_and(|rows| rows.iter().any(|row| text(row, "id") == id))
            }) {
                return Err("The reported visual possession changed.".into());
            }
            let first_down = if field["firstDown"].is_null() {
                None
            } else {
                let gain = visual_count(&field["firstDown"]["yardsToGain"], 1, position)?
                    .ok_or("Missing reported first-down gain.")?;
                let line = visual_count(&field["firstDown"]["yardsToEndzone"], 0, 100)?
                    .ok_or("Missing reported first-down line.")?;
                if position.checked_sub(gain) != Some(line) {
                    return Err("The first-down line differs from the reported gain.".into());
                }
                Some(line)
            };
            let description = if field["downAndDistance"].is_null() {
                None
            } else {
                if !bounded(&field["downAndDistance"], 256, true) {
                    return Err("Invalid reported down and distance.".into());
                }
                Some(text(field, "downAndDistance").to_owned())
            };
            Ok(Some(GameVisual::Football {
                yards_to_endzone: position,
                first_down,
                description,
            }))
        }
        "baseball" => {
            let report = &contest["reportedState"];
            let state = if report["baseball"].is_null() {
                &contest["state"]
            } else {
                let latest = contest["plays"]
                    .as_array()
                    .and_then(|plays| plays.last())
                    .ok_or("Missing current baseball play.")?;
                if report["sport"] != "baseball"
                    || report["phase"] != "in"
                    || &contest["latestPlay"] != latest
                    || !report["latestPlay"].is_null() && &report["latestPlay"] != latest
                    || report["baseball"]["playId"] != latest["id"]
                {
                    return Err("The reported visual belongs to another baseball play.".into());
                }
                &report["baseball"]
            };
            let half = if state["half"].is_null() {
                None
            } else {
                let half = text(state, "half");
                if !["top", "bottom"].contains(&half) {
                    return Err("Invalid reported inning half.".into());
                }
                Some(half.to_owned())
            };
            Ok(Some(GameVisual::Baseball {
                bases: [
                    visual_base(&state["onFirst"])?,
                    visual_base(&state["onSecond"])?,
                    visual_base(&state["onThird"])?,
                ],
                balls: visual_count(&state["balls"], 0, 4)?,
                strikes: visual_count(&state["strikes"], 0, 3)?,
                outs: visual_count(&state["outs"], 0, 3)?,
                inning: visual_count(&state["inning"], 1, 50)?,
                half,
            }))
        }
        _ => Ok(None),
    }
}
fn show_visual(
    ui: &mut egui::Ui,
    input: &Value,
    value: &Value,
    saved: bool,
    motion: &mut ReportedMotion,
    enabled: bool,
) {
    let visual = match game_visual(input, value) {
        Ok(Some(value)) => value,
        Ok(None) => {
            *motion = ReportedMotion::default();
            return;
        }
        Err(error) => {
            *motion = ReportedMotion::default();
            ui.label(error);
            return;
        }
    };
    let sample = motion.sample(
        serde_json::to_string(input).unwrap_or_default(),
        text(value, "fetchedAt"),
        &visual,
        enabled && !saved,
        ui.input(|input| input.time),
        ui.style().animation_time.min(0.25),
    );
    if sample.active {
        ui.ctx().request_repaint();
    }
    ui.small(if saved {
        "Saved reported field state"
    } else {
        "Reported field state"
    });
    let width = ui.available_width().max(0.0);
    let ink = ui.visuals().text_color();
    let accent = ui.visuals().selection.bg_fill;
    let background = ui.visuals().window_fill();
    match visual {
        GameVisual::Football {
            yards_to_endzone,
            first_down,
            description,
        } => {
            if let Some(description) = description {
                ui.label(description);
            }
            ui.label(format!(
                "Ball: {yards_to_endzone} yards to the opponent's end zone"
            ));
            if let Some(line) = first_down {
                ui.label(format!("First-down line: {line} yards to the end zone"));
            }
            if width < 96.0 {
                return;
            }
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 88.0), egui::Sense::hover());
            let field = egui::Rect::from_min_max(
                rect.min + egui::vec2(8.0, 10.0),
                rect.max - egui::vec2(8.0, 24.0),
            );
            let painter = ui.painter();
            painter.rect_filled(field, 4.0, background);
            for yard in (0_u16..=100).step_by(10) {
                let x = field.left() + field.width() * (1.0 - yard as f32 / 100.0);
                painter.line_segment(
                    [egui::pos2(x, field.top()), egui::pos2(x, field.bottom())],
                    egui::Stroke::new(1.0_f32, ink),
                );
            }
            if let Some(line) = first_down {
                let x = field.left()
                    + field.width() * (1.0 - sample.first_down.unwrap_or(f32::from(line)) / 100.0);
                painter.line_segment(
                    [egui::pos2(x, field.top()), egui::pos2(x, field.bottom())],
                    egui::Stroke::new(4.0_f32, accent),
                );
            }
            let x = field.left()
                + field.width()
                    * (1.0 - sample.ball.unwrap_or(f32::from(yards_to_endzone)) / 100.0);
            painter.circle_filled(egui::pos2(x, field.center().y), 7.0, accent);
            painter.circle_stroke(
                egui::pos2(x, field.center().y),
                7.0,
                egui::Stroke::new(2.0_f32, ink),
            );
            painter.text(
                egui::pos2(field.left(), field.bottom() + 6.0),
                egui::Align2::LEFT_TOP,
                "100",
                egui::FontId::proportional(12.0),
                ink,
            );
            painter.text(
                egui::pos2(field.right(), field.bottom() + 6.0),
                egui::Align2::RIGHT_TOP,
                "0",
                egui::FontId::proportional(12.0),
                ink,
            );
        }
        GameVisual::Baseball {
            bases,
            balls,
            strikes,
            outs,
            inning,
            half,
        } => {
            let counts = [("Balls", balls), ("Strikes", strikes), ("Outs", outs)]
                .into_iter()
                .map(|(label, n)| {
                    format!(
                        "{label}: {}",
                        n.map(|n| n.to_string())
                            .unwrap_or_else(|| "Not reported".into())
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ");
            ui.label(counts);
            if let Some(inning) = inning {
                ui.label(format!(
                    "Inning {inning}{}",
                    half.map(|half| format!(" · {half}")).unwrap_or_default()
                ));
            }
            let labels = ["First", "Second", "Third"]
                .into_iter()
                .zip(bases)
                .map(|(label, value)| {
                    format!(
                        "{label}: {}",
                        match value {
                            Some(true) => "Occupied",
                            Some(false) => "Empty",
                            None => "Not reported",
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ");
            ui.label(labels);
            if width < 96.0 {
                return;
            }
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 130.0), egui::Sense::hover());
            let center = rect.center();
            let radius = (width / 3.0).min(45.0);
            let home = center + egui::vec2(0.0, radius);
            let points = [
                center + egui::vec2(radius, 0.0),
                center - egui::vec2(0.0, radius),
                center - egui::vec2(radius, 0.0),
            ];
            let painter = ui.painter();
            for pair in [
                [home, points[0]],
                [points[0], points[1]],
                [points[1], points[2]],
                [points[2], home],
            ] {
                painter.line_segment(pair, egui::Stroke::new(1.0_f32, ink));
            }
            for (index, (point, occupied)) in points.into_iter().zip(bases).enumerate() {
                let corners = vec![
                    point - egui::vec2(0.0, 10.0),
                    point + egui::vec2(10.0, 0.0),
                    point + egui::vec2(0.0, 10.0),
                    point - egui::vec2(10.0, 0.0),
                ];
                painter.add(egui::Shape::convex_polygon(
                    corners,
                    if occupied == Some(true) {
                        accent
                    } else {
                        background
                    },
                    egui::Stroke::new(2.0 + sample.bases[index] * 2.0, ink),
                ));
                if occupied.is_none() {
                    painter.text(
                        point,
                        egui::Align2::CENTER_CENTER,
                        "?",
                        egui::FontId::proportional(14.0),
                        ink,
                    );
                }
            }
        }
    }
}

fn show_state(ui: &mut egui::Ui, state: &Value, participants: &Value) {
    let participant = |id: &str| {
        participants
            .as_array()
            .and_then(|v| v.iter().find(|p| text(p, "id") == id))
            .map(|p| text(p, "name"))
            .unwrap_or(id)
            .to_owned()
    };
    if let Some(id) = state["possessionParticipantId"]
        .as_str()
        .or_else(|| state["possessionTeamId"].as_str())
    {
        ui.label(format!("Possession: {}", participant(id)));
    }
    if !text(state, "downAndDistance").is_empty() {
        ui.label(text(state, "downAndDistance"));
    }
    if let Some(n) = state["yardsToEndzone"].as_u64() {
        ui.label(format!("{n} yards to the end zone"));
    }
    for (key, label) in [
        ("balls", "Balls"),
        ("strikes", "Strikes"),
        ("outs", "Outs"),
        ("inning", "Inning"),
    ] {
        if let Some(n) = state[key].as_u64() {
            ui.label(format!("{label}: {n}"));
        }
    }
    if !text(state, "half").is_empty() {
        ui.label(text(state, "half"));
    }
    for (key, label) in [
        ("onFirst", "First base"),
        ("onSecond", "Second base"),
        ("onThird", "Third base"),
    ] {
        if let Some(occupied) = state[key].as_bool() {
            ui.label(format!(
                "{label}: {}",
                if occupied { "Occupied" } else { "Empty" }
            ));
        }
    }
}
fn show_coverage(ui: &mut egui::Ui, value: &Value) {
    let coverage = &value["coverage"];
    if coverage.is_null() {
        return;
    }
    ui.separator();
    ui.heading("Reported event coverage");
    ui.small("Parent-event listings do not establish session carriage, regional access, or subscription rights.");
    let offers = coverage["offers"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for offer in offers {
        ui.strong(format!(
            "{} · {}",
            text(offer, "broadcaster"),
            text(offer, "medium")
        ));
        ui.small(
            [
                text(offer, "market"),
                text(offer, "reportedCountry"),
                text(offer, "language"),
                "Access and territory unverified",
            ]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
        );
        ui.push_id(text(offer, "id"), |ui| {
            ui.hyperlink_to("Open provider listing", text(offer, "sourceUrl"));
        });
    }
    if offers.is_empty() {
        ui.label("No broadcast listings were reported.");
    }
    ui.small(format!("Observed {}", text(coverage, "observedAt")));
}
fn play_label(play: &Value, participants: &[Value]) -> String {
    let mut parts = Vec::new();
    if let Some(period) = play["period"].as_u64() {
        parts.push(format!("Period {period}"));
    }
    if !text(play, "clock").is_empty() {
        parts.push(text(play, "clock").to_owned());
    }
    if play["scoring"] == true {
        parts.push("Scoring play".into());
    }
    if let Some(team) = participants.iter().find(|p| p["id"] == play["teamId"]) {
        parts.push(text(team, "name").to_owned());
    }
    if participants.len() == 2 && (!play["homeScore"].is_null() || !play["awayScore"].is_null()) {
        parts.push(format!(
            "{} {} · {} {}",
            text(&participants[0], "name"),
            play["homeScore"].as_str().unwrap_or("Not reported"),
            text(&participants[1], "name"),
            play["awayScore"].as_str().unwrap_or("Not reported")
        ));
    }
    format!("{}\n{}", parts.join(" · "), text(play, "text"))
}
enum SummaryAction {
    None,
    Load,
    Cancel,
}
fn summary_ui(
    ui: &mut egui::Ui,
    frame: &mut Frame,
    loading: bool,
    animate_reports: bool,
) -> SummaryAction {
    let caps = &frame.latest["contest"]["detailCapabilities"];
    if caps.is_null() {
        return SummaryAction::None;
    }
    if caps["summary"] != true {
        if caps["plays"] == "unsupported" {
            ui.label("This contest format has no detailed play adapter. Reported participant results remain available.");
        }
        return SummaryAction::None;
    }
    ui.separator();
    ui.heading("Game details");
    let mut action = SummaryAction::None;
    if loading {
        if ui.button("Cancel details").clicked() {
            action = SummaryAction::Cancel;
        }
    } else if ui
        .button(if !frame.detail.is_null() {
            "Refresh details"
        } else if !frame.detail_error.is_empty() {
            "Retry details"
        } else {
            "Load details"
        })
        .clicked()
    {
        action = SummaryAction::Load;
    }
    if !frame.detail_error.is_empty() {
        ui.label(&frame.detail_error);
        ui.small("Current contest results remain above.");
    }
    if frame.detail.is_null() {
        return action;
    }
    let game = &frame.detail["contest"];
    ui.small(format!(
        "{}summary · {}",
        if frame.detail_stale { "Saved " } else { "" },
        text(&frame.detail, "fetchedAt")
    ));
    show_state(ui, &game["reportedState"], &game["participants"]);
    show_state(
        ui,
        &game["reportedState"]["baseball"],
        &game["participants"],
    );
    show_state(ui, &game["football"], &game["participants"]);
    let mut detail_input = frame.input.clone();
    detail_input["detail"] = true.into();
    show_visual(
        ui,
        &detail_input,
        &frame.detail,
        frame.detail_stale,
        &mut frame.detail_motion,
        animate_reports,
    );
    if let Some(gain) = game["football"]["firstDown"]["yardsToGain"].as_u64() {
        ui.label(format!(
            "First down: {gain} yards to gain · {} yards to end zone",
            game["football"]["firstDown"]["yardsToEndzone"]
        ));
    }
    let participants = game["participants"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if participants.len() == 2 {
        ui.heading("Statistics");
        for stat in game["stats"].as_array().into_iter().flatten().chain(
            game["reportedState"]["metrics"]
                .as_array()
                .into_iter()
                .flatten(),
        ) {
            ui.horizontal_wrapped(|ui| {
                ui.strong(text(stat, "label"));
                ui.label(format!(
                    "{}: {} · {}: {}",
                    text(&participants[0], "name"),
                    stat["home"].as_str().unwrap_or("Not reported"),
                    text(&participants[1], "name"),
                    stat["away"].as_str().unwrap_or("Not reported")
                ));
            });
        }
        if game["stats"].as_array().is_none_or(Vec::is_empty) {
            ui.label("Paired statistics have not been reported.");
        }
    }
    if !game["latestPlay"].is_null() {
        ui.heading("Latest play");
        ui.label(text(&game["latestPlay"], "text"));
    }
    let drives = game["drives"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if !drives.is_empty() {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!frame.scoring_drives, "All drives")
                .clicked()
            {
                frame.scoring_drives = false;
                frame.drive = None;
            }
            if ui
                .selectable_label(frame.scoring_drives, "Scoring drives")
                .clicked()
            {
                frame.scoring_drives = true;
                frame.drive = None;
            }
        });
        for drive in drives
            .iter()
            .filter(|d| !frame.scoring_drives || d["scoring"] == true)
        {
            ui.push_id(text(drive, "id"), |ui| {
                if ui
                    .button(format!(
                        "{} {}",
                        text(drive, "description"),
                        text(drive, "result")
                    ))
                    .clicked()
                {
                    frame.drive = Some(text(drive, "id").into());
                }
            });
        }
    }
    let selected_drives: Vec<_> = drives
        .iter()
        .filter(|d| {
            frame
                .drive
                .as_ref()
                .map(|id| text(d, "id") == id)
                .unwrap_or(!frame.scoring_drives || d["scoring"] == true)
        })
        .collect();
    let restrict = frame.drive.is_some() || frame.scoring_drives && !drives.is_empty();
    let ids: BTreeSet<_> = selected_drives
        .iter()
        .flat_map(|d| d["playIds"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    let plays: Vec<_> = game["plays"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| !restrict || ids.contains(text(p, "id")))
        .collect();
    ui.heading("Play by play");
    if plays.is_empty() {
        ui.label("No reported plays match this selection.");
    }
    egui::ScrollArea::vertical()
        .id_salt("discovery-plays")
        .max_height(340.0)
        .show_rows(ui, 72.0, plays.len(), |ui, range| {
            for index in range {
                let play = plays[index];
                ui.push_id(text(play, "id"), |ui| {
                    if ui
                        .add_sized(
                            [ui.available_width(), 72.0],
                            egui::Button::new(play_label(play, participants)),
                        )
                        .clicked()
                    {
                        frame.play = Some(text(play, "id").into());
                    }
                });
            }
        });
    if let Some(selected) = frame.play.as_deref() {
        if let Some(play) = plays.iter().find(|p| text(p, "id") == selected) {
            ui.heading("Selected play");
            ui.label(text(play, "text"));
            if ui.button("Close selected play").clicked() {
                frame.play = None;
            }
        }
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    fn selection() -> Value {
        json!({"operation":"publicSportsContest","competitionId":"espn:football:nfl","date":"2026-11-30","eventId":"401","contestId":"401","participantIds":["1","2"]})
    }
    fn participant(id: &str) -> Value {
        json!({"id":id,"kind":"team","name":format!("Team {id}"),"side":if id=="1"{"home"}else{"away"},"members":[],"metrics":[],"segments":[]})
    }
    fn normalized(input: &Value) -> Value {
        let detailed = input["detail"] == true;
        let play = json!({"id":"9001","text":"Provider scoring play","period":2,"clock":"08:42","homeScore":"7","awayScore":"3","scoring":true,"teamId":"1"});
        let sport = text(input, "competitionId")
            .split(':')
            .nth(1)
            .unwrap_or("football");
        json!({"schema":1,"provider":"ESPN","stale":false,"availability":"ready","fetchedAt":"2026-11-30T12:00:00Z",
        "sourceUrl":bluefin_catalog::sports::prepare(input).unwrap()["url"],"dataAuthorization":"operatorEvidenceRequired",
        "competition":{"id":input["competitionId"]},"date":input["date"],
        "event":{"id":input["eventId"],"name":"Selected event","sourceUrl":"https://www.espn.com/nfl/game/_/gameId/401"},
        "identity":{"providerId":"espn","competitionId":input["competitionId"],"eventId":input["eventId"],"contestId":input["contestId"],"participantIds":input["participantIds"]},
        "nextCursor":null,
        "coverage":{"event":{"providerId":"espn","competitionId":input["competitionId"],"eventId":input["eventId"]},"scope":"event","playback":"sourceOnly","offers":[]},
        "contest":{"id":input["contestId"],"kind":"teamMatch","name":"Current match","status":{"state":"in"},"participantCount":2,
            "participants":[participant("1"),participant("2")],"state":{},
            "stats":if detailed{vec![json!({"name":"yards","label":"Total yards","home":"120","away":"93"})]}else{vec![]},
            "plays":if detailed{vec![play.clone()]}else{vec![]},
            "latestPlay":if detailed{play.clone()}else{Value::Null},
            "reportedState":if detailed{json!({"sport":sport,"phase":"in","possessionTeamId":"1","latestPlay":play,"metrics":[]})}else{Value::Null},
            "football":null,"drives":[],
            "detailCapabilities":{"summary":true,"source":if detailed{"summary"}else{"scoreboard"},"stats":if detailed{"available"}else{"notReported"},"plays":if detailed{"available"}else{"notReported"},"state":if detailed{"available"}else{"notReported"}}
        }})
    }
    fn rows(start: usize, count: usize, total: usize, next: Option<&str>) -> Page {
        Page {
            value: json!({"fetchedAt":"2026-11-30T12:00:00Z"}),
            rows: (start..start + count)
                .map(|n| json!({"id":format!("p{n}"),"name":format!("Participant {n}")}))
                .collect(),
            total,
            next: next.map(str::to_owned),
        }
    }
    #[test]
    fn exact_contest_and_ordered_participants_bind_the_native_response() {
        let input = selection();
        assert!(decode(&input, normalized(&input)).is_ok());
        for pointer in [
            "/event/id",
            "/contest/id",
            "/identity/competitionId",
            "/identity/eventId",
            "/identity/contestId",
        ] {
            let mut bad = normalized(&input);
            *bad.pointer_mut(pointer).unwrap() = json!("other");
            assert!(decode(&input, bad).is_err(), "{pointer}");
        }
        let mut bad = normalized(&input);
        bad["contest"]["participants"]
            .as_array_mut()
            .unwrap()
            .reverse();
        assert!(decode(&input, bad).is_err());
        let mut private = input.clone();
        private["token"] = "private".into();
        assert!(bluefin_catalog::sports::prepare(&private).is_err());
    }
    #[test]
    fn native_navigation_preserves_tournament_roster_pair_without_fabricating_a_team() {
        let mut view = Discovery::default();
        *view.frame_mut() = Frame::new(
            json!({"operation":"publicSportsEventContests","competitionId":"espn:tennis:atp","date":"2026-11-30","eventId":"tour-1"}),
            "Tournament".into(),
        );
        let row = json!({"id":"match-7","name":"Doubles","kind":"athleteMatch","participants":[{"id":"roster-a","kind":"roster"},{"id":"roster-b","kind":"roster"}]});
        view.select(&row);
        assert_eq!(
            view.frame().input,
            json!({"operation":"publicSportsContest","competitionId":"espn:tennis:atp","date":"2026-11-30","eventId":"tour-1","contestId":"match-7","participantIds":["roster-a","roster-b"]})
        );
        let input = view.frame().input.clone();
        assert!(bluefin_catalog::sports::prepare(&input).is_ok());
    }
    #[test]
    fn leaderboard_keeps_full_count_and_has_no_opponent_pair() {
        let input = json!({"operation":"publicSportsContest","competitionId":"espn:golf:pga","date":"2026-11-30","eventId":"tournament-3","contestId":"round-4"});
        let mut value = normalized(&input);
        value["contest"]["kind"] = "leaderboard".into();
        value["contest"]["participantCount"] = 147.into();
        value["contest"]["participants"]=(0..20).map(|n|json!({"id":format!("athlete-{n}"),"kind":"athlete","name":format!("Golfer {n}")})).collect::<Vec<_>>().into();
        value["contest"]["detailCapabilities"]["summary"] = false.into();
        value["contest"]["detailCapabilities"]["plays"] = "unsupported".into();
        value["nextCursor"] = "opaque".into();
        let decoded = decode(&input, value).unwrap();
        assert_eq!(decoded.total, 147);
        assert_eq!(decoded.rows.len(), 20);
        let mut view = Discovery::default();
        *view.frame_mut() = Frame::new(
            json!({"operation":"publicSportsEventContests","competitionId":"espn:golf:pga","date":"2026-11-30","eventId":"tournament-3"}),
            "Golf".into(),
        );
        view.select(&json!({"id":"round-4","kind":"leaderboard","name":"Final round"}));
        assert!(view.frame().input.get("participantIds").is_none());
    }
    #[test]
    fn four_native_pages_restore_earlier_positions_without_retaining_the_entire_field() {
        let mut window = Window::new();
        for start in (0..120).step_by(20) {
            window.desired = start;
            let cursor = window.cursors.get(&start).cloned().unwrap();
            let next = (start + 20 < 120).then(|| format!("cursor-{}", start + 20));
            window
                .accept(start, &cursor, &rows(start, 20, 120, next.as_deref()))
                .unwrap();
        }
        assert_eq!(window.pages.len(), 4);
        assert!(window.row(0).is_none());
        assert_eq!(window.missing(0), Some(0));
        window
            .accept(0, &None, &rows(0, 20, 120, Some("cursor-20")))
            .unwrap();
        assert_eq!(window.row(0).unwrap()["id"], "p0");
        assert_eq!(window.total, Some(120));
        assert_eq!(window.pages.len(), 4);
    }
    #[test]
    fn renewed_continuation_rehydrates_the_nearest_resident_predecessor() {
        let mut window = Window::new();
        window
            .accept(0, &None, &rows(0, 20, 60, Some("old-20")))
            .unwrap();
        window
            .accept(
                20,
                &Some("old-20".into()),
                &rows(20, 20, 60, Some("old-40")),
            )
            .unwrap();
        assert_eq!(
            window
                .accept(0, &None, &rows(0, 20, 60, Some("new-20")))
                .unwrap(),
            Some(20)
        );
        assert_eq!(window.row(20).unwrap()["id"], "p20");
        assert_eq!(window.missing(40), Some(20));
        window
            .accept(
                20,
                &Some("new-20".into()),
                &rows(20, 20, 60, Some("new-40")),
            )
            .unwrap();
        assert_eq!(window.missing(40), Some(40));
        window
            .accept(40, &Some("new-40".into()), &rows(40, 20, 60, None))
            .unwrap();
        assert_eq!(window.row(59).unwrap()["id"], "p59");
    }
    #[test]
    fn empty_page_progress_and_changed_identity_cannot_erase_verified_ranges() {
        let mut window = Window::new();
        window
            .accept(0, &None, &rows(0, 0, 1, Some("empty-1")))
            .unwrap();
        window
            .accept(0, &Some("empty-1".into()), &rows(0, 0, 1, Some("empty-2")))
            .unwrap();
        assert_eq!(window.cursors.get(&0), Some(&Some("empty-2".into())));
        window
            .accept(0, &Some("empty-2".into()), &rows(0, 1, 1, None))
            .unwrap();
        let mut changed = rows(0, 1, 1, None);
        changed.rows[0]["id"] = "substituted".into();
        assert!(window.accept(0, &None, &changed).is_err());
        assert_eq!(window.row(0).unwrap()["id"], "p0");
    }
    fn pending(view: &mut Discovery, id: u64, task: Task) {
        let (abort, _) = AbortHandle::new_pair();
        view.pending.insert(id, Pending { task, abort });
    }
    #[test]
    fn canceled_or_replaced_view_discards_late_native_page_completion() {
        let mut view = Discovery::default();
        let generation = view.generation;
        pending(
            &mut view,
            7,
            Task::Page {
                start: 0,
                cursor: None,
                empty: 0,
            },
        );
        view.suspend();
        view.tx
            .send(Completion {
                generation,
                id: 7,
                input: selection(),
                result: Ok(normalized(&selection())),
            })
            .unwrap();
        view.poll(&egui::Context::default());
        assert!(view.frame().latest.is_null());
        assert!(view.pending.is_empty());
        assert!(view.paused);
    }
    #[test]
    fn detail_failure_preserves_base_then_explicit_fresh_result_can_replace_only_summary() {
        let input = selection();
        let mut view = Discovery::default();
        *view.frame_mut() = Frame::new(input.clone(), "Selected game".into());
        view.frame_mut().latest = normalized(&input);
        let base = view.frame().latest.clone();
        pending(&mut view, 1, Task::Detail);
        view.tx
            .send(Completion {
                generation: view.generation,
                id: 1,
                input: input.clone(),
                result: Err("Summary unavailable".into()),
            })
            .unwrap();
        view.poll(&egui::Context::default());
        assert_eq!(view.frame().latest, base);
        assert!(view.frame().detail.is_null());
        assert!(!view.frame().detail_error.is_empty());
        let mut detail = input;
        detail["detail"] = true.into();
        pending(&mut view, 2, Task::Detail);
        view.tx
            .send(Completion {
                generation: view.generation,
                id: 2,
                input: detail.clone(),
                result: Ok(normalized(&detail)),
            })
            .unwrap();
        view.poll(&egui::Context::default());
        assert_eq!(view.frame().latest, base);
        assert_eq!(view.frame().detail["contest"]["plays"][0]["id"], "9001");
        assert!(view.frame().detail_error.is_empty());
    }
    #[test]
    fn native_summary_rejects_phase_latest_play_and_non_live_possession_substitution() {
        let mut input = selection();
        input["detail"] = true.into();
        let good = normalized(&input);
        assert!(decode(&input, good.clone()).is_ok());
        for pointer in [
            "/contest/reportedState/phase",
            "/contest/reportedState/latestPlay/text",
            "/contest/latestPlay/id",
            "/contest/plays/0/teamId",
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(pointer).unwrap() = "different".into();
            assert!(decode(&input, bad).is_err(), "{pointer}");
        }
        let mut bad = good;
        bad["contest"]["status"]["state"] = "post".into();
        bad["contest"]["reportedState"]["phase"] = "post".into();
        assert!(decode(&input, bad).is_err());
    }
    #[test]
    fn native_coverage_links_only_to_the_exact_parent_provider_listing() {
        let input = selection();
        let mut value = normalized(&input);
        value["coverage"]["offers"] = json!([{"id":"offer","broadcaster":"Reported radio","medium":"radio","territory":"unverified","carriage":"providerListing","entitlement":"unknown","playback":"sourceOnly","sourceUrl":value["event"]["sourceUrl"]}]);
        assert!(decode(&input, value.clone()).is_ok());
        value["coverage"]["offers"][0]["sourceUrl"] =
            "https://www.espn.com/nfl/game/_/gameId/402".into();
        assert!(decode(&input, value).is_err());
        assert!(!event_link(
            "https://www.espn.com/nfl/game/_/gameId/401?token=x",
            "espn:football:nfl",
            "401"
        ));
    }

    #[test]
    fn native_summary_keeps_optional_latest_state_and_full_normalized_stat_bounds() {
        let mut input = selection();
        input["detail"] = true.into();
        let mut value = normalized(&input);
        value["contest"]["reportedState"]
            .as_object_mut()
            .unwrap()
            .remove("latestPlay");
        value["contest"]["stats"] = json!([{"name":"n".repeat(256),"label":"l".repeat(512),"home":"h".repeat(512),"away":null}]);
        assert!(decode(&input, value.clone()).is_ok());
        value["contest"]["stats"][0]["label"] = "l".repeat(513).into();
        assert!(decode(&input, value).is_err());
    }
    #[test]
    fn native_first_down_and_drive_ownership_match_the_reported_play() {
        let mut input = selection();
        input["detail"] = true.into();
        let mut value = normalized(&input);
        value["contest"]["football"] = json!({"possessionTeamId":"1","yardsToEndzone":60,"downAndDistance":"2nd and 8","firstDown":{"yardsToGain":8,"yardsToEndzone":52}});
        value["contest"]["drives"] = json!([{"id":"1001","teamId":"1","description":"Reported drive","result":"Touchdown","playIds":["9001"]}]);
        assert!(decode(&input, value.clone()).is_ok());
        let mut wrong = value.clone();
        wrong["contest"]["football"]["firstDown"]["yardsToEndzone"] = 51.into();
        assert!(decode(&input, wrong).is_err());
        let mut repeated = value.clone();
        let mut second = repeated["contest"]["drives"][0].clone();
        second["id"] = "1002".into();
        repeated["contest"]["drives"]
            .as_array_mut()
            .unwrap()
            .push(second);
        assert!(decode(&input, repeated).is_err());
        value["contest"]["drives"][0]["playIds"] = json!(["9002"]);
        assert!(decode(&input, value).is_err());
    }
    #[test]
    fn native_follow_targets_offer_only_the_exact_participant_and_verified_roster_members() {
        let row = json!({"id":"pair-a","kind":"roster","name":"Reported pair","members":[{"id":"athlete-a","name":"First"},{"name":"Unnamed identity"}]});
        let roster = participant_target("espn:tennis:atp", &row).unwrap();
        assert_eq!(roster.participant_kind, "roster");
        assert_eq!(roster.participant_id, "pair-a");
        let member = roster_member_target("espn:tennis:atp", &row, "athlete-a").unwrap();
        assert_eq!(member.participant_kind, "athlete");
        assert!(roster_member_target("espn:tennis:atp", &row, "invented").is_none());
        assert!(roster_member_target("espn:tennis:atp", &row, "").is_none());
        assert!(participant_target("atp", &row).is_none());
        let mut prefs = Preferences::default();
        prefs.set_sports_followed(&roster, true).unwrap();
        prefs.set_sports_followed(&member, true).unwrap();
        prefs.set_sports_followed(&roster, false).unwrap();
        assert!(!prefs.sports_followed(&roster));
        assert!(prefs.sports_followed(&member));
    }
    #[test]
    fn native_nonlegacy_football_visual_retains_reported_position_and_line_to_gain() {
        let mut input = selection();
        input["competitionId"] = "espn:football:college-football".into();
        input["detail"] = true.into();
        let mut value = normalized(&input);
        value["contest"]["football"] = json!({"possessionTeamId":"1","yardsToEndzone":61,"downAndDistance":"2nd and 9","firstDown":{"yardsToGain":9,"yardsToEndzone":52}});
        assert_eq!(
            game_visual(&input, &value).unwrap(),
            Some(GameVisual::Football {
                yards_to_endzone: 61,
                first_down: Some(52),
                description: Some("2nd and 9".into())
            })
        );
        let mut invalid = value.clone();
        invalid["contest"]["football"]["firstDown"]["yardsToEndzone"] = 51.into();
        assert!(game_visual(&input, &invalid).is_err());
        invalid = value.clone();
        invalid["identity"]["contestId"] = "another".into();
        assert!(game_visual(&input, &invalid).is_err());
        value["contest"]["status"]["state"] = "post".into();
        assert_eq!(game_visual(&input, &value).unwrap(), None);
    }
    #[test]
    fn native_baseball_visual_preserves_missing_counts_and_unknown_base_occupancy() {
        let mut input = selection();
        input["competitionId"] = "espn:baseball:college-baseball".into();
        input["detail"] = true.into();
        let mut value = normalized(&input);
        value["contest"]["reportedState"]["baseball"] = json!({"playId":"9001","inning":5,"half":"top","balls":1,"onFirst":false,"onSecond":true});
        assert_eq!(
            game_visual(&input, &value).unwrap(),
            Some(GameVisual::Baseball {
                bases: [Some(false), Some(true), None],
                balls: Some(1),
                strikes: None,
                outs: None,
                inning: Some(5),
                half: Some("top".into())
            })
        );
        for (field, bad) in [
            ("playId", json!("9002")),
            ("inning", json!(51)),
            ("half", json!("unknown")),
            ("balls", json!(5)),
            ("onThird", json!(0)),
        ] {
            let mut invalid = value.clone();
            invalid["contest"]["reportedState"]["baseball"][field] = bad;
            assert!(game_visual(&input, &invalid).is_err(), "{field}");
        }
        let mut wrong = value;
        wrong["contest"]["reportedState"]["phase"] = "post".into();
        assert!(game_visual(&input, &wrong).is_err());
    }
    #[test]
    fn scoreboard_visual_does_not_invent_missing_field_state() {
        let input = selection();
        let mut value = normalized(&input);
        assert_eq!(game_visual(&input, &value).unwrap(), None);
        value["contest"]["state"] = json!({"yardsToEndzone":32,"possessionParticipantId":"1","downAndDistance":"Reported down"});
        assert_eq!(
            game_visual(&input, &value).unwrap(),
            Some(GameVisual::Football {
                yards_to_endzone: 32,
                first_down: None,
                description: Some("Reported down".into())
            })
        );
        value["contest"]["state"]["yardsToEndzone"] = 101.into();
        assert!(game_visual(&input, &value).is_err());
    }
    #[test]
    fn refresh_candidate_keeps_accepted_rows_summary_and_exact_failed_cursor() {
        let mut view = Discovery::default();
        let original = rows(0, 2, 2, None);
        view.accept_page(0, &None, 0, original).unwrap();
        view.frame_mut().detail = json!({"fetchedAt":"old-summary","contest":{"id":"old"}});
        let old_latest = view.frame().latest.clone();
        let old_detail = view.frame().detail.clone();
        let input = view.frame().input.clone();
        view.begin_refresh(input).unwrap();
        assert_eq!(
            view.accept_refresh(&None, 0, rows(0, 0, 3, Some("page-2")))
                .unwrap(),
            NextRead::Refresh { empty: 1 }
        );
        assert_eq!(
            view.accept_refresh(&Some("page-2".into()), 1, rows(0, 0, 3, Some("page-3")))
                .unwrap(),
            NextRead::Refresh { empty: 2 }
        );
        view.error(
            &Task::Refresh {
                cursor: Some("page-3".into()),
                empty: 2,
            },
            "Temporary provider failure".into(),
        );
        assert_eq!(view.frame().latest, old_latest);
        assert_eq!(view.frame().detail, old_detail);
        assert_eq!(text(view.frame().window.row(0).unwrap(), "id"), "p0");
        let request = view.frame().refresh.as_ref().unwrap().request().unwrap();
        assert_eq!(request.0["cursor"], "page-3");
        assert_eq!(request.1.as_deref(), Some("page-3"));
        assert_eq!(view.scheduled_read(Instant::now()), NextRead::None);
        view.resume();
        assert_eq!(
            view.scheduled_read(Instant::now()),
            NextRead::Refresh { empty: 0 }
        );
        view.accept_refresh(&request.1, 0, rows(10, 3, 3, None))
            .unwrap();
        assert!(view.frame().refresh.is_none());
        assert_eq!(view.frame().window.total, Some(3));
        assert_eq!(text(view.frame().window.row(0).unwrap(), "id"), "p10");
        assert_eq!(view.frame().detail, old_detail);
        assert!(view.frame().detail_stale);
    }
    #[test]
    fn five_empty_refresh_pages_require_explicit_continue_and_do_not_replace_results() {
        let mut view = Discovery::default();
        view.accept_page(0, &None, 0, rows(0, 1, 1, None)).unwrap();
        view.begin_refresh(view.frame().input.clone()).unwrap();
        let mut cursor = None;
        for empty in 0..5 {
            let next = format!("empty-{}", empty + 1);
            let action = view
                .accept_refresh(&cursor, empty, rows(0, 0, 1, Some(&next)))
                .unwrap();
            assert_eq!(
                action,
                if empty < 4 {
                    NextRead::Refresh { empty: empty + 1 }
                } else {
                    NextRead::None
                }
            );
            cursor = Some(next);
        }
        assert_eq!(text(view.frame().window.row(0).unwrap(), "id"), "p0");
        assert!(
            view.frame()
                .refresh
                .as_ref()
                .unwrap()
                .error
                .starts_with("Five empty")
        );
        assert_eq!(view.scheduled_read(Instant::now()), NextRead::None);
        view.resume();
        assert_eq!(
            view.scheduled_read(Instant::now()),
            NextRead::Refresh { empty: 0 }
        );
        assert_eq!(
            view.frame().refresh.as_ref().unwrap().request().unwrap().0["cursor"],
            "empty-5"
        );
        view.accept_refresh(&cursor, 0, rows(10, 1, 1, None))
            .unwrap();
        assert_eq!(text(view.frame().window.row(0).unwrap(), "id"), "p10");
    }
    #[test]
    fn empty_terminal_refresh_commits_but_cancelled_reply_cannot() {
        let mut view = Discovery::default();
        view.accept_page(0, &None, 0, rows(0, 1, 1, None)).unwrap();
        view.begin_refresh(view.frame().input.clone()).unwrap();
        let old = view.frame().latest.clone();
        let (handle, _) = AbortHandle::new_pair();
        view.pending.insert(
            77,
            Pending {
                task: Task::Refresh {
                    cursor: None,
                    empty: 0,
                },
                abort: handle,
            },
        );
        let generation = view.generation;
        view.suspend();
        view.tx
            .send(Completion {
                generation,
                id: 77,
                input: view.frame().input.clone(),
                result: Ok(json!({"late":true})),
            })
            .unwrap();
        view.poll(&egui::Context::default());
        assert_eq!(view.frame().latest, old);
        assert!(view.frame().refresh.is_some());
        view.set_foreground(false);
        view.set_foreground(true);
        assert_eq!(view.scheduled_read(Instant::now()), NextRead::None);
        view.resume();
        view.accept_refresh(&None, 0, rows(0, 0, 0, None)).unwrap();
        assert_eq!(view.frame().window.total, Some(0));
        assert!(view.frame().window.pages.is_empty());
        assert!(view.frame().refresh.is_none());
    }
    #[test]
    fn accepted_base_and_foreground_refresh_requested_details_without_restarting_cancelled_details()
    {
        let mut view = Discovery::default();
        *view.frame_mut() = Frame::new(selection(), "Selected match".into());
        let input = selection();
        view.accept_page(0, &None, 0, decode(&input, normalized(&input)).unwrap())
            .unwrap();
        view.frame_mut().detail_requested = true;
        view.frame_mut().detail = normalized(&json!({ "detail": true,
            "operation":"publicSportsContest","competitionId":"espn:football:nfl","date":"2026-11-30",
            "eventId":"401","contestId":"401","participantIds":["1","2"] }));
        assert_eq!(
            view.accept_page(0, &None, 0, decode(&input, normalized(&input)).unwrap())
                .unwrap(),
            NextRead::Detail
        );
        assert!(view.frame().detail_stale);
        view.error(&Task::Detail, "Summary temporarily unavailable".into());
        assert!(!view.frame().detail.is_null());
        view.set_foreground(false);
        view.set_foreground(true);
        assert_eq!(
            view.scheduled_read(Instant::now()),
            NextRead::Page { start: 0, empty: 0 }
        );
        assert_eq!(
            view.accept_page(0, &None, 0, decode(&input, normalized(&input)).unwrap())
                .unwrap(),
            NextRead::Detail
        );
        view.cancel_details();
        assert_eq!(
            view.accept_page(0, &None, 0, decode(&input, normalized(&input)).unwrap())
                .unwrap(),
            NextRead::None
        );
    }
    #[test]
    fn refresh_keeps_the_previous_date_until_settlement_and_retries_visible_names() {
        let mut view = Discovery::default();
        *view.frame_mut() = Frame::new(selection(), "Selected match".into());
        view.frame_mut().latest = normalized(&selection());
        view.frame_mut().detail = json!({"saved":true});
        view.name_errors.insert("espn:football:nfl".into());
        let mut next = selection();
        next["date"] = "2026-12-01".into();
        view.begin_refresh(next.clone()).unwrap();
        assert!(view.name_errors.is_empty());
        assert_eq!(view.frame().input["date"], "2026-11-30");
        assert_eq!(view.frame().detail, json!({"saved":true}));
        view.accept_refresh(&None, 0, decode(&next, normalized(&next)).unwrap())
            .unwrap();
        assert_eq!(view.frame().input["date"], "2026-12-01");
        assert!(view.frame().detail.is_null());
    }

    #[test]
    fn following_names_are_scoped_to_accepted_participants_and_bounded() {
        let input = selection();
        let mut value = normalized(&input);
        value["competition"]["nameStatus"] = "publisherName".into();
        value["competition"]["name"] = "National Football League".into();
        let mut names = BTreeMap::new();
        remember_follow_names(&mut names, &value);
        let target = participant_target("espn:football:nfl", &participant("1")).unwrap();
        assert_eq!(names[&target_key(&target)].name, "Team 1");
        assert_eq!(
            names[&target_key(&target)].competition,
            "National Football League"
        );

        let roster = json!({"id":"pair-1","kind":"roster","name":"Reported pair",
            "members":[{"id":"77","name":"Reported athlete"},{"id":"bad id","name":"Invalid identity"}]});
        let mut doubles = value.clone();
        doubles["competition"] =
            json!({"id":"espn:tennis:atp","nameStatus":"providerKey","name":"atp"});
        doubles["contest"]["participants"] = json!([roster]);
        remember_follow_names(&mut names, &doubles);
        let athlete = roster_member_target("espn:tennis:atp", &roster, "77").unwrap();
        assert_eq!(names[&target_key(&athlete)].name, "Reported athlete");
        assert_eq!(names[&target_key(&athlete)].competition, "espn:tennis:atp");
        assert!(roster_member_target("espn:tennis:atp", &roster, "78").is_none());
        assert!(roster_member_target("espn:tennis:atp", &roster, "bad id").is_none());
        assert_eq!(names[&target_key(&target)].name, "Team 1");

        for id in 100_u32..400 {
            value["contest"]["participants"] = json!([participant(&id.to_string())]);
            remember_follow_names(&mut names, &value);
        }
        assert_eq!(names.len(), 256);
    }

    #[test]
    fn following_opens_the_exact_competition_date_from_a_full_history() {
        let target = participant_target("espn:football:nfl", &participant("1")).unwrap();
        let request = following_request(&target, "2026-12-01").unwrap();
        assert_eq!(
            request,
            json!({"operation":"publicSportsCompetition",
            "competitionId":"espn:football:nfl","date":"2026-12-01"})
        );
        assert!(following_request(&target, "not-a-date").is_err());
        let mut invalid = target.clone();
        invalid.competition_id = "https://untrusted.example".into();
        assert!(following_request(&invalid, "2026-12-01").is_err());

        let mut view = Discovery::default();
        while view.frames.len() < 5 {
            view.frames
                .push(Frame::new(selection(), "Prior match".into()));
        }
        let old_generation = view.generation;
        view.open_following(request.clone(), "National Football League".into());
        assert_eq!(view.frames.len(), 2);
        assert_eq!(view.frames[0].input["operation"], "publicSportsDirectory");
        assert_eq!(view.frame().input, request);
        assert_eq!(view.frame().title, "National Football League");
        assert_ne!(view.generation, old_generation);
        assert!(!view.paused);
    }

    #[test]
    fn stale_or_mismatched_replies_do_not_supply_following_labels() {
        let mut view = Discovery::default();
        let input = selection();
        *view.frame_mut() = Frame::new(input.clone(), "Selected match".into());
        let (abort, _) = AbortHandle::new_pair();
        view.pending.insert(
            1,
            Pending {
                task: Task::Page {
                    start: 0,
                    cursor: None,
                    empty: 0,
                },
                abort,
            },
        );
        view.tx
            .send(Completion {
                generation: view.generation.wrapping_add(1),
                id: 1,
                input: input.clone(),
                result: Ok(normalized(&input)),
            })
            .unwrap();
        view.poll(&egui::Context::default());
        assert!(view.follow_names.is_empty());
        let mut wrong = normalized(&input);
        wrong["identity"]["contestId"] = "402".into();
        view.tx
            .send(Completion {
                generation: view.generation,
                id: 1,
                input: input.clone(),
                result: Ok(wrong),
            })
            .unwrap();
        view.poll(&egui::Context::default());
        assert!(view.follow_names.is_empty());

        let (abort, _) = AbortHandle::new_pair();
        view.pending.insert(
            2,
            Pending {
                task: Task::Page {
                    start: 0,
                    cursor: None,
                    empty: 0,
                },
                abort,
            },
        );
        view.tx
            .send(Completion {
                generation: view.generation,
                id: 2,
                input: input.clone(),
                result: Ok(normalized(&input)),
            })
            .unwrap();
        view.poll(&egui::Context::default());
        let target = participant_target("espn:football:nfl", &participant("1")).unwrap();
        assert_eq!(view.follow_names[&target_key(&target)].name, "Team 1");
    }

    #[test]
    fn motion_uses_only_confirmed_positions_and_resets_for_scope_or_reduced_motion() {
        let mut motion = ReportedMotion::default();
        let field = |ball, line| GameVisual::Football {
            yards_to_endzone: ball,
            first_down: Some(line),
            description: None,
        };
        let first = motion.sample(
            "event-401".into(),
            "2026-11-30T12:00:00Z",
            &field(61, 51),
            true,
            10.0,
            0.2,
        );
        assert_eq!(first.ball, Some(61.0));
        assert!(!first.active);
        let same = motion.sample(
            "event-401".into(),
            "2026-11-30T12:00:01Z",
            &field(61, 51),
            true,
            11.0,
            0.2,
        );
        assert!(!same.active);
        let changed = motion.sample(
            "event-401".into(),
            "2026-11-30T12:00:02Z",
            &field(41, 31),
            true,
            12.0,
            0.2,
        );
        assert_eq!(changed.ball, Some(61.0));
        assert!(changed.active);
        let middle = motion.sample(
            "event-401".into(),
            "2026-11-30T12:00:02Z",
            &field(41, 31),
            true,
            12.1,
            0.2,
        );
        assert!((middle.ball.unwrap() - 51.0).abs() < 0.001);
        assert!((middle.first_down.unwrap() - 41.0).abs() < 0.001);
        let settled = motion.sample(
            "event-401".into(),
            "2026-11-30T12:00:02Z",
            &field(41, 31),
            true,
            12.3,
            0.2,
        );
        assert_eq!(settled.ball, Some(41.0));
        assert!(!settled.active);
        let other = motion.sample(
            "event-402".into(),
            "2026-11-30T12:00:03Z",
            &field(80, 70),
            true,
            13.0,
            0.2,
        );
        assert_eq!(other.ball, Some(80.0));
        assert!(!other.active);
        let reduced = motion.sample(
            "event-402".into(),
            "2026-11-30T12:00:04Z",
            &field(50, 40),
            true,
            14.0,
            0.0,
        );
        assert_eq!(reduced.ball, Some(50.0));
        assert!(!reduced.active);
        let disabled = motion.sample(
            "event-402".into(),
            "2026-11-30T12:00:05Z",
            &field(20, 10),
            false,
            15.0,
            0.2,
        );
        assert_eq!(disabled.ball, Some(20.0));
        assert!(!disabled.active);
    }

    #[test]
    fn base_emphasis_retains_unknown_occupancy_and_never_invents_runner_positions() {
        let mut motion = ReportedMotion::default();
        let diamond = |bases| GameVisual::Baseball {
            bases,
            balls: None,
            strikes: None,
            outs: None,
            inning: None,
            half: None,
        };
        let old = diamond([Some(false), None, Some(true)]);
        motion.sample(
            "event-401".into(),
            "2026-11-30T12:00:00Z",
            &old,
            true,
            1.0,
            0.2,
        );
        let current = diamond([Some(true), None, None]);
        let sample = motion.sample(
            "event-401".into(),
            "2026-11-30T12:00:01Z",
            &current,
            true,
            2.0,
            0.2,
        );
        assert_eq!(sample.bases, [1.0, 0.0, 1.0]);
        assert_eq!(motion.target, Some(current.clone()));
        assert_eq!(sample.ball, None);
        assert!(sample.active);
        let done = motion.sample(
            "event-401".into(),
            "2026-11-30T12:00:01Z",
            &current,
            true,
            2.3,
            0.2,
        );
        assert_eq!(done.bases, [0.0; 3]);
        assert!(!done.active);
        assert_eq!(motion.target, Some(current));
        assert!(!Discovery::default().animate_reports);
    }
}
