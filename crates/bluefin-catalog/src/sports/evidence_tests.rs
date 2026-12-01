use super::*;
use serde_json::json;

const MLB: &[u8] = include_bytes!("fixtures/espn-mlb-state-summary.json");
const NBA: &[u8] = include_bytes!("fixtures/espn-nba-state-summary.json");
const NHL: &[u8] = include_bytes!("fixtures/espn-nhl-state-summary.json");
const EPL: &[u8] = include_bytes!("fixtures/espn-epl-state-summary.json");

fn input(raw: &Value, league: &str) -> Value {
    let competition = &raw["header"]["competitions"][0];
    let teams = competition["competitors"].as_array().unwrap();
    let side = |name: &str| {
        teams
            .iter()
            .find(|value| value["homeAway"] == name)
            .unwrap()
    };
    json!({"operation":"publicSportsEvent","league":league,"event":{
        "id":raw["header"]["id"],"league":league,"name":"Selected provider event",
        "homeId":side("home")["team"]["id"],"awayId":side("away")["team"]["id"],
        "date":competition["date"],"broadcasts":[]
    }})
}
fn normalize(bytes: &[u8], league: &str) -> Value {
    let raw: Value = serde_json::from_slice(bytes).unwrap();
    complete(&input(&raw, league), bytes, 1_795_980_000).unwrap()
}
#[test]
fn capability_registry_names_only_implemented_competitions_and_retains_authorization_limit() {
    let entries = competition_capabilities();
    assert_eq!(entries.len(), 7);
    assert!(competition_capability("all-leagues").is_none());
    assert!(entries.iter().all(|value| value.provider_id == "espn"
        && value.data_authorization == "operatorEvidenceRequired"
        && value.play_by_play == "whenProvided"));
    assert_eq!(competition_capability("epl").unwrap().sport, "soccer");
}
#[test]
fn observed_radio_and_tv_listings_keep_exact_event_region_and_no_playback_grant() {
    let data = normalize(MLB, "mlb");
    assert_eq!(
        data["coverage"]["event"],
        json!({"providerId":"espn","league":"mlb","id":"401907965","homeId":"15","awayId":"22"})
    );
    assert_eq!(data["coverage"]["observedAt"], data["fetchedAt"]);
    assert_eq!(
        data["coverage"]["sourceUrl"],
        "https://site.api.espn.com/apis/site/v2/sports/baseball/mlb/summary?event=401907965"
    );
    let offers = data["coverage"]["offers"].as_array().unwrap();
    assert!(
        offers
            .iter()
            .any(|value| value["broadcaster"] == "ERADM" && value["medium"] == "radio")
    );
    assert!(
        offers
            .iter()
            .any(|value| value["broadcaster"] == "NBC" && value["medium"] == "television")
    );
    for value in offers {
        assert_eq!(value["reportedCountry"], "US");
        assert_eq!(value["territory"], "unverified");
        assert_eq!(value["entitlement"], "unknown");
        assert_eq!(value["playback"], "sourceOnly");
        assert_eq!(
            value["sourceUrl"],
            "https://www.espn.com/mlb/game/_/gameId/401907965"
        );
        assert!(value.get("streamUrl").is_none());
    }
}
#[test]
fn provider_broadcasts_ignore_caller_claims_and_are_bounded_without_unknown_media_inference() {
    let mut raw: Value = serde_json::from_slice(NHL).unwrap();
    let mut request = input(&raw, "nhl");
    request["event"]["broadcasts"] = json!(["Unverified user claim"]);
    raw["header"]["competitions"][0]["broadcasts"] = Value::Array((0..40).map(|index|
        json!({"type":{"shortName":"future-medium"},"media":{"shortName":format!("Station {index}")},"region":"us"})).collect());
    let data = complete(&request, &serde_json::to_vec(&raw).unwrap(), 0).unwrap();
    let offers = data["coverage"]["offers"].as_array().unwrap();
    assert_eq!(offers.len(), 32);
    assert!(
        offers
            .iter()
            .all(|value| value["medium"] == "unknown" && value["playback"] == "sourceOnly")
    );
    assert!(!data.to_string().contains("Unverified user claim"));
    raw["header"]["id"] = "999".into();
    assert!(complete(&request, &serde_json::to_vec(&raw).unwrap(), 0).is_err());
}
#[test]
fn actual_soccer_key_events_supply_bounded_identified_play_by_play() {
    let data = normalize(EPL, "epl");
    assert_eq!(data["plays"], Value::Null); // Plays belong to the exact event.
    let plays = data["event"]["plays"].as_array().unwrap();
    assert_eq!(plays.first().unwrap()["id"], "55782757");
    assert_eq!(plays.first().unwrap()["text"], "Kickoff");
    assert_eq!(plays.last().unwrap()["id"], "55805555");
    assert_eq!(plays.last().unwrap()["text"], "End Regular Time");
    assert_eq!(
        data["progression"]["state"]["latestPlay"],
        *plays.last().unwrap()
    );
    assert_eq!(data["progression"]["state"]["sport"], "soccer");
    assert_eq!(
        data["coverage"]["offers"][0]["sourceUrl"],
        "https://www.espn.com/soccer/match/_/gameId/401879227"
    );
    assert!(
        data["progression"]["state"]["metrics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value["name"] == "possessionPct")
    );
    // A provider can supply ordinary plays instead of keyEvents. An absent
    // or empty optional array must not erase that identified event history.
    let mut raw: Value = serde_json::from_slice(EPL).unwrap();
    raw["plays"] = raw["keyEvents"].take();
    let fallback = complete(&input(&raw, "epl"), &serde_json::to_vec(&raw).unwrap(), 0).unwrap();
    assert_eq!(fallback["event"]["plays"], data["event"]["plays"]);
    raw["keyEvents"] = json!([]);
    let fallback = complete(&input(&raw, "epl"), &serde_json::to_vec(&raw).unwrap(), 0).unwrap();
    assert_eq!(fallback["event"]["plays"], data["event"]["plays"]);
}
#[test]
fn actual_baseball_counts_grouped_stats_and_unknown_bases_are_preserved() {
    let data = normalize(MLB, "mlb");
    let state = &data["progression"]["state"];
    assert_eq!(
        state["baseball"],
        json!({"playId":"4019079651603990099","inning":9,"half":"top","balls":1,"strikes":2,"outs":3})
    );
    assert_eq!(state["latestPlay"]["text"], "End Batter/Pitcher");
    assert_eq!(state["phase"], "post");
    let hits = state["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|value| value["name"] == "batting.hits")
        .unwrap();
    // The saved home team (Atlanta, id 15) reports seven batting hits.
    assert_eq!(hits["home"], "7");
    assert_eq!(hits["away"], "6");
}
#[test]
fn actual_base_runner_record_retains_true_and_does_not_invent_other_base_occupancy() {
    let mut raw: Value = serde_json::from_slice(MLB).unwrap();
    let rows = raw["plays"].as_array().unwrap();
    let index = rows
        .iter()
        .position(|value| value.get("onThird").is_some())
        .unwrap();
    raw["plays"] = Value::Array(rows[..=index].to_vec());
    let request = input(&raw, "mlb");
    let data = complete(&request, &serde_json::to_vec(&raw).unwrap(), 0).unwrap();
    let base = &data["progression"]["state"]["baseball"];
    assert_eq!(base["onThird"], true);
    assert_eq!(base["inning"], 2);
    assert_eq!(base["half"], "bottom");
    assert!(base.get("onFirst").is_none());
    assert!(base.get("onSecond").is_none());
    let last = raw["plays"].as_array_mut().unwrap().last_mut().unwrap();
    last["resultCount"]["balls"] = 255.into();
    last["outs"] = 10.into();
    last["period"]["number"] = 0.into();
    last["period"]["type"] = "Unreported".into();
    let data = complete(&request, &serde_json::to_vec(&raw).unwrap(), 0).unwrap();
    let base = &data["progression"]["state"]["baseball"];
    for key in ["balls", "outs", "inning", "half"] {
        assert!(base.get(key).is_none());
    }
}
#[test]
fn provider_possession_is_live_exact_and_unambiguous() {
    let mut raw: Value = serde_json::from_slice(NBA).unwrap();
    let request = input(&raw, "nba");
    raw["header"]["competitions"][0]["status"]["type"]["state"] = "in".into();
    raw["header"]["competitions"][0]["competitors"][0]["possession"] = true.into();
    raw["header"]["competitions"][0]["competitors"][1]["possession"] = false.into();
    let data = complete(&request, &serde_json::to_vec(&raw).unwrap(), 0).unwrap();
    assert_eq!(data["progression"]["state"]["possessionTeamId"], "27");
    raw["header"]["competitions"][0]["competitors"][1]["possession"] = true.into();
    let data = complete(&request, &serde_json::to_vec(&raw).unwrap(), 0).unwrap();
    assert!(
        data["progression"]["state"]
            .get("possessionTeamId")
            .is_none()
    );
    raw["header"]["competitions"][0]["status"]["type"]["state"] = "post".into();
    let data = complete(&request, &serde_json::to_vec(&raw).unwrap(), 0).unwrap();
    assert!(
        data["progression"]["state"]
            .get("possessionTeamId")
            .is_none()
    );
}
#[test]
fn connected_event_playback_assessment_requires_exact_current_evidence_and_fresh_plan() {
    let event = EventIdentity {
        provider_id: "espn".into(),
        league: "mlb".into(),
        id: "401907965".into(),
        home_id: "15".into(),
        away_id: "22".into(),
    };
    let evidence = ConnectedCoverageEvidence {
        event: event.clone(),
        country: "US".into(),
        medium: "radio".into(),
        observed_at_unix: 1000,
        expires_at_unix: 1200,
        account_generation: "current-session".into(),
        channel_id: "connected-channel".into(),
        entitlement_verified: true,
        playback_supported: true,
    };
    let admitted = assess_connected_coverage(&event, "US", "current-session", 1001, &evidence);
    assert_eq!(admitted.action, "requestConnectedPlayback");
    assert!(admitted.requires_fresh_plan);
    for failure in [
        "event",
        "territory",
        "account",
        "expired",
        "future",
        "entitlement",
        "playback",
        "medium",
    ] {
        let mut changed = evidence.clone();
        match failure {
            "event" => changed.event.id = "999".into(),
            "territory" => changed.country = "GB".into(),
            "account" => changed.account_generation = "retired-session".into(),
            "expired" => changed.expires_at_unix = 1000,
            "future" => changed.observed_at_unix = 1002,
            "entitlement" => changed.entitlement_verified = false,
            "playback" => changed.playback_supported = false,
            "medium" => changed.medium = "unknown".into(),
            _ => unreachable!(),
        }
        let result = assess_connected_coverage(&event, "US", "current-session", 1001, &changed);
        assert_eq!(result.action, "checkSource", "{failure}");
        assert!(result.requires_fresh_plan);
    }
    let guide = connected_guide_evidence("programme".into(), "channel".into());
    assert_eq!(guide.event_match, "unverified");
    assert_eq!(guide.entitlement, "requiresPlaybackCheck");
    assert!(guide.requires_fresh_plan);
}
