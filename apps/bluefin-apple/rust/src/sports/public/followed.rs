//! Apple-only compact projection of verified live contests for foreground Activities.
use bluefin_catalog::sports::discovery::{followed_contests, CompetitionKey, FollowTarget};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

use super::{err, provider_bytes, Result};

const FOLLOW_LIMIT: usize = 48;
const PRESENTATION_ROWS: usize = 3;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    operation: String,
    competition_id: String,
    date: String,
    targets: Vec<FollowTarget>,
}

impl Request {
    fn validated(&self) -> Result<CompetitionKey> {
        let key = CompetitionKey::parse(&self.competition_id)?;
        let mut seen = BTreeSet::new();
        if self.operation != "publicSportsFollowedForeground"
            || self.competition_id != key.id()
            || !(1..=FOLLOW_LIMIT).contains(&self.targets.len())
            || self.targets.iter().any(|target| {
                !target.valid()
                    || target.competition_id != self.competition_id
                    || !seen.insert((&target.participant_kind, &target.participant_id))
            })
        {
            return Err(err("Invalid foreground Sports scope"));
        }
        Ok(key)
    }

    fn provider_request(&self) -> Value {
        json!({"operation":"publicSportsCompetition", "competitionId":self.competition_id, "date":self.date})
    }
}

pub(super) fn read(input: &Value) -> Result<Value> {
    let request: Request = serde_json::from_value(input.clone())
        .map_err(|_| err("Invalid foreground Sports selection"))?;
    let key = request.validated()?;
    let provider = request.provider_request();
    let (raw, now) = provider_bytes(&provider)?;
    let reports = followed_contests(&provider, &raw, &request.targets, now)?;
    let matches = reports
        .iter()
        .filter_map(|value| project(value, &key, &request.targets, now))
        .collect::<Vec<_>>();
    Ok(
        json!({"schema":1,"competitionId":request.competition_id,"date":request.date,"matches":matches}),
    )
}

fn text(value: &Value, limit: usize) -> Option<String> {
    let value = value
        .as_str()?
        .chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect::<String>();
    (!value.trim().is_empty()).then_some(value)
}

fn row(value: &Value) -> Option<Value> {
    Some(json!({
        "id": value["id"].as_str()?,
        "name": text(&value["abbreviation"], 16).or_else(|| text(&value["name"], 36))?,
        "score": text(&value["score"], 18)
    }))
}

fn project(
    value: &Value,
    key: &CompetitionKey,
    targets: &[FollowTarget],
    now: u64,
) -> Option<Value> {
    let contest = &value["contest"];
    let event = &value["event"];
    let status = &contest["status"];
    let identity = &value["identity"];
    let kind = contest["kind"].as_str()?;
    let participants = contest["participants"].as_array()?;
    if status["state"] != "in"
        || identity["providerId"] != "espn"
        || identity["competitionId"] != key.id()
        || identity["eventId"] != event["id"]
        || identity["contestId"] != contest["id"]
    {
        return None;
    }

    let matched = targets
        .iter()
        .filter(|target| target.matches(key, contest))
        .take(PRESENTATION_ROWS)
        .collect::<Vec<_>>();
    if matched.is_empty() {
        return None;
    }
    let rows = match kind {
        "teamMatch" | "athleteMatch" if participants.len() == 2 => {
            let ids = participants
                .iter()
                .map(|participant| &participant["id"])
                .collect::<Vec<_>>();
            if identity["participantIds"] != json!(ids) {
                return None;
            }
            participants.iter().map(row).collect::<Option<Vec<_>>>()?
        }
        "leaderboard" if identity["participantIds"].is_null() => participants
            .iter()
            .filter(|participant| {
                let entry = json!({"participants":[participant]});
                matched.iter().any(|target| target.matches(key, &entry))
            })
            .take(PRESENTATION_ROWS)
            .map(row)
            .collect::<Option<Vec<_>>>()?,
        _ => return None,
    };

    let state = &contest["state"];
    let football = if key.sport == "football" && kind == "teamMatch" {
        let possession = state["possessionParticipantId"].as_str();
        participants
            .iter()
            .find(|p| p["id"].as_str() == possession)
            .and_then(|p| {
                let yards = state["yardsToEndzone"]
                    .as_u64()
                    .filter(|yards| *yards <= 100)?;
                match p["side"].as_str()? {
                    "home" => Some(100 - yards),
                    "away" => Some(yards),
                    _ => None,
                }
            })
    } else {
        None
    };
    let bases = (key.sport == "baseball")
        .then(|| {
            json!({
                "onFirst":state["onFirst"].as_bool(),"onSecond":state["onSecond"].as_bool(),
                "onThird":state["onThird"].as_bool(),
                "balls":state["balls"].as_u64().filter(|v| *v <= 4),
                "strikes":state["strikes"].as_u64().filter(|v| *v <= 3),
                "outs":state["outs"].as_u64().filter(|v| *v <= 3),
            })
        })
        .filter(|bases| {
            bases
                .as_object()
                .is_some_and(|values| values.values().any(|v| !v.is_null()))
        });
    Some(json!({
        "identity":{"competitionId":key.id(),"date":value["date"],"eventId":event["id"],
            "contestId":contest["id"],"participantIds":identity["participantIds"]},
        "startsAt":contest["date"].as_str().or_else(|| event["date"].as_str())?,
        "multiDay": matches!(event["kind"].as_str(), Some("tournament" | "leaderboard")),
        "targets": matched,
        "content":{"observedAt":now,"final":false,"status":text(&status["detail"],60).unwrap_or_else(|| "Live".into()),
            "footballPosition":football,
            "contest":{"kind":kind,"title":text(&contest["name"],72).or_else(|| text(&event["name"],72))?,
                "clock":text(&status["clock"],16),"period":status["period"].as_u64().filter(|period| *period <= 50),
                "rows":rows,"bases":bases,"downAndDistance":text(&state["downAndDistance"],40)}
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(kind: &str, id: &str) -> FollowTarget {
        FollowTarget {
            competition_id: "espn:golf:pga".into(),
            participant_kind: kind.into(),
            participant_id: id.into(),
        }
    }

    #[test]
    fn only_exact_public_scope_is_admitted() {
        let input = json!({"operation":"publicSportsFollowedForeground",
            "competitionId":"espn:golf:pga", "date":"2026-11-30", "targets":[target("athlete", "golfer-28")]});
        let request: Request = serde_json::from_value(input.clone()).unwrap();
        assert!(request.validated().is_ok());
        for field in ["server", "token", "mesh", "url", "cursor", "relayAllowlist"] {
            let mut rejected = input.clone();
            rejected[field] = json!("private");
            assert!(read(&rejected).is_err());
        }
        let mut invalid = request;
        invalid.targets.push(target("athlete", "golfer-28"));
        assert!(invalid.validated().is_err());
        invalid.targets = (0..49)
            .map(|id| target("athlete", &id.to_string()))
            .collect();
        assert!(invalid.validated().is_err());
        invalid.targets = vec![FollowTarget {
            competition_id: "espn:golf:lpga".into(),
            ..target("athlete", "golfer-28")
        }];
        assert!(invalid.validated().is_err());
    }

    #[test]
    fn compact_leaderboard_keeps_only_exact_followed_entrants_after_first_page() {
        let field = (0..35)
            .map(|index| {
                json!({"id":format!("golfer-{index}"),"kind":"athlete",
                "name":format!("Golfer {index}"),"score":"−6"})
            })
            .collect::<Vec<_>>();
        let mut record = json!({"date":"2026-11-30",
            "event":{"id":"event-6","name":"Tournament","kind":"tournament","date":"2026-11-30T12:30:00Z"},
            "contest":{"id":"round-2","name":"Round 2","kind":"leaderboard","participants":field,
                "status":{"state":"in","detail":"In progress"}},
            "identity":{"providerId":"espn","competitionId":"espn:golf:pga","eventId":"event-6","contestId":"round-2","participantIds":null}});
        let key = CompetitionKey::parse("espn:golf:pga").unwrap();
        let requested = target("athlete", "golfer-28");
        let value = project(&record, &key, std::slice::from_ref(&requested), 999).unwrap();
        assert_eq!(value["identity"]["contestId"], "round-2");
        assert_eq!(
            value["content"]["contest"]["rows"],
            json!([{"id":"golfer-28","name":"Golfer 28","score":"−6"}])
        );
        assert!(value["content"].get("home").is_none());
        assert!(value["content"].get("away").is_none());
        assert!(project(&record, &key, &[target("team", "golfer-28")], 999).is_none());
        record["contest"]["status"]["state"] = json!("post");
        assert!(project(&record, &key, &[requested], 999).is_none());
    }

    #[test]
    fn roster_match_preserves_real_pair_and_verified_member_identity() {
        let key = CompetitionKey::parse("espn:tennis:atp").unwrap();
        let mut member = target("athlete", "player-4");
        member.competition_id = key.id();
        let mut value = json!({"date":"2026-11-30",
            "event":{"id":"draw-1","name":"Doubles","kind":"tournament","date":"2026-11-30T12:30:00Z"},
            "contest":{"id":"match-14","name":"Round 2","kind":"athleteMatch","status":{"state":"in"},
                "participants":[{"id":"roster-left","kind":"roster","name":"Left pair","score":"1",
                  "members":[{"id":"player-4","name":"Player"}]},
                    {"id":"roster-right","kind":"roster","name":"Right pair","score":"0","members":[]}]},
            "identity":{"providerId":"espn","competitionId":key.id(),"eventId":"draw-1",
                "contestId":"match-14","participantIds":["roster-left","roster-right"]}});
        assert_eq!(
            project(&value, &key, std::slice::from_ref(&member), 1).unwrap()["targets"][0]
                ["participantId"],
            "player-4"
        );
        value["identity"]["participantIds"] = json!(["roster-right", "roster-left"]);
        assert!(project(&value, &key, &[member], 1).is_none());
    }
}
