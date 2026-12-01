//! Reuse the existing exact team summary parser after binding the discovered contest.
use super::super::details::{Selection, parse_for_competition};
use super::*;

pub(super) fn complete(request: &Request, raw: &Value, now: u64) -> Result<Value> {
    let key = request.competition.as_ref().expect("validated competition");
    let header = &raw["header"];
    if header["id"].as_str() != request.event_id.as_deref() || header["league"]["slug"] != key.slug
    {
        return Err(err(
            "The detailed provider response belongs to another event",
        ));
    }
    let competitions = header["competitions"]
        .as_array()
        .filter(|v| v.len() == 1)
        .ok_or_else(|| err("The detailed provider response has ambiguous contests"))?;
    let competition = &competitions[0];
    if competition["id"].as_str() != request.contest_id.as_deref() {
        return Err(err(
            "The detailed provider response belongs to another contest",
        ));
    }
    let competitors = competition["competitors"]
        .as_array()
        .filter(|v| v.len() == 2)
        .ok_or_else(|| err("The detailed provider response has different participants"))?;
    let home = competitors
        .iter()
        .find(|v| v["homeAway"] == "home")
        .ok_or_else(|| err("Missing exact home identity"))?;
    let away = competitors
        .iter()
        .find(|v| v["homeAway"] == "away")
        .ok_or_else(|| err("Missing exact away identity"))?;
    let home_id = home["team"]["id"]
        .as_str()
        .filter(|v| super::super::valid_id(v))
        .ok_or_else(|| err("Invalid home identity"))?;
    let away_id = away["team"]["id"]
        .as_str()
        .filter(|v| super::super::valid_id(v))
        .ok_or_else(|| err("Invalid away identity"))?;
    let expected = vec![home_id.to_string(), away_id.to_string()];
    if request.participants.as_ref() != Some(&expected) {
        return Err(err(
            "The detailed provider response identifies different teams",
        ));
    }
    let home_name =
        text(&home["team"]["displayName"], 128).ok_or_else(|| err("Missing home name"))?;
    let away_name =
        text(&away["team"]["displayName"], 128).ok_or_else(|| err("Missing away name"))?;
    let name = format!("{away_name} at {home_name}");
    if name.len() > 256 {
        return Err(err("Provider event name is too long"));
    }
    let date = competition["date"].as_str().and_then(timestamp);
    let expected: Selection =
        serde_json::from_value(json!({"id":request.event_id,"league":key.id(),
        "name":name,"shortName":null,"date":date,"homeId":home_id,"awayId":away_id,
        "venue":raw["gameInfo"]["venue"]["fullName"].as_str().and_then(|v|text(&json!(v),512)),
        "broadcasts":[]}))
        .map_err(|_| err("Invalid detailed event selection"))?;
    let bytes = serde_json::to_vec(raw).map_err(|_| err("Invalid detailed provider body"))?;
    let parsed = parse_for_competition(&bytes, &key.id(), &key.sport, &key.slug, &expected, now)?;

    // Header competitors omit their type on some summary endpoints. Their exact
    // typed team records were checked above and by the shared parser.
    let mut event = header.clone();
    event["name"] = json!(name);
    event["date"] = json!(date);
    event["status"] = competition["status"].clone();
    for row in event["competitions"][0]["competitors"]
        .as_array_mut()
        .ok_or_else(|| err("Missing summary competitors"))?
    {
        let id = row["team"]["id"]
            .as_str()
            .ok_or_else(|| err("Missing summary team"))?
            .to_string();
        if row
            .get("id")
            .is_some_and(|v| v.as_str() != Some(id.as_str()))
        {
            return Err(err("Conflicting summary participant identity"));
        }
        row["id"] = json!(id);
        row["type"] = json!("team");
    }
    let mut league = header["league"].clone();
    if text(&league["name"], 256).is_none() {
        league["name"] = json!(
            text(&league["abbreviation"], 64)
                .ok_or_else(|| err("Missing provider competition name"))?
        );
    }
    let normalized = json!({"leagues":[league],"events":[event]});
    let mut result = normalize::complete(request, &normalized, now)?;
    let data = parsed.data;
    let stats = serde_json::to_value(&data.event.stats)
        .map_err(|_| err("Invalid normalized statistics"))?;
    let plays = serde_json::to_value(&data.event.plays)
        .map_err(|_| err("Invalid normalized play history"))?;
    let latest = plays
        .as_array()
        .and_then(|v| v.last())
        .cloned()
        .unwrap_or(Value::Null);
    let reported = data.progression.as_ref().and_then(|v| v.state.as_ref());
    let football = data.progression.as_ref().and_then(|v| v.football.as_ref());
    let useful_state = reported.is_some_and(|v| {
        v.possession_team_id.is_some()
            || v.latest_play.is_some()
            || !v.metrics.is_empty()
            || v.baseball.is_some()
    }) || football.is_some();
    result["contest"]["detailCapabilities"] = json!({"summary":true,
        "stats":if data.event.stats.is_empty(){"notReported"}else{"available"},
        "plays":if data.event.plays.is_empty(){"notReported"}else{"available"},
        "state":if useful_state{"available"}else{"notReported"},"source":"summary"});
    result["contest"]["stats"] = stats;
    result["contest"]["plays"] = plays;
    result["contest"]["latestPlay"] = latest;
    result["contest"]["reportedState"] =
        serde_json::to_value(reported).map_err(|_| err("Invalid normalized state"))?;
    result["contest"]["football"] =
        serde_json::to_value(football).map_err(|_| err("Invalid normalized football state"))?;
    result["contest"]["drives"] =
        serde_json::to_value(data.drives).map_err(|_| err("Invalid normalized drives"))?;
    Ok(result)
}
