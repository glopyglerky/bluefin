//! Provider-discovered sports and typed contests. No caller URL or media authority.
use super::{Result, err, timestamp, utc_timestamp, valid_date};
use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use base64_022::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2_010::{Digest, Sha256};
use url::Url;

mod normalize;
mod summary;
#[cfg(test)]
mod tests;

pub const PAGE_SIZE: usize = 20;
pub const MAX_PARTICIPANTS: usize = 512;
pub const MAX_CONTESTS: usize = 512;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
pub const OPERATIONS: [&str; 5] = [
    "publicSportsDirectory",
    "publicSportsCompetitionInfo",
    "publicSportsCompetition",
    "publicSportsEventContests",
    "publicSportsContest",
];
pub fn operation(value: &str) -> bool {
    OPERATIONS.contains(&value)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompetitionKey {
    pub sport: String,
    pub slug: String,
}
impl CompetitionKey {
    pub fn parse(value: &str) -> Result<Self> {
        let expanded = match value {
            "nhl" => "espn:hockey:nhl",
            "nfl" => "espn:football:nfl",
            "nba" => "espn:basketball:nba",
            "mlb" => "espn:baseball:mlb",
            "wnba" => "espn:basketball:wnba",
            "epl" => "espn:soccer:eng.1",
            "mls" => "espn:soccer:usa.1",
            _ => value,
        };
        let parts = expanded.split(':').collect::<Vec<_>>();
        if parts.len() != 3 || parts[0] != "espn" || !slug(parts[1], false) || !slug(parts[2], true)
        {
            return Err(err("Invalid provider competition identity"));
        }
        Ok(Self {
            sport: parts[1].into(),
            slug: parts[2].into(),
        })
    }
    pub fn id(&self) -> String {
        format!("espn:{}:{}", self.sport, self.slug)
    }
    pub fn path(&self) -> String {
        format!("{}/{}", self.sport, self.slug)
    }
    pub fn legacy(&self) -> Option<&'static str> {
        match (self.sport.as_str(), self.slug.as_str()) {
            ("hockey", "nhl") => Some("nhl"),
            ("football", "nfl") => Some("nfl"),
            ("basketball", "nba") => Some("nba"),
            ("baseball", "mlb") => Some("mlb"),
            ("basketball", "wnba") => Some("wnba"),
            ("soccer", "eng.1") => Some("epl"),
            ("soccer", "usa.1") => Some("mls"),
            _ => None,
        }
    }
    pub fn metadata_url(&self) -> String {
        format!(
            "https://sports.core.api.espn.com/v2/sports/{}/leagues/{}?lang=en&region=us",
            self.sport, self.slug
        )
    }
}

/// A participant identity is distinct from a Bluefin account and carries no playback grant.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FollowTarget {
    pub competition_id: String,
    pub participant_kind: String,
    pub participant_id: String,
}
impl FollowTarget {
    pub fn valid(&self) -> bool {
        CompetitionKey::parse(&self.competition_id).is_ok_and(|v| v.id() == self.competition_id)
            && matches!(
                self.participant_kind.as_str(),
                "team" | "athlete" | "roster"
            )
            && identifier(&self.participant_id)
    }
    pub fn matches(&self, competition: &CompetitionKey, contest: &Value) -> bool {
        self.valid()
            && self.competition_id == competition.id()
            && contest["participants"].as_array().is_some_and(|entries| {
                entries.iter().any(|p| {
                    (p["id"].as_str() == Some(self.participant_id.as_str())
                        && p["kind"].as_str() == Some(self.participant_kind.as_str()))
                        || (self.participant_kind == "athlete"
                            && p["kind"] == "roster"
                            && p["members"].as_array().is_some_and(|members| {
                                members
                                    .iter()
                                    .any(|m| m["id"].as_str() == Some(self.participant_id.as_str()))
                            }))
                })
            })
    }
}
/// Legacy installation scopes remain readable; new scopes should persist the typed target.
pub fn legacy_follow_target(key: &str) -> Option<FollowTarget> {
    let (league, id) = key.strip_prefix("espn:")?.split_once(':')?;
    if !super::valid_id(id) {
        return None;
    }
    let competition = CompetitionKey::parse(league).ok()?;
    competition.legacy()?;
    Some(FollowTarget {
        competition_id: competition.id(),
        participant_kind: "team".into(),
        participant_id: id.into(),
    })
}

pub fn summary_supported(key: &CompetitionKey) -> bool {
    matches!(
        key.sport.as_str(),
        "football" | "basketball" | "baseball" | "hockey" | "soccer"
    )
}
fn slug(value: &str, dotted: bool) -> bool {
    (1..=64).contains(&value.len())
        && value.bytes().all(|b| {
            b.is_ascii_lowercase()
                || b.is_ascii_digit()
                || b == b'-'
                || (dotted && (b == b'.' || b == b'_'))
        })
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && !value.contains("..")
        && !value.ends_with('.')
}
fn identifier(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn text(value: &Value, max: usize) -> Option<String> {
    let s = value.as_str()?;
    (!s.is_empty() && s.len() <= max && !s.chars().any(char::is_control)).then(|| s.into())
}
fn scalar(value: &Value, max: usize) -> Option<String> {
    text(value, max).or_else(|| match value {
        Value::Number(n) => Some(n.to_string()).filter(|v| v.len() <= max),
        _ => None,
    })
}
fn digest(values: &[String]) -> String {
    let mut sha = Sha256::new();
    for value in values {
        sha.update((value.len() as u64).to_be_bytes());
        sha.update(value.as_bytes());
    }
    format!("{:x}", sha.finalize())
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    version: u8,
    scope: String,
    offset: usize,
    fingerprint: Option<String>,
}
impl Cursor {
    fn encode(&self) -> String {
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).expect("cursor serialization"))
    }
    fn decode(raw: &str, scope: &str) -> Result<Self> {
        if raw.len() > 1024 {
            return Err(err("Invalid sports continuation"));
        }
        let bytes = URL_SAFE_NO_PAD
            .decode(raw)
            .map_err(|_| err("Invalid sports continuation"))?;
        let value: Self =
            serde_json::from_slice(&bytes).map_err(|_| err("Invalid sports continuation"))?;
        if value.version != 1
            || value.scope != scope
            || value.encode() != raw
            || value.offset > 100_000
            || value.fingerprint.as_ref().is_some_and(|v| {
                v.len() != 64
                    || !v
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
        {
            return Err(err("Invalid sports continuation"));
        }
        Ok(value)
    }
}
#[derive(Clone)]
pub struct Request {
    operation: String,
    sport: Option<String>,
    competition: Option<CompetitionKey>,
    detail: bool,
    date: Option<String>,
    event_id: Option<String>,
    contest_id: Option<String>,
    participants: Option<Vec<String>>,
    cursor: Option<Cursor>,
    scope: String,
}
impl Request {
    pub fn parse(input: &Value) -> Result<Self> {
        if input.to_string().len() > 16 * 1024 {
            return Err(err("Invalid sports discovery request"));
        }
        let map = input
            .as_object()
            .ok_or_else(|| err("Invalid sports discovery request"))?;
        let op = input["operation"]
            .as_str()
            .ok_or_else(|| err("Missing sports operation"))?;
        let fields: &[&str] = match op {
            "publicSportsDirectory" => &["sport", "cursor"],
            "publicSportsCompetitionInfo" => &["competitionId"],
            "publicSportsCompetition" => &["competitionId", "date", "cursor"],
            "publicSportsEventContests" => &["competitionId", "date", "eventId", "cursor"],
            "publicSportsContest" => &[
                "competitionId",
                "date",
                "eventId",
                "contestId",
                "participantIds",
                "cursor",
                "detail",
            ],
            _ => return Err(err("Unsupported sports discovery operation")),
        };
        if map.keys().any(|key| {
            !matches!(key.as_str(), "operation" | "relayAllowlist")
                && !fields.contains(&key.as_str())
        }) {
            return Err(err(
                "Public sports discovery does not accept account or transport fields",
            ));
        }
        if let Some(relays) = map.get("relayAllowlist")
            && !relays
                .as_array()
                .is_some_and(|v| v.len() <= 16 && v.iter().all(|v| text(v, 1024).is_some()))
        {
            return Err(err("Invalid native relay decoration"));
        }
        let optional = |name: &str| -> Result<Option<String>> {
            match map.get(name) {
                None => Ok(None),
                Some(v) => text(v, 1024)
                    .map(Some)
                    .ok_or_else(|| err("Invalid sports selector")),
            }
        };
        let detail = map
            .get("detail")
            .map(|v| v.as_bool().ok_or_else(|| err("Invalid detail selector")))
            .transpose()?
            .unwrap_or(false);
        let sport = optional("sport")?;
        if sport.as_deref().is_some_and(|v| !slug(v, false)) {
            return Err(err("Invalid sport identity"));
        }
        let competition = optional("competitionId")?
            .map(|v| CompetitionKey::parse(&v))
            .transpose()?;
        let date = optional("date")?;
        let event_id = optional("eventId")?;
        let contest_id = optional("contestId")?;
        for id in [&event_id, &contest_id].into_iter().flatten() {
            if !identifier(id) {
                return Err(err("Invalid event or contest identity"));
            }
        }
        if op != "publicSportsDirectory" && competition.is_none() {
            return Err(err("Missing competition identity"));
        }
        if !matches!(op, "publicSportsDirectory" | "publicSportsCompetitionInfo")
            && !date.as_deref().is_some_and(valid_date)
        {
            return Err(err("Invalid sports date"));
        }
        if matches!(op, "publicSportsEventContests" | "publicSportsContest") && event_id.is_none() {
            return Err(err("Missing event identity"));
        }
        if op == "publicSportsContest" && contest_id.is_none() {
            return Err(err("Missing contest identity"));
        }
        let participants = map
            .get("participantIds")
            .map(|v| {
                let a = v
                    .as_array()
                    .ok_or_else(|| err("Invalid expected participants"))?;
                let ids = a
                    .iter()
                    .map(|v| {
                        v.as_str()
                            .filter(|v| identifier(v))
                            .map(String::from)
                            .ok_or_else(|| err("Invalid expected participants"))
                    })
                    .collect::<Result<Vec<_>>>()?;
                if ids.len() != 2 || ids[0] == ids[1] {
                    return Err(err("Select the two exact match participants"));
                }
                Ok(ids)
            })
            .transpose()?;
        if detail
            && (!competition.as_ref().is_some_and(summary_supported)
                || event_id != contest_id
                || !event_id.as_deref().is_some_and(super::valid_id)
                || participants
                    .as_ref()
                    .is_none_or(|ids| ids.iter().any(|id| !super::valid_id(id))))
        {
            return Err(err(
                "Detailed summary is not supported for this contest format",
            ));
        }
        let scope = json!([
            op,
            sport,
            competition.as_ref().map(CompetitionKey::id),
            date,
            event_id,
            contest_id,
            participants,
            detail
        ])
        .to_string();
        let cursor = optional("cursor")?
            .map(|v| Cursor::decode(&v, &scope))
            .transpose()?;
        if op == "publicSportsDirectory"
            && cursor
                .as_ref()
                .is_some_and(|v| v.offset == 0 || v.offset > 5000 || v.fingerprint.is_some())
        {
            return Err(err("Invalid sports directory continuation"));
        }
        Ok(Self {
            operation: op.into(),
            sport,
            competition,
            detail,
            date,
            event_id,
            contest_id,
            participants,
            cursor,
            scope,
        })
    }
    fn url(&self) -> String {
        if self.operation == "publicSportsDirectory" {
            let page = self.cursor.as_ref().map_or(1, |v| v.offset);
            return if let Some(sport) = &self.sport {
                format!(
                    "https://sports.core.api.espn.com/v2/sports/{sport}/leagues?limit=20&page={page}"
                )
            } else {
                format!("https://sports.core.api.espn.com/v2/sports?limit=20&page={page}")
            };
        }
        let competition = self.competition.as_ref().expect("validated competition");
        if self.operation == "publicSportsCompetitionInfo" {
            return competition.metadata_url();
        }
        if self.detail {
            return format!(
                "https://site.api.espn.com/apis/site/v2/sports/{}/summary?event={}",
                competition.path(),
                self.contest_id.as_deref().expect("validated contest")
            );
        }
        format!(
            "https://site.api.espn.com/apis/site/v2/sports/{}/scoreboard?dates={}",
            competition.path(),
            self.date
                .as_deref()
                .expect("validated date")
                .replace('-', "")
        )
    }
    fn page(&self, values: Vec<Value>, keys: Vec<String>) -> Result<(Vec<Value>, Option<String>)> {
        let fingerprint = digest(&keys);
        let offset = self.cursor.as_ref().map_or(0, |c| c.offset);
        if self
            .cursor
            .as_ref()
            .is_some_and(|c| c.fingerprint.as_deref() != Some(fingerprint.as_str()))
            || offset > values.len()
            || (offset == values.len() && offset != 0)
            || !offset.is_multiple_of(PAGE_SIZE)
        {
            return Err(err("Sports results changed. Refresh this competition."));
        }
        let end = (offset + PAGE_SIZE).min(values.len());
        let next = (end < values.len()).then(|| {
            Cursor {
                version: 1,
                scope: self.scope.clone(),
                offset: end,
                fingerprint: Some(fingerprint),
            }
            .encode()
        });
        Ok((
            values.into_iter().skip(offset).take(PAGE_SIZE).collect(),
            next,
        ))
    }
}
pub fn prepare(input: &Value) -> Result<Value> {
    let request = Request::parse(input)?;
    Ok(json!({"url":request.url(),"provider":"ESPN","maxBytes":MAX_BYTES}))
}
fn reference(raw: &str, expected: &[&str]) -> Option<Vec<String>> {
    if raw.len() > 1024 || raw.contains('%') || raw.contains('\\') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str() != Some("sports.core.api.espn.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url
        .path()
        .trim_start_matches('/')
        .split('/')
        .collect::<Vec<_>>();
    if path.len() != expected.len() + 1 || path[..expected.len()] != *expected {
        return None;
    }
    let tail = path.last()?;
    if !slug(tail, true) {
        return None;
    }
    Some(path.into_iter().map(String::from).collect())
}
fn competition_record(
    key: &CompetitionKey,
    name: Option<String>,
    abbreviation: Option<String>,
) -> Value {
    json!({"id":key.id(),"providerId":"espn","sport":key.sport,"slug":key.slug,
        "name":name.as_deref().unwrap_or(&key.slug),"nameStatus":if name.is_some(){"publisherName"}else{"providerKey"},
        "abbreviation":abbreviation,"legacyLeague":key.legacy(),"sourceUrl":key.metadata_url(),
        "dataAuthorization":"operatorEvidenceRequired"})
}
fn directory(request: &Request, raw: &Value, now: u64) -> Result<Value> {
    let page = raw["pageIndex"]
        .as_u64()
        .ok_or_else(|| err("Invalid sports directory page"))?;
    let count = raw["count"]
        .as_u64()
        .ok_or_else(|| err("Invalid sports directory count"))?;
    let pages = raw["pageCount"]
        .as_u64()
        .ok_or_else(|| err("Invalid sports directory pages"))?;
    let size = raw["pageSize"]
        .as_u64()
        .ok_or_else(|| err("Invalid sports directory size"))?;
    let records = raw["items"]
        .as_array()
        .ok_or_else(|| err("Invalid sports directory"))?;
    let expected = request.cursor.as_ref().map_or(1, |c| c.offset) as u64;
    if records.len() > PAGE_SIZE
        || count > 100_000
        || pages > 5000
        || size > 100
        || (count > 0 && (page != expected || size == 0 || pages == 0 || page > pages))
        || (count == 0 && (!records.is_empty() || pages != 0 || page > 1))
        || request
            .cursor
            .as_ref()
            .is_some_and(|c| c.fingerprint.is_some() || c.offset == 0)
    {
        return Err(err("Invalid sports directory pagination"));
    }
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();
    for record in records {
        let link = record["$ref"]
            .as_str()
            .ok_or_else(|| err("Missing provider directory identity"))?;
        let row = if let Some(sport) = &request.sport {
            let path = reference(link, &["v2", "sports", sport, "leagues"])
                .ok_or_else(|| err("Foreign competition directory reference"))?;
            let key = CompetitionKey {
                sport: sport.clone(),
                slug: path[4].clone(),
            };
            let name = if record["slug"] == key.slug {
                text(&record["name"], 256)
            } else {
                None
            };
            competition_record(&key, name, text(&record["abbreviation"], 64))
        } else {
            let path = reference(link, &["v2", "sports"])
                .ok_or_else(|| err("Foreign sport directory reference"))?;
            let sport = path[2].clone();
            if !slug(&sport, false) {
                return Err(err("Invalid provider sport"));
            }
            let name = text(&record["name"], 128).unwrap_or_else(|| sport.replace('-', " "));
            json!({"id":format!("espn:{sport}"),"providerId":"espn","sport":sport,"name":name,
                "sourceUrl":format!("https://sports.core.api.espn.com/v2/sports/{}",path[2]),"dataAuthorization":"operatorEvidenceRequired"})
        };
        if !seen.insert(row["id"].as_str().unwrap_or("").to_string()) {
            return Err(err("Repeated sports directory identity"));
        }
        items.push(row);
    }
    let next = (page < pages).then(|| {
        Cursor {
            version: 1,
            scope: request.scope.clone(),
            offset: page as usize + 1,
            fingerprint: None,
        }
        .encode()
    });
    Ok(
        json!({"schema":1,"provider":"ESPN","stale":false,"kind":if request.sport.is_some(){"competitions"}else{"sports"},
        "sport":request.sport,"items":items,"total":count,"nextCursor":next,
        "availability":if count==0{"empty"}else{"ready"},"fetchedAt":utc_timestamp(now)?,
        "sourceUrl":request.url(),"dataAuthorization":"operatorEvidenceRequired"}),
    )
}
fn metadata(request: &Request, raw: &Value, now: u64) -> Result<Value> {
    let key = request.competition.as_ref().expect("validated competition");
    let link = raw["$ref"]
        .as_str()
        .ok_or_else(|| err("Missing competition provenance"))?;
    let path = reference(link, &["v2", "sports", &key.sport, "leagues"])
        .ok_or_else(|| err("Foreign competition metadata"))?;
    if path[4] != key.slug || raw["slug"] != key.slug {
        return Err(err("Different competition metadata"));
    }
    let name = text(&raw["name"], 256).ok_or_else(|| err("Missing competition name"))?;
    Ok(
        json!({"schema":1,"provider":"ESPN","competition":competition_record(key,Some(name),text(&raw["abbreviation"],64)),
        "availability":"ready","fetchedAt":utc_timestamp(now)?,"stale":false,
        "sourceUrl":request.url(),"dataAuthorization":"operatorEvidenceRequired",
        "capabilities":{"teams":raw["teams"].is_object(),"athletes":raw["athletes"].is_object()||raw["season"]["athletes"].is_object(),
            "standings":raw["season"]["type"]["hasStandings"].as_bool(),"stats":raw["season"]["type"]["hasStats"].as_bool(),
            "eventShape":"providerDetermined","playback":"sourceOnly"}}),
    )
}
pub fn complete(input: &Value, bytes: &[u8], now: u64) -> Result<Value> {
    let request = Request::parse(input)?;
    if bytes.len() > MAX_BYTES {
        return Err(err("Public sports response is too large"));
    }
    let raw: Value =
        serde_json::from_slice(bytes).map_err(|_| err("Invalid sports provider response"))?;
    let result = match request.operation.as_str() {
        "publicSportsDirectory" => directory(&request, &raw, now),
        "publicSportsCompetitionInfo" => metadata(&request, &raw, now),
        _ if request.detail => summary::complete(&request, &raw, now),
        _ => normalize::complete(&request, &raw, now),
    }?;
    if result.to_string().len() > MAX_BYTES {
        return Err(err("Normalized sports response is too large"));
    }
    Ok(result)
}

/// Internal service discovery reads all bounded participants, not just the UI's first page.
pub fn followed_contests(
    input: &Value,
    bytes: &[u8],
    targets: &[FollowTarget],
    now: u64,
) -> Result<Vec<Value>> {
    let request = Request::parse(input)?;
    if request.operation != "publicSportsCompetition"
        || request.cursor.is_some()
        || targets.is_empty()
        || targets.len() > 48
    {
        return Err(err("Invalid followed competition scope"));
    }
    let key = request.competition.as_ref().expect("validated competition");
    let mut seen = BTreeSet::new();
    if targets.iter().any(|target| {
        !target.valid()
            || target.competition_id != key.id()
            || !seen.insert((
                target.participant_kind.clone(),
                target.participant_id.clone(),
            ))
    }) {
        return Err(err("Invalid followed participant identity"));
    }
    if bytes.len() > MAX_BYTES {
        return Err(err("Public sports response is too large"));
    }
    let raw: Value =
        serde_json::from_slice(bytes).map_err(|_| err("Invalid sports provider response"))?;
    normalize::followed(&request, &raw, targets, now)
}
