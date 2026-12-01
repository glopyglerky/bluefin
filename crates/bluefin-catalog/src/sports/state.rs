//! Bounded enrichment from the same exact provider event already normalized.
use super::evidence::{bounded, provider_coverage};
use super::*;

/// Reused by standalone and authenticated adapters. This enriches display
/// evidence only and neither selects a stream nor changes account authority.
pub fn enrich_event_detail(raw: &Value, detail: &mut EventDetail, now: u64) -> Result<()> {
    let provider = path(&detail.event.league).ok_or_else(|| err("Unsupported sports league"))?;
    let (sport, slug) = provider
        .split_once('/')
        .ok_or_else(|| err("Unsupported sports league"))?;
    enrich_for_competition(raw, detail, now, sport, slug)
}
pub(super) fn enrich_for_competition(
    raw: &Value,
    detail: &mut EventDetail,
    now: u64,
    sport: &str,
    slug: &str,
) -> Result<()> {
    let event = &detail.event;
    let key = discovery::CompetitionKey::parse(&event.league)?;
    if key.sport != sport
        || key.slug != slug
        || !valid_id(&event.id)
        || !valid_id(&event.home.team.id)
        || !valid_id(&event.away.team.id)
        || event.home.team.id == event.away.team.id
        || raw["header"]["id"].as_str() != Some(event.id.as_str())
        || raw["header"]["league"]["slug"].as_str() != Some(slug)
    {
        return Err(err("Public sports response identifies a different game"));
    }
    let competition = &raw["header"]["competitions"][0];
    let competitors = competition["competitors"]
        .as_array()
        .filter(|rows| rows.len() == 2)
        .ok_or_else(|| err("Invalid sports competitors"))?;
    for (side, expected) in [("home", &event.home.team.id), ("away", &event.away.team.id)] {
        let rows: Vec<_> = competitors
            .iter()
            .filter(|row| row["homeAway"] == side)
            .collect();
        if rows.len() != 1 || rows[0]["team"]["id"].as_str() != Some(expected.as_str()) {
            return Err(err("Public sports response identifies different teams"));
        }
    }
    let coverage = if path(&event.league).is_some() {
        Some(provider_coverage(raw, event, now)?)
    } else {
        None
    };
    if matches!(sport, "baseball" | "soccer") {
        detail.event.plays = provider_plays(raw, &detail.event, sport);
    }
    if sport == "baseball" {
        let mut metrics = baseball_metrics(raw, &detail.event);
        let names: Vec<_> = metrics.iter().map(|stat| stat.name.clone()).collect();
        metrics.extend(
            detail
                .event
                .stats
                .iter()
                .filter(|stat| !names.contains(&stat.name))
                .cloned(),
        );
        metrics.truncate(50);
        detail.event.stats = metrics;
    }
    let event = &detail.event;
    detail.capability = competition_capability(&event.league);
    detail.coverage = coverage;
    let state = game_state(raw, event, sport);
    if let Some(progression) = detail.progression.as_mut() {
        progression.state = Some(state);
    } else {
        let home = competitors.iter().find(|row| row["homeAway"] == "home");
        let away = competitors.iter().find(|row| row["homeAway"] == "away");
        let home = home.and_then(|row| row["linescores"].as_array());
        let away = away.and_then(|row| row["linescores"].as_array());
        let count = home
            .map_or(0, Vec::len)
            .max(away.map_or(0, Vec::len))
            .min(50);
        let periods = (0..count)
            .map(|index| PeriodScore {
                home: home
                    .and_then(|rows| rows.get(index))
                    .and_then(|row| bounded(&row["displayValue"], 8)),
                away: away
                    .and_then(|rows| rows.get(index))
                    .and_then(|row| bounded(&row["displayValue"], 8)),
            })
            .collect();
        detail.progression = Some(GameProgression {
            periods,
            football: None,
            state: Some(state),
        });
    }
    Ok(())
}

fn game_state(raw: &Value, event: &Event, sport: &str) -> SportState {
    let phase = event
        .status
        .state
        .as_deref()
        .filter(|value| matches!(*value, "pre" | "in" | "post"))
        .unwrap_or("unknown");
    let possession: Vec<_> = raw["header"]["competitions"][0]["competitors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|value| value["possession"].as_bool() == Some(true))
        .filter_map(|value| value["team"]["id"].as_str())
        .filter(|id| *id == event.home.team.id || *id == event.away.team.id)
        .collect();
    let possession_team_id = (phase == "in" && possession.len() == 1).then(|| possession[0].into());
    let latest_play = event
        .plays
        .last()
        .filter(|play| {
            valid_id(&play.id)
                && !play.text.is_empty()
                && play.text.len() <= 2048
                && !play.text.chars().any(char::is_control)
                && play
                    .team_id
                    .as_ref()
                    .is_none_or(|id| id == &event.home.team.id || id == &event.away.team.id)
        })
        .cloned();
    let keys: &[&str] = match sport {
        "hockey" => &[
            "shotsTotal",
            "powerPlayGoals",
            "powerPlayOpportunities",
            "faceoffPercent",
            "penaltyMinutes",
        ],
        "basketball" => &[
            "fieldGoalPct",
            "threePointFieldGoalPct",
            "totalRebounds",
            "assists",
            "turnovers",
            "fouls",
        ],
        "baseball" => &[
            "batting.runs",
            "batting.hits",
            "batting.homeRuns",
            "fielding.errors",
        ],
        "soccer" => &[
            "possessionPct",
            "totalShots",
            "shotsOnTarget",
            "wonCorners",
            "yellowCards",
            "redCards",
        ],
        "football" => &[
            "totalYards",
            "netPassingYards",
            "rushingYards",
            "turnovers",
            "possessionTime",
        ],
        _ => &[],
    };
    let metrics = keys
        .iter()
        .filter_map(|key| event.stats.iter().find(|stat| stat.name == *key))
        .filter(|stat| stat.home.is_some() || stat.away.is_some())
        .cloned()
        .collect();
    let baseball = (sport == "baseball")
        .then(|| {
            latest_play
                .as_ref()
                .and_then(|play| baseball(raw, &play.id))
        })
        .flatten();
    SportState {
        sport: sport.into(),
        phase: phase.into(),
        possession_team_id,
        latest_play,
        metrics,
        baseball,
    }
}

fn count(value: &Value, max: u8) -> Option<u8> {
    value
        .as_u64()
        .and_then(|value| u8::try_from(value).ok())
        .filter(|value| *value <= max)
}
fn occupied(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(value) => Some(*value),
        Value::Object(_) if value["athlete"]["id"].as_str().is_some_and(valid_id) => Some(true),
        // Missing/null/invalid runner evidence is unknown, not an empty base.
        _ => None,
    }
}
fn baseball(raw: &Value, id: &str) -> Option<BaseballState> {
    let play = raw["plays"]
        .as_array()?
        .iter()
        .rev()
        .take(1000)
        .find(|play| play["id"].as_str() == Some(id))?;
    let inning = count(&play["period"]["number"], 50).filter(|value| *value > 0);
    let half = play["period"]["type"]
        .as_str()
        .map(str::to_ascii_lowercase)
        .filter(|value| matches!(value.as_str(), "top" | "bottom"));
    let value = BaseballState {
        play_id: id.into(),
        inning,
        half,
        balls: count(&play["resultCount"]["balls"], 4),
        strikes: count(&play["resultCount"]["strikes"], 3),
        outs: count(&play["outs"], 3),
        on_first: occupied(&play["onFirst"]),
        on_second: occupied(&play["onSecond"]),
        on_third: occupied(&play["onThird"]),
    };
    (value.inning.is_some()
        || value.half.is_some()
        || value.balls.is_some()
        || value.strikes.is_some()
        || value.outs.is_some()
        || value.on_first.is_some()
        || value.on_second.is_some()
        || value.on_third.is_some())
    .then_some(value)
}

fn provider_plays(raw: &Value, event: &Event, sport: &str) -> Vec<Play> {
    let rows = if sport == "soccer" {
        raw["keyEvents"]
            .as_array()
            .filter(|rows| !rows.is_empty())
            .or_else(|| raw["plays"].as_array())
    } else {
        raw["plays"].as_array()
    };
    let Some(rows) = rows else {
        return Vec::new();
    };
    let mut seen = BTreeSet::new();
    rows.iter()
        .skip(rows.len().saturating_sub(1000))
        .filter_map(|value| {
            let id = value["id"].as_str().filter(|id| valid_id(id))?;
            if !seen.insert(id.to_owned()) {
                return None;
            }
            let text =
                bounded(&value["text"], 2048).or_else(|| bounded(&value["type"]["text"], 2048))?;
            Some(Play {
                id: id.into(),
                text,
                period: value["period"]["number"]
                    .as_i64()
                    .and_then(|value| i32::try_from(value).ok())
                    .filter(|value| (0..=50).contains(value)),
                clock: bounded(&value["clock"]["displayValue"], 64),
                home_score: value["homeScore"].as_i64().map(|value| value.to_string()),
                away_score: value["awayScore"].as_i64().map(|value| value.to_string()),
                scoring: value["scoringPlay"].as_bool() == Some(true),
                team_id: value["team"]["id"]
                    .as_str()
                    .filter(|id| *id == event.home.team.id || *id == event.away.team.id)
                    .map(str::to_owned),
            })
        })
        .collect()
}
fn baseball_metrics(raw: &Value, event: &Event) -> Vec<EventStat> {
    let Some(teams) = raw["boxscore"]["teams"].as_array() else {
        return Vec::new();
    };
    let value = |team_id: &str, group: &str, name: &str| -> Option<&Value> {
        let team = teams
            .iter()
            .take(16)
            .find(|value| value["team"]["id"] == team_id)?;
        let groups = team["statistics"].as_array()?;
        let group = groups
            .iter()
            .take(16)
            .find(|value| value["name"] == group)?;
        group["stats"]
            .as_array()?
            .iter()
            .take(128)
            .find(|value| value["name"] == name)
    };
    [
        ("batting", "runs"),
        ("batting", "hits"),
        ("batting", "homeRuns"),
        ("fielding", "errors"),
    ]
    .into_iter()
    .filter_map(|(group, name)| {
        let home = value(&event.home.team.id, group, name)?;
        let away = value(&event.away.team.id, group, name)?;
        Some(EventStat {
            name: format!("{group}.{name}"),
            label: bounded(&home["displayName"], 160).unwrap_or_else(|| name.into()),
            home: bounded(&home["displayValue"], 128),
            away: bounded(&away["displayValue"], 128),
        })
    })
    .collect()
}
