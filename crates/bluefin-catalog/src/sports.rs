//! Portable public sports normalization shared by native, browser and television clients.
use alloc::{
    borrow::ToOwned,
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec::Vec,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;
pub mod discovery;
mod model;
pub use model::*;
mod evidence;
pub use evidence::*;
mod state;
pub use state::enrich_event_detail;
mod details;
mod standings;
pub type Result<T> = core::result::Result<T, String>;
fn err(message: &str) -> String {
    message.to_owned()
}
pub const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_EVENTS: usize = 100;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    operation: String,
    league: String,
    date: Option<String>,
    event: Option<details::Selection>,
    // The shared native bridge adds its approved relay list to ordinary calls.
    // Public provider traffic never uses or forwards it.
    #[serde(default, rename = "relayAllowlist")]
    _relay_allowlist: Vec<String>,
}

impl Request {
    fn decode(input: &Value) -> Result<Self> {
        if input.to_string().len() > 16 * 1024 {
            return Err(err("Invalid public sports request"));
        }
        let value: Self = serde_json::from_value(input.clone())
            .map_err(|_| err("Invalid public sports request"))?;
        let valid_operation = match value.operation.as_str() {
            "publicSportsScoreboard" => {
                value.date.as_deref().is_some_and(valid_date) && value.event.is_none()
            }
            "publicSportsTeams" | "publicSportsStandings" => {
                value.date.is_none() && value.event.is_none()
            }
            "publicSportsEvent" => {
                value.date.is_none()
                    && value
                        .event
                        .as_ref()
                        .is_some_and(|event| event.valid(&value.league))
            }
            _ => false,
        };
        if !valid_operation || path(&value.league).is_none() || value._relay_allowlist.len() > 16 {
            return Err(err("Invalid public sports request"));
        }
        Ok(value)
    }
    fn url(&self) -> Result<Url> {
        let provider = path(&self.league).ok_or_else(|| err("Unsupported sports league"))?;
        let (prefix, endpoint) = match self.operation.as_str() {
            "publicSportsScoreboard" => (
                "site/v2",
                format!(
                    "scoreboard?dates={}",
                    self.date
                        .as_deref()
                        .ok_or_else(|| err("Invalid public sports request"))?
                        .replace('-', "")
                ),
            ),
            "publicSportsTeams" => ("site/v2", "teams?limit=100".into()),
            "publicSportsStandings" => ("v2", "standings".into()),
            "publicSportsEvent" => (
                "site/v2",
                format!(
                    "summary?event={}",
                    self.event
                        .as_ref()
                        .ok_or_else(|| err("Invalid public sports request"))?
                        .id
                ),
            ),
            _ => return Err(err("Invalid public sports request")),
        };
        Url::parse(&format!(
            "https://site.api.espn.com/apis/{prefix}/sports/{provider}/{endpoint}"
        ))
        .map_err(|_| err("Invalid public sports request"))
    }
}

fn path(league: &str) -> Option<&'static str> {
    match league {
        "nhl" => Some("hockey/nhl"),
        "nfl" => Some("football/nfl"),
        "nba" => Some("basketball/nba"),
        "mlb" => Some("baseball/mlb"),
        "wnba" => Some("basketball/wnba"),
        "epl" => Some("soccer/eng.1"),
        "mls" => Some("soccer/usa.1"),
        _ => None,
    }
}

/// Construct only the fixed provider read route for a validated operation.
pub fn prepare(input: &Value) -> Result<Value> {
    if input["operation"]
        .as_str()
        .is_some_and(discovery::operation)
    {
        return discovery::prepare(input);
    }
    let request = Request::decode(input)?;
    Ok(
        serde_json::json!({"url":request.url()?.as_str(),"maxBytes":MAX_RESPONSE_BYTES,"provider":"ESPN"}),
    )
}
/// Normalize a bounded provider response for the exact requested league or game.
/// The host supplies its current Unix clock; provider event timestamps are preserved separately.
pub fn complete(input: &Value, bytes: &[u8], now: u64) -> Result<Value> {
    if input["operation"]
        .as_str()
        .is_some_and(discovery::operation)
    {
        return discovery::complete(input, bytes, now);
    }
    let request = Request::decode(input)?;
    match request.operation.as_str() {
        "publicSportsTeams" => serde_json::to_value(parse_teams(bytes, &request.league, now)?),
        "publicSportsEvent" => serde_json::to_value(details::parse(
            bytes,
            &request.league,
            request
                .event
                .as_ref()
                .ok_or_else(|| err("Invalid public sports request"))?,
            now,
        )?),
        "publicSportsStandings" => {
            serde_json::to_value(standings::parse(bytes, &request.league, now)?)
        }
        _ => serde_json::to_value(parse(bytes, &request.league, now)?),
    }
    .map_err(|_| err("Invalid public sports response"))
}

pub fn valid_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return false;
    }
    let year = value[..4].parse::<u32>().unwrap_or(0);
    let month = value[5..7].parse::<u32>().unwrap_or(0);
    let day = value[8..].parse::<u32>().unwrap_or(0);
    if !(1900..=2200).contains(&year) {
        return false;
    }
    let max = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    (1..=max).contains(&day)
}

#[derive(Deserialize)]
struct ProviderFeed {
    leagues: Vec<ProviderLeague>,
    events: Vec<ProviderEvent>,
}
#[derive(Deserialize)]
struct ProviderLeague {
    slug: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderEvent {
    id: String,
    name: String,
    short_name: Option<String>,
    date: String,
    competitions: Vec<Competition>,
}
#[derive(Deserialize)]
struct Competition {
    competitors: Vec<ProviderCompetitor>,
    status: ProviderStatus,
    venue: Option<ProviderVenue>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderCompetitor {
    home_away: String,
    score: Option<String>,
    team: ProviderTeam,
    #[serde(default)]
    linescores: Vec<ProviderLineScore>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderLineScore {
    display_value: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderTeam {
    id: String,
    display_name: String,
    short_display_name: Option<String>,
    abbreviation: Option<String>,
    logo: Option<String>,
    logos: Option<Vec<ProviderLogo>>,
}
#[derive(Deserialize)]
struct ProviderLogo {
    href: Option<String>,
}
impl ProviderTeam {
    fn public_logo(&self) -> Option<String> {
        self.logo
            .iter()
            .map(String::as_str)
            .chain(
                self.logos
                    .iter()
                    .flatten()
                    .filter_map(|value| value.href.as_deref()),
            )
            .find_map(public_logo)
    }
}
fn public_logo(raw: &str) -> Option<String> {
    if raw.len() > 256
        || !raw.is_ascii()
        || !raw.starts_with("https://a.espncdn.com/i/teamlogos/")
        || !raw.ends_with(".png")
        || raw.contains("..")
        || raw.contains('%')
        || raw.contains('\\')
        || raw.bytes().any(|byte| byte.is_ascii_control())
    {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("a.espncdn.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.path().starts_with("/i/teamlogos/")
        || !url.path().ends_with(".png")
    {
        return None;
    }
    Some(url.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderStatus {
    period: Option<i32>,
    display_clock: Option<String>,
    r#type: ProviderStatusKind,
}
#[derive(Deserialize)]
struct ProviderStatusKind {
    state: Option<String>,
    detail: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderVenue {
    full_name: Option<String>,
}

#[derive(Deserialize)]
struct ProviderDirectory {
    sports: Vec<DirectorySport>,
}
#[derive(Deserialize)]
struct DirectorySport {
    leagues: Vec<DirectoryLeague>,
}
#[derive(Deserialize)]
struct DirectoryLeague {
    slug: String,
    teams: Vec<DirectoryEntry>,
}
#[derive(Deserialize)]
struct DirectoryEntry {
    team: ProviderTeam,
}
#[derive(Serialize)]
struct TeamDirectory {
    teams: Vec<Competitor>,
}

fn parse_teams(bytes: &[u8], league: &str, now: u64) -> Result<Feed<TeamDirectory>> {
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(err("Public sports response is too large"));
    }
    let expected = path(league)
        .and_then(|value| value.rsplit('/').next())
        .ok_or_else(|| err("Unsupported sports league"))?;
    let directory: ProviderDirectory =
        serde_json::from_slice(bytes).map_err(|_| err("Invalid public sports response"))?;
    let records = directory
        .sports
        .into_iter()
        .flat_map(|value| value.leagues)
        .find(|value| value.slug == expected)
        .map(|value| value.teams)
        .ok_or_else(|| err("Invalid public sports response"))?;
    if records.is_empty() || records.len() > MAX_EVENTS {
        return Err(err("Invalid public sports response"));
    }
    let mut seen = BTreeSet::new();
    let teams = records
        .into_iter()
        .filter_map(|entry| {
            let team = entry.team;
            if !valid_id(&team.id) || team.display_name.is_empty() || !seen.insert(team.id.clone())
            {
                return None;
            }
            let logo = team.public_logo();
            Some(Competitor {
                team: Team {
                    id: team.id,
                    name: team.display_name,
                    short_name: team.short_display_name,
                    abbreviation: team.abbreviation,
                    logo,
                    color: None,
                },
                score: None,
                record: None,
            })
        })
        .collect();
    Ok(Feed {
        schema: 1,
        provider: "ESPN".into(),
        fetched_at: utc_timestamp(now)?,
        stale: false,
        league: league.into(),
        data: TeamDirectory { teams },
    })
}

fn valid_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_digit())
}

impl ProviderCompetitor {
    fn competitor(&self) -> Option<Competitor> {
        if !valid_id(&self.team.id) || self.team.display_name.is_empty() {
            return None;
        }
        Some(Competitor {
            team: Team {
                id: self.team.id.clone(),
                name: self.team.display_name.clone(),
                short_name: self.team.short_display_name.clone(),
                abbreviation: self.team.abbreviation.clone(),
                logo: self.team.public_logo(),
                color: None,
            },
            score: self.score.clone(),
            record: None,
        })
    }
}
impl ProviderEvent {
    fn event(self, league: &str) -> Option<Event> {
        if !valid_id(&self.id) || self.name.is_empty() {
            return None;
        }
        let competition = self.competitions.into_iter().next()?;
        let home = competition
            .competitors
            .iter()
            .find(|value| value.home_away == "home")?
            .competitor()?;
        let away = competition
            .competitors
            .iter()
            .find(|value| value.home_away == "away")?
            .competitor()?;
        if home.team.id == away.team.id {
            return None;
        }
        Some(Event {
            id: self.id,
            league: league.into(),
            name: self.name,
            short_name: self.short_name,
            date: timestamp(&self.date),
            status: EventStatus {
                state: competition.status.r#type.state,
                detail: competition.status.r#type.detail,
                period: competition.status.period,
                clock: competition.status.display_clock,
            },
            home,
            away,
            venue: competition.venue.and_then(|value| value.full_name),
            broadcasts: Vec::new(),
            stats: Vec::new(),
            plays: Vec::new(),
        })
    }
}

fn parse(bytes: &[u8], league: &str, now: u64) -> Result<Feed<Scoreboard>> {
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(err("Public sports response is too large"));
    }
    let slug = path(league)
        .and_then(|path| path.rsplit('/').next())
        .ok_or_else(|| err("Unsupported sports league"))?;
    let feed: ProviderFeed =
        serde_json::from_slice(bytes).map_err(|_| err("Invalid public sports response"))?;
    if !feed.leagues.iter().any(|entry| entry.slug == slug) || feed.events.len() > MAX_EVENTS {
        return Err(err("Invalid public sports response"));
    }
    let was_empty = feed.events.is_empty();
    let mut seen = BTreeSet::new();
    let events = feed
        .events
        .into_iter()
        .filter_map(|value| value.event(league))
        .filter(|value| seen.insert(value.id.clone()))
        .collect::<Vec<_>>();
    if !was_empty && events.is_empty() {
        return Err(err("Invalid public sports response"));
    }
    Ok(Feed {
        schema: 1,
        provider: "ESPN".into(),
        fetched_at: utc_timestamp(now)?,
        stale: false,
        league: league.into(),
        data: Scoreboard { events },
    })
}

/// Preserve a valid provider timestamp, including ESPN's minute-only UTC form.
/// No invalid or missing time is replaced by an invented event time.
fn timestamp(raw: &str) -> Option<String> {
    if !raw.is_ascii() {
        return None;
    }
    let mut value = raw.to_owned();
    if value.len() == 17 && value.ends_with('Z') {
        value.insert_str(16, ":00");
    }
    let bytes = value.as_bytes();
    if bytes.len() < 20
        || bytes.len() > 35
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || !valid_date(&value[..10])
    {
        return None;
    }
    let number = |range: core::ops::Range<usize>| -> Option<u32> {
        let value = &value[range];
        value
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then_some(())?;
        value.parse().ok()
    };
    if number(11..13)? > 23 || number(14..16)? > 59 || number(17..19)? > 59 {
        return None;
    }
    let mut suffix = &value[19..];
    if let Some(fraction) = suffix.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=9).contains(&digits) {
            return None;
        }
        suffix = &fraction[digits..];
    }
    let zone_valid = suffix == "Z"
        || (suffix.len() == 6
            && matches!(suffix.as_bytes()[0], b'+' | b'-')
            && suffix.as_bytes()[3] == b':'
            && suffix[1..3].bytes().all(|byte| byte.is_ascii_digit())
            && suffix[4..6].bytes().all(|byte| byte.is_ascii_digit())
            && suffix[1..3].parse::<u8>().ok()? <= 23
            && suffix[4..6].parse::<u8>().ok()? <= 59);
    zone_valid.then_some(value)
}

/// UTC presentation timestamp from explicit Unix seconds. The small bounded
/// calendar loop avoids an additional native dependency for this read operation.
/// Calendar day for a host Unix clock, used by clients without a calendar library.
pub fn utc_date(seconds: u64) -> Result<String> {
    utc_timestamp(seconds).map(|stamp| stamp[..10].to_owned())
}
fn utc_timestamp(now: u64) -> Result<String> {
    let seconds = now;
    let mut days = seconds / 86_400;
    let mut year = 1970u32;
    while year <= 2200 {
        let count = if leap(year) { 366 } else { 365 };
        if days < count {
            break;
        }
        days -= count;
        year += 1;
    }
    if year > 2200 {
        return Err(err("Public sports response time is unavailable"));
    }
    let mut month = 1u32;
    while days >= month_days(year, month) {
        days -= month_days(year, month);
        month += 1;
    }
    Ok(format!(
        "{year:04}-{month:02}-{:02}T{:02}:{:02}:{:02}Z",
        days + 1,
        (seconds % 86_400) / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    ))
}
fn leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}
fn month_days(year: u32, month: u32) -> u64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod evidence_tests;
