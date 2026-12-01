//! Exact contest addresses and compact ActivityKit content for typed follows.
use bluefin_catalog::sports::discovery::{CompetitionKey, FollowTarget};
use std::collections::BTreeSet;

use super::{Deserialize, Serialize, Uuid, Value, json, now};

const FIELD_LIMIT: usize = 26; // At most 512 provider participants, pages of 20.
const MAX_TARGETS_PER_ACTIVITY: usize = 3;

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename = "Contest", rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ContestAddress {
    pub competition_id: String,
    pub date: String,
    pub event_id: String,
    pub contest_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub participant_ids: Option<Vec<String>>,
}

impl ContestAddress {
    fn from_report(report: &Value) -> Option<Self> {
        let identity = &report["identity"];
        let selection = Self {
            competition_id: identity["competitionId"].as_str()?.into(),
            date: report["date"].as_str()?.into(),
            event_id: identity["eventId"].as_str()?.into(),
            contest_id: identity["contestId"].as_str()?.into(),
            participant_ids: serde_json::from_value(identity["participantIds"].clone()).ok()?,
        };
        selection.valid().then_some(selection)
    }

    pub(super) fn valid(&self) -> bool {
        CompetitionKey::parse(&self.competition_id).is_ok_and(|key| key.id() == self.competition_id)
            && bluefin_catalog::sports::prepare(&self.request(None)).is_ok()
    }

    pub(super) fn key(&self) -> (String, String, String) {
        (
            self.competition_id.clone(),
            self.event_id.clone(),
            self.contest_id.clone(),
        )
    }

    fn request(&self, cursor: Option<&str>) -> Value {
        let mut request = json!({
            "operation": "publicSportsContest",
            "competitionId": self.competition_id, "date": self.date,
            "eventId": self.event_id, "contestId": self.contest_id,
        });
        if let Some(ids) = &self.participant_ids {
            request["participantIds"] = json!(ids);
        }
        if let Some(cursor) = cursor {
            request["cursor"] = json!(cursor);
        }
        request
    }
}

#[derive(Clone, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Registration {
    pub contest: ContestAddress,
    pub scope: Uuid,
}

impl Registration {
    pub(super) fn valid(&self) -> bool {
        self.scope.get_version_num() == 4 && self.contest.valid()
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Content {
    contest: Presentation,
    pub observed_at: u64,
    #[serde(rename = "final")]
    pub finished: bool,
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    football_position: Option<u8>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Presentation {
    title: String,
    kind: String,
    rows: Vec<Row>,
    clock: Option<String>,
    period: Option<u16>,
    bases: Option<Value>,
    down_and_distance: Option<String>,
}

#[derive(Clone, Serialize)]
struct Row {
    id: String,
    name: String,
    score: Option<String>,
}

fn label(value: &Value, limit: usize) -> Option<String> {
    let text = value
        .as_str()?
        .chars()
        .filter(|value| !value.is_control())
        .take(limit)
        .collect::<String>();
    (!text.trim().is_empty()).then_some(text)
}

fn row(value: &Value) -> Option<Row> {
    Some(Row {
        id: label(&value["id"], 64)?,
        name: label(&value["abbreviation"], 16)
            .or_else(|| label(&value["shortName"], 36))
            .or_else(|| label(&value["name"], 36))?,
        score: label(&value["score"], 18),
    })
}

fn trusted(report: &Value, competition: &str, date: &str, now: u64) -> Option<u64> {
    let observed_at = super::followed::feed_time(report["fetchedAt"].as_str()?)?;
    (report["schema"] == 1
        && report["provider"] == "ESPN"
        && report["competition"]["id"] == competition
        && report["date"] == date
        && report["stale"] == false
        && report.get("availability").is_none_or(|availability| {
            matches!(availability.as_str(), Some("ready" | "partial" | "empty"))
        })
        && observed_at <= now.saturating_add(5)
        && now.saturating_sub(observed_at) < 45)
        .then_some(observed_at)
}

fn page_cursor(value: &Value) -> Option<String> {
    value["nextCursor"]
        .as_str()
        .filter(|s| (1..=1024).contains(&s.len()))
        .map(str::to_owned)
}

pub(super) async fn discover(
    competition: String,
    date: String,
    targets: Vec<FollowTarget>,
) -> Vec<(ContestAddress, Report)> {
    let Ok(values) =
        bluefin_catalog::sports_http::followed_contests(&competition, &date, &targets).await
    else {
        return vec![];
    };
    let time = now();
    values
        .iter()
        .filter_map(|value| {
            let selection = ContestAddress::from_report(value)?;
            if selection.competition_id != competition || selection.date != date {
                return None;
            }
            let event = &value["event"];
            let contest = &value["contest"];
            // Multi-day events can outlast the legacy eight-hour head-to-head
            // window. The published contest state still must report live now.
            let window = if matches!(event["kind"].as_str(), Some("tournament" | "leaderboard")) {
                7 * 86_400
            } else {
                8 * 60 * 60
            };
            let start = contest["date"]
                .as_str()
                .or_else(|| event["date"].as_str())?;
            let start = super::followed::feed_time(start)?;
            if start > time.saturating_add(300) || time.saturating_sub(start) >= window {
                return None;
            }
            let mut report = Report::from_page(&selection, value, time)?;
            let key = CompetitionKey::parse(&selection.competition_id).ok()?;
            report.add_participants(contest, &key, &targets, &mut BTreeSet::new())?;
            (!report.content.finished && !report.matched.is_empty()).then_some((selection, report))
        })
        .collect()
}

// Walk provider pages in order. A changed identity, stale page or conflicting
// round boundary stops this read instead of treating the target as absent.
pub(super) async fn read(selection: &ContestAddress, targets: &[FollowTarget]) -> Option<Report> {
    let competition = CompetitionKey::parse(&selection.competition_id).ok()?;
    let mut cursor = None;
    let mut report: Option<Report> = None;
    let mut seen = BTreeSet::new();
    for _ in 0..FIELD_LIMIT {
        let request = selection.request(cursor.as_deref());
        let value = bluefin_catalog::sports_http::read(&request).await.ok()?;
        let next = Report::from_page(selection, &value, now())?;
        let current = report.get_or_insert_with(|| next.clone());
        if next.content.finished != current.content.finished
            || next.content.contest.kind != current.content.contest.kind
            || next.content.status != current.content.status
            || next.content.contest.clock != current.content.contest.clock
        {
            return None;
        }
        current.add_participants(&value["contest"], &competition, targets, &mut seen)?;
        cursor = page_cursor(&value);
        if cursor.is_none() || current.matched.len() == targets.len() {
            return report;
        }
    }
    None
}

fn content(event: &Value, contest: &Value, observed_at: u64, football: bool) -> Option<Content> {
    let state = &contest["status"];
    let finished = match state["state"].as_str()? {
        "in" => false,
        "post" => true,
        _ => return None,
    };
    let kind = match contest["kind"].as_str()? {
        kind @ ("leaderboard" | "teamMatch" | "athleteMatch") => kind.to_owned(),
        _ => return None,
    };
    let game = &contest["state"];
    let football_position = if football && !finished && kind == "teamMatch" {
        let exact_field_position = || {
            let remaining = u8::try_from(
                game["yardsToEndzone"]
                    .as_u64()
                    .filter(|value| *value <= 100)?,
            )
            .ok()?;
            let possession = game["possessionParticipantId"].as_str()?;
            let entrants = contest["participants"].as_array()?;
            let side = entrants.iter().find(|entry| entry["id"] == possession)?["side"].as_str()?;
            // The provider-normalized paired contest has home first. Translate
            // reported yards only when that exact side is present.
            match side {
                "home" => Some(100 - remaining),
                "away" => Some(remaining),
                _ => None,
            }
        };
        exact_field_position()
    } else {
        None
    };
    let bases = json!({
        "onFirst": game["onFirst"].as_bool(), "onSecond": game["onSecond"].as_bool(),
        "onThird": game["onThird"].as_bool(),
        "balls": game["balls"].as_u64().filter(|v| *v <= 4),
        "strikes": game["strikes"].as_u64().filter(|v| *v <= 3),
        "outs": game["outs"].as_u64().filter(|v| *v <= 3)
    });
    Some(Content {
        contest: Presentation {
            title: label(&contest["name"], 72).or_else(|| label(&event["name"], 72))?,
            kind,
            rows: vec![],
            clock: label(&state["clock"], 16),
            period: state["period"].as_u64().and_then(|n| u16::try_from(n).ok()),
            bases: (!finished && bases.as_object()?.values().any(|v| !v.is_null()))
                .then_some(bases),
            down_and_distance: (!finished)
                .then(|| label(&game["downAndDistance"], 40))
                .flatten(),
        },
        observed_at,
        finished,
        football_position,
        status: label(&state["detail"], 60)
            .unwrap_or_else(|| if finished { "Final" } else { "Live" }.into()),
    })
}

#[derive(Clone)]
pub(super) struct Report {
    content: Content,
    matched: Vec<(FollowTarget, Row)>,
    preview: Vec<Row>,
}

impl Report {
    fn from_page(selection: &ContestAddress, value: &Value, time: u64) -> Option<Self> {
        let time = trusted(value, &selection.competition_id, &selection.date, time)?;
        let contest = &value["contest"];
        let identity = &value["identity"];
        if identity["providerId"] != "espn"
            || identity["competitionId"] != selection.competition_id
            || value["event"]["id"] != selection.event_id
            || identity["eventId"] != selection.event_id
            || contest["id"] != selection.contest_id
            || identity["contestId"] != selection.contest_id
            || identity["participantIds"] != json!(selection.participant_ids)
        {
            return None;
        }
        Some(Self {
            content: content(
                &value["event"],
                contest,
                time,
                selection.competition_id.starts_with("espn:football:"),
            )?,
            matched: Vec::new(),
            preview: Vec::new(),
        })
    }

    fn add_participants(
        &mut self,
        contest: &Value,
        competition: &CompetitionKey,
        targets: &[FollowTarget],
        seen: &mut BTreeSet<String>,
    ) -> Option<()> {
        for participant in contest["participants"].as_array()? {
            let view = row(participant)?;
            if !seen.insert(view.id.clone()) {
                return None;
            }
            if self.preview.len() < MAX_TARGETS_PER_ACTIVITY {
                self.preview.push(view.clone());
            }
            let single = json!({"participants": [participant]});
            for target in targets
                .iter()
                .filter(|target| target.matches(competition, &single))
            {
                if !self.matched.iter().any(|(existing, _)| existing == target) {
                    self.matched.push((target.clone(), view.clone()));
                }
            }
        }
        Some(())
    }

    pub(super) fn matched(&self, targets: &[FollowTarget]) -> Vec<FollowTarget> {
        targets
            .iter()
            .filter(|target| self.matched.iter().any(|(observed, _)| *target == observed))
            .take(MAX_TARGETS_PER_ACTIVITY)
            .cloned()
            .collect()
    }

    pub(super) fn score(&self, targets: &[FollowTarget]) -> Option<Content> {
        if targets.is_empty()
            || !targets
                .iter()
                .all(|target| self.matched.iter().any(|(seen, _)| target == seen))
        {
            return None;
        }
        let mut content = self.content.clone();
        let mut rows = Vec::<Row>::new();
        if content.contest.kind == "leaderboard" {
            for (target, row) in &self.matched {
                if targets.contains(target) && !rows.iter().any(|seen| seen.id == row.id) {
                    rows.push(row.clone());
                }
            }
        } else {
            rows.extend(self.preview.iter().take(2).cloned());
        }
        content.contest.rows = rows;
        Some(content)
    }
}

impl Content {
    pub(super) fn title(&self) -> &str {
        &self.contest.title
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::apns;
    use super::*;

    pub(in super::super) fn leaderboard() -> (ContestAddress, FollowTarget, Value) {
        let target = FollowTarget {
            competition_id: "espn:golf:pga".into(),
            participant_kind: "athlete".into(),
            participant_id: "golfer-21".into(),
        };
        let selection = ContestAddress {
            competition_id: target.competition_id.clone(),
            date: "2026-11-29".into(),
            event_id: "tournament-31".into(),
            contest_id: "round-4".into(),
            participant_ids: None,
        };
        let value = json!({
            "schema": 1, "provider": "ESPN", "fetchedAt": "2026-11-29T12:00:00Z", "stale": false,
            "date": selection.date, "competition": {"id": selection.competition_id},
            "event": {"id":selection.event_id, "name":"Tournament final round"},
            "contest": {"id":selection.contest_id, "kind":"leaderboard", "status":{"state":"in", "detail":"Round 4"},
                "participants": [{"id":"golfer-1","kind":"athlete","name":"Opponent","score":"−2"},
                    {"id":"golfer-21","kind":"athlete","name":"Followed player","score":"−6"}]},
            "identity":{"providerId":"espn","competitionId":selection.competition_id,"eventId":selection.event_id,
                "contestId":selection.contest_id,"participantIds":null}
        });
        (selection, target, value)
    }

    pub(in super::super) fn projection(
        selection: &ContestAddress,
        target: &FollowTarget,
        value: &Value,
        time: u64,
    ) -> Option<Report> {
        let mut report = Report::from_page(selection, value, time)?;
        let key = CompetitionKey::parse(&selection.competition_id).ok()?;
        report.add_participants(
            &value["contest"],
            &key,
            std::slice::from_ref(target),
            &mut BTreeSet::new(),
        )?;
        Some(report)
    }

    #[test]
    fn payload_uses_the_exact_followed_player_without_home_or_away() {
        let (selection, target, value) = leaderboard();
        let time = super::super::followed::feed_time("2026-11-29T12:00:00Z").unwrap();
        let report = projection(&selection, &target, &value, time).unwrap();
        let snapshot = report.score(std::slice::from_ref(&target)).unwrap();
        let scope = Uuid::new_v4();
        let payload = apns::contest_start_payload(&selection, scope, &[target], &snapshot, time);
        let aps = &payload["aps"];
        assert_eq!(aps["event"], "start");
        assert_eq!(
            aps["attributes"]["followed"]["contest"]["eventId"],
            "tournament-31"
        );
        assert_eq!(
            aps["attributes"]["followed"]["contest"]["contestId"],
            "round-4"
        );
        let state = &aps["content-state"];
        assert_eq!(state["contest"]["rows"][0]["id"], "golfer-21");
        assert_eq!(state["contest"]["rows"][0]["score"], "−6");
        assert!(state.get("home").is_none());
        assert!(state.get("away").is_none());
        assert!(serde_json::to_vec(&payload).unwrap().len() <= 4096);
    }

    #[test]
    fn stale_wrong_parent_and_wrong_participant_kind_do_not_match() {
        let (selection, mut target, mut value) = leaderboard();
        let time = super::super::followed::feed_time("2026-11-29T12:00:00Z").unwrap();
        assert!(projection(&selection, &target, &value, time + 45).is_none());
        value["identity"]["eventId"] = json!("different");
        assert!(projection(&selection, &target, &value, time).is_none());
        value["identity"]["eventId"] = json!("tournament-31");
        target.participant_kind = "team".into();
        let report = projection(&selection, &target, &value, time).unwrap();
        assert_eq!(
            report.matched(std::slice::from_ref(&target)),
            Vec::<FollowTarget>::new()
        );
    }
}
