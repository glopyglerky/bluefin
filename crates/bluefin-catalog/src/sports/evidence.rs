//! Exact sports coverage evidence. Listings never grant playback authority.
use super::*;
use alloc::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventIdentity {
    pub provider_id: String,
    pub league: String,
    pub id: String,
    pub home_id: String,
    pub away_id: String,
}
impl EventIdentity {
    pub fn from_event(event: &Event) -> Self {
        Self {
            provider_id: "espn".into(),
            league: event.league.clone(),
            id: event.id.clone(),
            home_id: event.home.team.id.clone(),
            away_id: event.away.team.id.clone(),
        }
    }
    pub fn valid(&self) -> bool {
        self.provider_id == "espn"
            && path(&self.league).is_some()
            && valid_id(&self.id)
            && valid_id(&self.home_id)
            && valid_id(&self.away_id)
            && self.home_id != self.away_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompetitionCapability {
    pub provider_id: String,
    pub competition: String,
    pub sport: String,
    pub scoreboard: bool,
    pub details: bool,
    pub standings: bool,
    pub play_by_play: String,
    pub data_authorization: String,
    pub terms_url: String,
}
pub fn competition_capability(league: &str) -> Option<CompetitionCapability> {
    let sport = path(league)?.split('/').next()?;
    Some(CompetitionCapability {
        provider_id: "espn".into(),
        competition: league.into(),
        sport: sport.into(),
        scoreboard: true,
        details: true,
        standings: true,
        play_by_play: "whenProvided".into(),
        data_authorization: "operatorEvidenceRequired".into(),
        terms_url: "https://disneytermsofuse.com/english/".into(),
    })
}
pub fn competition_capabilities() -> Vec<CompetitionCapability> {
    ["nhl", "nfl", "nba", "mlb", "wnba", "epl", "mls"]
        .into_iter()
        .filter_map(competition_capability)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventCoverage {
    pub event: EventIdentity,
    pub source_url: String,
    pub observed_at: String,
    pub offers: Vec<BroadcastEvidence>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BroadcastEvidence {
    pub id: String,
    pub broadcaster: String,
    pub medium: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub market: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported_country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub territory: String,
    pub carriage: String,
    pub entitlement: String,
    pub playback: String,
    pub source_url: String,
}

/// Extract only broadcasts in the provider's exact event header. Region is
/// retained as a reported locale, never as evidence of a territorial license.
pub(super) fn provider_coverage(raw: &Value, event: &Event, now: u64) -> Result<EventCoverage> {
    let identity = EventIdentity::from_event(event);
    if !identity.valid() {
        return Err(err("Invalid sports event identity"));
    }
    let provider_path = path(&event.league).ok_or_else(|| err("Unsupported sports league"))?;
    let mut seen = BTreeSet::new();
    let mut offers = Vec::new();
    for value in raw["header"]["competitions"][0]["broadcasts"]
        .as_array()
        .into_iter()
        .flatten()
        .take(32)
    {
        let Some(broadcaster) = bounded(&value["media"]["shortName"], 160) else {
            continue;
        };
        let medium = match value["type"]["shortName"]
            .as_str()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("tv" | "television") => "television",
            Some("radio") => "radio",
            Some("streaming" | "internet" | "online") => "online",
            _ => "unknown",
        };
        let market = bounded(&value["market"]["type"], 64);
        let reported_country = value["region"]
            .as_str()
            .filter(|value| value.len() == 2 && value.bytes().all(|b| b.is_ascii_alphabetic()))
            .map(str::to_ascii_uppercase);
        let language = bounded(&value["lang"], 16);
        let key = (
            broadcaster.clone(),
            medium,
            market.clone(),
            reported_country.clone(),
            language.clone(),
        );
        if !seen.insert(key) {
            continue;
        }
        offers.push(BroadcastEvidence {
            id: format!(
                "espn:{}:{}:broadcast:{}",
                event.league,
                event.id,
                offers.len()
            ),
            broadcaster,
            medium: medium.into(),
            market,
            reported_country,
            language,
            territory: "unverified".into(),
            carriage: "providerListing".into(),
            entitlement: "unknown".into(),
            playback: "sourceOnly".into(),
            source_url: event_source_url(event)?,
        });
    }
    Ok(EventCoverage {
        event: identity,
        source_url: format!(
            "https://site.api.espn.com/apis/site/v2/sports/{provider_path}/summary?event={}",
            event.id
        ),
        observed_at: utc_timestamp(now)?,
        offers,
    })
}
fn event_source_url(event: &Event) -> Result<String> {
    let prefix = match event.league.as_str() {
        "nhl" | "nfl" | "nba" | "mlb" | "wnba" => format!("{}/game", event.league),
        "epl" | "mls" => "soccer/match".into(),
        _ => return Err(err("Unsupported sports league")),
    };
    Ok(format!(
        "https://www.espn.com/{prefix}/_/gameId/{}",
        event.id
    ))
}
pub(super) fn bounded(value: &Value, limit: usize) -> Option<String> {
    value
        .as_str()
        .filter(|text| {
            !text.trim().is_empty() && text.len() <= limit && !text.chars().any(char::is_control)
        })
        .map(str::to_owned)
}

/// A current connected guide listing is useful before any external source,
/// but name/time matching does not prove that it carries this exact event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideCoverage {
    pub provenance: String,
    pub item_id: String,
    pub channel_id: String,
    pub medium: String,
    pub event_match: String,
    pub territory: String,
    pub carriage: String,
    pub entitlement: String,
    pub playback: String,
    pub requires_fresh_plan: bool,
}
pub fn connected_guide_evidence(item_id: String, channel_id: String) -> GuideCoverage {
    GuideCoverage {
        provenance: "currentAuthorizedGuide".into(),
        item_id,
        channel_id,
        medium: "unknown".into(),
        event_match: "unverified".into(),
        territory: "unverified".into(),
        carriage: "connectedGuide".into(),
        entitlement: "requiresPlaybackCheck".into(),
        playback: "checkConnectedChannel".into(),
        requires_fresh_plan: true,
    }
}

/// Presentation evidence from the current source owner. This type intentionally
/// contains no stream URL, bearer token or grant. Its decision cannot be used
/// instead of the source's ordinary fresh playback authorization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedCoverageEvidence {
    pub event: EventIdentity,
    pub country: String,
    pub medium: String,
    pub observed_at_unix: u64,
    pub expires_at_unix: u64,
    pub account_generation: String,
    pub channel_id: String,
    pub entitlement_verified: bool,
    pub playback_supported: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageAssessment {
    pub action: String,
    pub reason: String,
    pub requires_fresh_plan: bool,
}
pub fn assess_connected_coverage(
    selected: &EventIdentity,
    country: &str,
    account_generation: &str,
    now: u64,
    evidence: &ConnectedCoverageEvidence,
) -> CoverageAssessment {
    let reason = if !selected.valid() || evidence.event != *selected {
        "differentEvent"
    } else if country.len() != 2
        || !country.bytes().all(|b| b.is_ascii_uppercase())
        || evidence.country != country
    {
        "territoryUnverified"
    } else if account_generation.is_empty()
        || account_generation.len() > 128
        || evidence.account_generation != account_generation
    {
        "differentAccount"
    } else if evidence.observed_at_unix > now
        || now.saturating_sub(evidence.observed_at_unix) > 300
        || evidence.expires_at_unix <= now
        || evidence.expires_at_unix > evidence.observed_at_unix.saturating_add(300)
    {
        "expiredEvidence"
    } else if evidence.channel_id.is_empty()
        || evidence.channel_id.len() > 128
        || evidence.channel_id.chars().any(char::is_control)
    {
        "invalidChannel"
    } else if !matches!(evidence.medium.as_str(), "television" | "radio" | "online") {
        "unknownMedium"
    } else if !evidence.entitlement_verified {
        "entitlementUnverified"
    } else if !evidence.playback_supported {
        "playbackUnsupported"
    } else {
        "currentConnectedEvidence"
    };
    CoverageAssessment {
        action: if reason == "currentConnectedEvidence" {
            "requestConnectedPlayback"
        } else {
            "checkSource"
        }
        .into(),
        reason: reason.into(),
        requires_fresh_plan: true,
    }
}
