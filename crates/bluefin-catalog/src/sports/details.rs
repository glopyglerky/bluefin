//! Public game-detail normalization bound to the selected scoreboard identity.
use super::model::{FirstDown, FootballDrive, FootballPosition, GameProgression, PeriodScore};
use super::*;
use super::{EventDetail, EventStat, Play};

const MAX_GAME_PLAYS: usize = 1000;
const MAX_FOOTBALL_DRIVES: usize = 64;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Selection {
    pub(super) id: String,
    pub(super) league: String,
    pub(super) name: String,
    short_name: Option<String>,
    date: Option<String>,
    pub(super) home_id: String,
    pub(super) away_id: String,
    venue: Option<String>,
    #[serde(default)]
    broadcasts: Vec<String>,
}
impl Selection {
    pub(super) fn valid(&self, league: &str) -> bool {
        valid_id(&self.id)
            && valid_id(&self.home_id)
            && valid_id(&self.away_id)
            && self.home_id != self.away_id
            && self.league == league
            && !self.name.is_empty()
            && self.name.len() <= 1024
            && self
                .short_name
                .as_ref()
                .is_none_or(|value| value.len() <= 256)
            && self.venue.as_ref().is_none_or(|value| value.len() <= 512)
            && self
                .date
                .as_ref()
                .is_none_or(|value| timestamp(value).is_some())
            && self.broadcasts.len() <= 32
            && self.broadcasts.iter().all(|value| value.len() <= 256)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    header: Header,
    boxscore: Option<Boxscore>,
    plays: Option<Vec<ProviderPlay>>,
    key_events: Option<Vec<ProviderPlay>>,
    drives: Option<Drives>,
}

#[derive(Deserialize)]
struct Drives {
    current: Option<Drive>,
    previous: Option<Vec<Drive>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Drive {
    id: Option<String>,
    team: Option<TeamIdentity>,
    description: Option<String>,
    display_result: Option<String>,
    is_score: Option<bool>,
    plays: Option<Vec<ProviderPlay>>,
}
#[derive(Deserialize)]
struct Header {
    id: String,
    league: ProviderLeague,
    competitions: Vec<Competition>,
}
#[derive(Deserialize)]
struct Boxscore {
    teams: Option<Vec<TeamStats>>,
}
#[derive(Deserialize)]
struct TeamIdentity {
    id: String,
}
#[derive(Deserialize)]
struct TeamStats {
    team: TeamIdentity,
    statistics: Vec<Stat>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stat {
    name: String,
    label: Option<String>,
    display_name: Option<String>,
    display_value: Option<String>,
    stats: Option<Vec<Stat>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderPlay {
    id: String,
    text: Option<String>,
    r#type: Option<PlayType>,
    period: Option<Period>,
    clock: Option<Clock>,
    home_score: Option<i64>,
    away_score: Option<i64>,
    scoring_play: Option<bool>,
    team: Option<TeamIdentity>,
    end: Option<PlayEnd>,
}

#[derive(Deserialize)]
struct PlayType {
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayEnd {
    yards_to_endzone: Option<i32>,
    down_distance_text: Option<String>,
    team: Option<TeamIdentity>,
    down: Option<i32>,
    distance: Option<i32>,
}
#[derive(Deserialize)]
struct Period {
    number: Option<i32>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Clock {
    display_value: Option<String>,
}

pub(super) fn parse(
    bytes: &[u8],
    league: &str,
    expected: &Selection,
    now: u64,
) -> Result<Feed<EventDetail>> {
    let provider = path(league).ok_or_else(|| err("Unsupported sports league"))?;
    let (sport, slug) = provider
        .split_once('/')
        .ok_or_else(|| err("Unsupported sports league"))?;
    parse_for_competition(bytes, league, sport, slug, expected, now)
}

/// The discovered competition supplies validated provider components; the selected game and teams remain exact.
pub(super) fn parse_for_competition(
    bytes: &[u8],
    league: &str,
    sport: &str,
    slug: &str,
    expected: &Selection,
    now: u64,
) -> Result<Feed<EventDetail>> {
    let key = discovery::CompetitionKey::parse(league)?;
    if key.sport != sport || key.slug != slug {
        return Err(err("Invalid provider competition identity"));
    }
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(err("Public sports response is too large"));
    }
    if !expected.valid(league) {
        return Err(err("Invalid public sports request"));
    }
    let raw: Value =
        serde_json::from_slice(bytes).map_err(|_| err("Invalid public sports response"))?;
    let summary = Summary::deserialize(&raw).map_err(|_| err("Invalid public sports response"))?;
    if summary.header.id != expected.id || summary.header.league.slug != slug {
        return Err(err("Public sports response identifies a different game"));
    }
    let competition = summary
        .header
        .competitions
        .into_iter()
        .next()
        .ok_or_else(|| err("Invalid public sports response"))?;
    let home_entry = competition
        .competitors
        .iter()
        .find(|value| value.home_away == "home")
        .ok_or_else(|| err("Invalid public sports response"))?;
    let away_entry = competition
        .competitors
        .iter()
        .find(|value| value.home_away == "away")
        .ok_or_else(|| err("Invalid public sports response"))?;
    let home = home_entry
        .competitor()
        .ok_or_else(|| err("Invalid public sports response"))?;
    let away = away_entry
        .competitor()
        .ok_or_else(|| err("Invalid public sports response"))?;
    if home.team.id != expected.home_id || away.team.id != expected.away_id {
        return Err(err("Public sports response identifies different teams"));
    }
    let teams = summary
        .boxscore
        .and_then(|value| value.teams)
        .unwrap_or_default();
    let home_stats = teams
        .iter()
        .find(|value| value.team.id == home.team.id)
        .map(|value| value.statistics.as_slice())
        .unwrap_or_default();
    let away_stats = teams
        .iter()
        .find(|value| value.team.id == away.team.id)
        .map(|value| value.statistics.as_slice())
        .unwrap_or_default();
    let home_stats = flattened_stats(home_stats);
    let away_stats = flattened_stats(away_stats);
    let mut paired = Vec::new();
    let mut stat_ids = BTreeSet::new();
    for (name, label, value) in &home_stats {
        if !stat_ids.insert(name.clone()) {
            continue;
        }
        let Some((_, _, away)) = away_stats.iter().find(|entry| &entry.0 == name) else {
            continue;
        };
        paired.push(EventStat {
            name: name.clone(),
            label: label.clone(),
            home: value.clone(),
            away: away.clone(),
        });
    }
    // Grouped MLB stats retain their provider group identity. Keep its central
    // display metrics in the bounded result even when a provider adds more rows.
    if sport == "baseball" {
        paired.sort_by_key(|stat| {
            !matches!(
                stat.name.as_str(),
                "batting.runs" | "batting.hits" | "batting.homeRuns" | "fielding.errors"
            )
        });
    }
    let stats = paired.into_iter().take(50).collect();

    let (drive_plays, mut drives) = if sport == "football" {
        football_drives(summary.drives, expected)
    } else {
        Default::default()
    };
    let source_plays = if drive_plays.is_empty() {
        summary
            .plays
            .or_else(|| (sport == "soccer").then_some(summary.key_events).flatten())
            .unwrap_or_default()
    } else {
        drive_plays
    };
    let football = (sport == "football"
        && competition.status.r#type.state.as_deref() == Some("in"))
    .then(|| source_plays.last()?.end.as_ref()?.position(expected))
    .flatten();
    // Summary line scores are in provider order and can omit an unplayed period.
    let period_count = home_entry
        .linescores
        .len()
        .max(away_entry.linescores.len())
        .min(if sport == "baseball" { 50 } else { 16 });
    let periods: Vec<_> = (0..period_count)
        .map(|index| PeriodScore {
            away: line_score(away_entry, index),
            home: line_score(home_entry, index),
        })
        .collect();
    let progression = (!periods.is_empty() || football.is_some()).then_some(GameProgression {
        periods,
        football,
        state: None,
    });
    let offset = source_plays.len().saturating_sub(MAX_GAME_PLAYS);
    let mut seen = BTreeSet::new();
    let plays: Vec<Play> = source_plays
        .into_iter()
        .skip(offset)
        .filter_map(|value| {
            let text = bounded_text(
                value
                    .text
                    .or_else(|| value.r#type.and_then(|kind| kind.text)),
                2048,
            )?;
            if !valid_id(&value.id) || !seen.insert(value.id.clone()) {
                return None;
            }
            Some(Play {
                id: value.id,
                text,
                period: value
                    .period
                    .and_then(|value| value.number)
                    .filter(|value| (0..=50).contains(value)),
                clock: bounded_text(value.clock.and_then(|value| value.display_value), 64),
                home_score: value.home_score.map(|value| value.to_string()),
                away_score: value.away_score.map(|value| value.to_string()),
                scoring: value.scoring_play == Some(true),
                team_id: value
                    .team
                    .map(|value| value.id)
                    .filter(|id| id == &expected.home_id || id == &expected.away_id),
            })
        })
        .collect();
    // A play can be repeated in an adjacent drive. Use the newest group's
    // membership and only reference plays emitted in the bounded event detail.
    for drive in drives.iter_mut().rev() {
        drive.play_ids.retain(|id| seen.remove(id));
    }
    drives.retain(|drive| !drive.play_ids.is_empty());
    let event = Event {
        id: expected.id.clone(),
        league: league.into(),
        name: expected.name.clone(),
        short_name: expected.short_name.clone(),
        date: expected.date.clone(),
        venue: expected.venue.clone(),
        // The selection is caller input. Provider names alone do not establish
        // regional carriage, account access or permission to play a stream.
        broadcasts: Vec::new(),
        status: EventStatus {
            state: competition.status.r#type.state,
            detail: competition.status.r#type.detail,
            period: competition.status.period,
            clock: competition.status.display_clock,
        },
        home,
        away,
        stats,
        plays,
    };
    let mut data = EventDetail {
        event,
        players: Vec::new(),
        progression,
        drives,
        capability: None,
        coverage: None,
    };
    state::enrich_for_competition(&raw, &mut data, now, sport, slug)?;
    Ok(Feed {
        schema: 1,
        provider: "ESPN".into(),
        fetched_at: utc_timestamp(now)?,
        stale: false,
        league: league.into(),
        data,
    })
}

fn football_drives(
    data: Option<Drives>,
    expected: &Selection,
) -> (Vec<ProviderPlay>, Vec<FootballDrive>) {
    let Some(data) = data else {
        return Default::default();
    };
    let mut seen = BTreeSet::new();
    let newest: Vec<_> = data
        .previous
        .unwrap_or_default()
        .into_iter()
        .chain(data.current)
        .rev()
        .filter(|drive| drive.plays.as_ref().is_some_and(|plays| !plays.is_empty()))
        .take(MAX_FOOTBALL_DRIVES)
        .filter(|drive| {
            drive
                .id
                .as_ref()
                .filter(|id| valid_id(id))
                .is_none_or(|id| seen.insert(id.clone()))
        })
        .collect();
    let mut plays = Vec::new();
    let mut drives = Vec::new();
    for drive in newest.into_iter().rev() {
        let drive_plays = drive.plays.unwrap_or_default();
        if let Some(id) = drive.id.filter(|id| valid_id(id)) {
            let start = drive_plays.len().saturating_sub(MAX_GAME_PLAYS);
            let play_ids = drive_plays[start..]
                .iter()
                .filter(|play| valid_id(&play.id))
                .map(|play| play.id.clone())
                .collect();
            drives.push(FootballDrive {
                id,
                team_id: drive
                    .team
                    .map(|team| team.id)
                    .filter(|id| id == &expected.home_id || id == &expected.away_id),
                description: bounded_text(drive.description, 240),
                result: bounded_text(drive.display_result, 64),
                scoring: drive.is_score,
                play_ids,
            });
        }
        plays.extend(drive_plays);
    }
    // When adjacent drive snapshots repeat a play, its newest payload must
    // agree with the newest drive membership selected by the caller.
    let mut seen_plays = BTreeSet::new();
    plays.reverse();
    plays.retain(|play| seen_plays.insert(play.id.clone()));
    plays.reverse();
    (plays, drives)
}

fn bounded_text(value: Option<String>, limit: usize) -> Option<String> {
    value.filter(|text| {
        !text.trim().is_empty() && text.len() <= limit && !text.chars().any(char::is_control)
    })
}

fn line_score(entry: &ProviderCompetitor, index: usize) -> Option<String> {
    entry
        .linescores
        .get(index)?
        .display_value
        .as_ref()
        .filter(|value| !value.is_empty() && value.len() <= 8)
        .cloned()
}

impl PlayEnd {
    fn position(&self, expected: &Selection) -> Option<FootballPosition> {
        let team = &self.team.as_ref()?.id;
        let yards = u8::try_from(self.yards_to_endzone?)
            .ok()
            .filter(|yards| *yards <= 100)?;
        let label = self
            .down_distance_text
            .as_ref()
            .filter(|label| !label.is_empty() && label.len() <= 64)?;
        let first_down = self
            .down
            .filter(|down| (1..=4).contains(down))
            .and(self.distance)
            .and_then(|distance| u8::try_from(distance).ok())
            .filter(|distance| *distance > 0)
            .and_then(|yards_to_gain| {
                yards
                    .checked_sub(yards_to_gain)
                    .map(|yards_to_endzone| FirstDown {
                        yards_to_gain,
                        yards_to_endzone,
                    })
            });
        (team == &expected.home_id || team == &expected.away_id).then(|| FootballPosition {
            possession_team_id: team.clone(),
            yards_to_endzone: yards,
            down_and_distance: label.clone(),
            first_down,
        })
    }
}

fn flattened_stats(rows: &[Stat]) -> Vec<(String, String, Option<String>)> {
    let mut result = Vec::new();
    for row in rows.iter().take(64) {
        if row.name.is_empty() || row.name.len() > 96 || row.name.chars().any(char::is_control) {
            continue;
        }
        if let Some(children) = &row.stats {
            for child in children.iter().take(128) {
                if child.name.is_empty()
                    || child.name.len() > 96
                    || child.name.chars().any(char::is_control)
                {
                    continue;
                }
                let name = format!("{}.{}", row.name, child.name);
                let label = bounded_text(
                    child.label.clone().or_else(|| child.display_name.clone()),
                    160,
                )
                .unwrap_or_else(|| name.clone());
                result.push((name, label, bounded_text(child.display_value.clone(), 128)));
                if result.len() >= 512 {
                    return result;
                }
            }
        } else {
            let label = bounded_text(row.label.clone().or_else(|| row.display_name.clone()), 160)
                .unwrap_or_else(|| row.name.clone());
            result.push((
                row.name.clone(),
                label,
                bounded_text(row.display_value.clone(), 128),
            ));
        }
    }
    result
}
