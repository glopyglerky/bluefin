//! Portable provider feed values; account preferences are a separate contract.
use alloc::{string::String, vec::Vec};
use serde::{Deserialize, Serialize};

/// Common metadata for a public view of public provider data.
/// Favorites and local playback authorization remain separate account state.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feed<T> {
    pub schema: u32,
    pub provider: String,
    pub fetched_at: String,
    pub stale: bool,
    pub league: String,
    #[serde(flatten)]
    pub data: T,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scoreboard {
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventDetail {
    pub event: Event,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<super::evidence::CompetitionCapability>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<super::evidence::EventCoverage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub players: Vec<EventPlayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progression: Option<GameProgression>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drives: Vec<FootballDrive>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameProgression {
    pub periods: Vec<PeriodScore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub football: Option<FootballPosition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SportState>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeriodScore {
    pub away: Option<String>,
    pub home: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FootballPosition {
    pub possession_team_id: String,
    pub yards_to_endzone: u8,
    pub down_and_distance: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_down: Option<FirstDown>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstDown {
    pub yards_to_gain: u8,
    pub yards_to_endzone: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FootballDrive {
    pub id: String,
    pub team_id: Option<String>,
    pub description: Option<String>,
    pub result: Option<String>,
    pub scoring: Option<bool>,
    pub play_ids: Vec<String>,
}

/// A participant supplied by the score provider for this exact game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventPlayer {
    pub id: String,
    pub name: String,
    pub team_id: String,
    pub follow_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Standings {
    pub groups: Vec<StandingsGroup>,
}

/// Provider team identity. Logo is a same-origin proxy path or a public catalog PNG
/// validated by the provider adapter; an arbitrary provider URL is not accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    pub id: String,
    pub name: String,
    pub short_name: Option<String>,
    pub abbreviation: Option<String>,
    pub logo: Option<String>,
    /// Six hexadecimal RGB digits without a leading hash, if supplied.
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Competitor {
    #[serde(flatten)]
    pub team: Team,
    pub score: Option<String>,
    pub record: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventStatus {
    pub state: Option<String>,
    pub detail: Option<String>,
    pub period: Option<i32>,
    pub clock: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub league: String,
    pub name: String,
    pub short_name: Option<String>,
    pub date: Option<String>,
    pub status: EventStatus,
    pub home: Competitor,
    pub away: Competitor,
    pub venue: Option<String>,
    pub broadcasts: Vec<String>,
    pub stats: Vec<EventStat>,
    pub plays: Vec<Play>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventStat {
    pub name: String,
    pub label: String,
    pub home: Option<String>,
    pub away: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Play {
    pub id: String,
    pub text: String,
    pub period: Option<i32>,
    pub clock: Option<String>,
    pub home_score: Option<String>,
    pub away_score: Option<String>,
    pub scoring: bool,
    pub team_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandingsGroup {
    pub id: String,
    pub name: String,
    pub entries: Vec<Standing>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Standing {
    pub team: Team,
    /// Only an explicit provider rank/seed; never inferred from array position.
    pub rank: Option<i32>,
    /// Original provider stat names and displayed values, including missing keys.
    pub stats: alloc::collections::BTreeMap<String, String>,
}

/// Latest bounded provider state. Coordinates and unsupplied values are not inferred.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SportState {
    pub sport: String,
    pub phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub possession_team_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_play: Option<Play>,
    pub metrics: Vec<EventStat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseball: Option<BaseballState>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BaseballState {
    /// Exact provider play that supplied these counts, not an inferred wall clock.
    pub play_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inning: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub half: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub balls: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strikes: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outs: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_first: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_second: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_third: Option<bool>,
}
