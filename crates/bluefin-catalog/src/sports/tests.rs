use super::*;
use alloc::vec;
use serde_json::json;
const OBSERVED: &[u8] = include_bytes!("fixtures/espn-nhl-scoreboard.json");
fn fixture() -> Value {
    serde_json::from_slice(OBSERVED).unwrap()
}
fn parse_value(value: &Value) -> Result<Feed<Scoreboard>> {
    parse(&serde_json::to_vec(value).unwrap(), "nhl", 0)
}
fn request() -> Value {
    json!({"operation":"publicSportsScoreboard","league":"nhl","date":"2026-11-29","relayAllowlist":[]})
}

#[test]
fn observed_nhl_payload_preserves_exact_events_teams_and_times() {
    let board = parse(OBSERVED, "nhl", 0).unwrap();
    assert_eq!(board.schema, 1);
    assert_eq!(board.provider, "ESPN");
    assert_eq!(board.league, "nhl");
    assert!(!board.stale);
    assert_eq!(board.fetched_at, "1970-01-01T00:00:00Z");
    assert_eq!(board.data.events.len(), 2);
    let first = &board.data.events[0];
    assert_eq!(first.id, "401892823");
    assert_eq!(first.name, "Minnesota Wild at Chicago Blackhawks");
    assert_eq!(first.short_name.as_deref(), Some("MIN @ CHI"));
    assert_eq!(
        (first.home.team.id.as_str(), first.home.team.name.as_str()),
        ("4", "Chicago Blackhawks")
    );
    assert_eq!(
        (first.away.team.id.as_str(), first.away.team.name.as_str()),
        ("30", "Minnesota Wild")
    );
    assert_eq!(first.date.as_deref(), Some("2026-11-29T19:00:00Z"));
    assert_eq!(first.status.state.as_deref(), Some("pre"));
    assert_eq!(first.status.clock.as_deref(), Some("0:00"));
    assert_eq!(first.venue.as_deref(), Some("United Center"));
    assert_eq!(
        first.home.team.logo.as_deref(),
        Some("https://a.espncdn.com/i/teamlogos/nhl/500/scoreboard/chi.png")
    );
    assert!(first.broadcasts.is_empty() && first.stats.is_empty() && first.plays.is_empty());
    let second = &board.data.events[1];
    assert_eq!(second.id, "401892824");
    assert_eq!(
        (second.home.team.id.as_str(), second.away.team.id.as_str()),
        ("1", "22")
    );
    assert_eq!(second.date.as_deref(), Some("2026-11-29T22:00:00Z"));

    let output = serde_json::to_value(board).unwrap();
    assert_eq!(output["events"][0]["home"]["id"], "4");
    assert_eq!(output["events"][0]["home"]["name"], "Chicago Blackhawks");
    assert!(
        output.get("data").is_none(),
        "shared scoreboard contract is flattened"
    );
    assert!(output.get("fetchedAt").is_some());
}

#[test]
fn league_and_calendar_request_validation_precedes_any_transport_or_account() {
    for (league, expected_path) in [
        ("nhl", "hockey/nhl"),
        ("nfl", "football/nfl"),
        ("nba", "basketball/nba"),
        ("mlb", "baseball/mlb"),
        ("wnba", "basketball/wnba"),
        ("epl", "soccer/eng.1"),
        ("mls", "soccer/usa.1"),
    ] {
        let mut input = request();
        input["league"] = league.into();
        let url = Request::decode(&input).unwrap().url().unwrap();
        assert_eq!(
            url.as_str(),
            format!(
                "https://site.api.espn.com/apis/site/v2/sports/{expected_path}/scoreboard?dates=20261129"
            )
        );
    }
    for date in [
        "2026-02-29",
        "1900-02-29",
        "2026-13-01",
        "2026-11-31",
        "20261129",
        "2026-11-29?url=http://127.0.0.1",
        "2201-01-01",
        "２０２６-11-29",
    ] {
        let mut input = request();
        input["date"] = date.into();
        assert_eq!(
            prepare(&input).unwrap_err(),
            "Invalid public sports request"
        );
    }
    for date in ["2000-02-29", "2028-02-29", "2200-12-31"] {
        let mut input = request();
        input["date"] = date.into();
        assert!(Request::decode(&input).is_ok());
    }
    for league in ["NHL", "hockey/nhl", "../nhl", "unknown"] {
        let mut input = request();
        input["league"] = league.into();
        assert_eq!(
            prepare(&input).unwrap_err(),
            "Invalid public sports request"
        );
    }
}

#[test]
fn public_request_rejects_account_authority_urls_and_writes() {
    for key in [
        "server",
        "url",
        "token",
        "userId",
        "deviceId",
        "mesh",
        "preferences",
        "etag",
        "allowLocalHttp",
    ] {
        let mut input = request();
        input[key] = "must-not-leave-this-process".into();
        assert_eq!(
            prepare(&input).unwrap_err(),
            "Invalid public sports request",
            "{key}"
        );
    }
    let mut input = request();
    input["operation"] = "saveSportsPreferences".into();
    assert!(Request::decode(&input).is_err());
    let mut input = request();
    input["relayAllowlist"] = json!(vec!["https://relay.invalid"; 17]);
    assert!(Request::decode(&input).is_err());
}

#[test]
fn legitimate_empty_is_distinct_from_wrong_league_or_corrupt_feed() {
    let empty = json!({"leagues":[{"slug":"nhl"}],"events":[]});
    assert!(parse_value(&empty).unwrap().data.events.is_empty());
    let wrong = json!({"leagues":[{"slug":"nba"}],"events":[]});
    assert!(parse_value(&wrong).is_err());
    assert!(parse(b"{", "nhl", 0).is_err());
    let mut invalid = fixture();
    invalid["events"][0]["id"] = "not-an-event".into();
    invalid["events"].as_array_mut().unwrap().truncate(1);
    assert!(parse_value(&invalid).is_err());
    let mut missing = fixture();
    missing["events"][0].as_object_mut().unwrap().remove("date");
    assert!(parse_value(&missing).is_err());
}

#[test]
fn invalid_identity_is_skipped_and_duplicate_event_keeps_first() {
    let mut input = fixture();
    let original = input["events"][0].clone();
    let mut duplicate = original.clone();
    duplicate["name"] = "replacement".into();
    let mut invalid = original.clone();
    invalid["id"] = "invalid".into();
    let mut same_team = original.clone();
    same_team["id"] = "123".into();
    same_team["competitions"][0]["competitors"][1]["team"]["id"] = "4".into();
    input["events"]
        .as_array_mut()
        .unwrap()
        .extend([duplicate, invalid, same_team]);
    let board = parse_value(&input).unwrap();
    assert_eq!(board.data.events.len(), 2);
    assert_eq!(
        board.data.events[0].name,
        "Minnesota Wild at Chicago Blackhawks"
    );
    for id in ["", "123456789012345678901", "-1", "１２"] {
        assert!(!valid_id(id));
    }
    assert!(valid_id("12345678901234567890"));
}

#[test]
fn event_count_and_response_bytes_are_bounded() {
    let mut input = fixture();
    let item = input["events"][0].clone();
    input["events"] = Value::Array(vec![item; MAX_EVENTS + 1]);
    assert!(parse_value(&input).is_err());
    assert_eq!(
        parse(&vec![b' '; MAX_RESPONSE_BYTES as usize + 1], "nhl", 0).unwrap_err(),
        "Public sports response is too large"
    );
}

#[test]
fn invalid_event_time_is_missing_and_valid_precision_is_preserved() {
    for (raw, expected) in [
        ("2026-11-29T19:00Z", "2026-11-29T19:00:00Z"),
        ("2026-11-29T19:00:01Z", "2026-11-29T19:00:01Z"),
        ("2026-11-29T19:00:01.123Z", "2026-11-29T19:00:01.123Z"),
        ("2026-11-29T19:00:01-05:00", "2026-11-29T19:00:01-05:00"),
    ] {
        assert_eq!(timestamp(raw).as_deref(), Some(expected));
    }
    for raw in [
        "",
        "2026-02-29T19:00:00Z",
        "2026-11-29T24:00:00Z",
        "2026-11-29T19:60:00Z",
        "2026-11-29T19:00:60Z",
        "2026-11-29T19:00:00.Z",
        "2026-11-29T19:00:00+24:00",
        "2026-11-29T19:00:00+ab:cd",
        "2026-11-29T19:00:00",
        "2026-11-29T19:00:00.1234567890Z",
        "２０２６-11-29T19:00:00Z",
    ] {
        assert!(timestamp(raw).is_none(), "{raw}");
    }
    let mut input = fixture();
    input["events"][0]["date"] = "not-a-time".into();
    let board = parse_value(&input).unwrap();
    assert_eq!(board.data.events.len(), 2);
    assert!(board.data.events[0].date.is_none());
}

#[test]
fn fetched_at_is_real_utc_with_leap_and_century_boundaries() {
    for (seconds, expected) in [
        (0, "1970-01-01T00:00:00Z"),
        (951_782_400, "2000-02-29T00:00:00Z"),
        (4_107_542_400, "2100-03-01T00:00:00Z"),
    ] {
        assert_eq!(utc_timestamp(seconds).unwrap(), expected);
    }
    assert!(utc_timestamp(u64::MAX).is_err());
    assert!(utc_timestamp(7_300_000_000).is_err());
}

#[test]
fn teams_request_uses_only_fixed_public_directory_path() {
    let input = json!({"operation":"publicSportsTeams","league":"nhl","relayAllowlist":[]});
    let url = Request::decode(&input).unwrap().url().unwrap();
    assert_eq!(
        url.as_str(),
        "https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/teams?limit=100"
    );
    let mut with_date = input.clone();
    with_date["date"] = "2026-11-29".into();
    assert_eq!(
        prepare(&with_date).unwrap_err(),
        "Invalid public sports request"
    );
    let mut with_account = input;
    with_account["token"] = "private".into();
    assert_eq!(
        prepare(&with_account).unwrap_err(),
        "Invalid public sports request"
    );
}

#[test]
fn observed_team_directory_keeps_ids_and_approved_logos() {
    let bytes = include_bytes!("fixtures/espn-nhl-teams.json");
    let board = parse_teams(bytes, "nhl", 0).unwrap();
    assert_eq!(board.schema, 1);
    assert_eq!(board.provider, "ESPN");
    assert_eq!(board.league, "nhl");
    assert_eq!(board.data.teams.len(), 32);
    let chicago = board
        .data
        .teams
        .iter()
        .find(|team| team.team.id == "4")
        .unwrap();
    assert_eq!(chicago.team.name, "Chicago Blackhawks");
    assert_eq!(chicago.team.short_name.as_deref(), Some("Blackhawks"));
    assert!(
        chicago
            .team
            .logo
            .as_deref()
            .is_some_and(|url| url.starts_with("https://a.espncdn.com/i/teamlogos/"))
    );
    assert!(chicago.team.color.is_none());
    assert!(chicago.score.is_none() && chicago.record.is_none());
    assert!(parse_teams(bytes, "nba", 0).is_err());
}

#[test]
fn team_directory_deduplicates_and_bounds_provider_records() {
    let bytes = include_bytes!("fixtures/espn-nhl-teams.json");
    let mut value: Value = serde_json::from_slice(bytes).unwrap();
    let teams = &mut value["sports"][0]["leagues"][0]["teams"];
    let first = teams[0].clone();
    let mut invalid = first.clone();
    invalid["team"]["id"] = "not-numeric".into();
    *teams = json!([first.clone(), first.clone(), invalid]);
    let board = parse_teams(&serde_json::to_vec(&value).unwrap(), "nhl", 0).unwrap();
    assert_eq!(board.data.teams.len(), 1);
    assert_eq!(
        board.data.teams[0].team.id,
        first["team"]["id"].as_str().unwrap()
    );
    value["sports"][0]["leagues"][0]["teams"] = json!([]);
    assert!(parse_teams(&serde_json::to_vec(&value).unwrap(), "nhl", 0).is_err());
    value["sports"][0]["leagues"][0]["teams"] = Value::Array(vec![first; MAX_EVENTS + 1]);
    assert!(parse_teams(&serde_json::to_vec(&value).unwrap(), "nhl", 0).is_err());
}

fn selected_detail(id: &str, home: &str, away: &str) -> details::Selection {
    serde_json::from_value(
        json!({"id":id,"league":"nhl","name":"Selected scoreboard title",
        "shortName":"Selected title","date":"2026-11-29T00:00:00Z","homeId":home,"awayId":away,
        "venue":"Selected venue","broadcasts":["Selected broadcaster"]}),
    )
    .unwrap()
}
const COMPLETED_GAME: &[u8] = include_bytes!("fixtures/espn-nhl-completed-summary.json");
const SCHEDULED_GAME: &[u8] = include_bytes!("fixtures/espn-nhl-scheduled-summary.json");
const STANDINGS: &[u8] = include_bytes!("fixtures/espn-nhl-standings.json");

#[test]
fn nfl_summary_uses_drive_plays_and_the_end_of_the_latest_play() {
    let selected: details::Selection = serde_json::from_value(json!({
        "id":"42","league":"nfl","name":"Visitors at Hosts","homeId":"1","awayId":"2"
    }))
    .unwrap();
    let mut summary = json!({
        "header": {"id":"42","league":{"slug":"nfl"},"competitions":[{
            "competitors":[
                {"homeAway":"home","score":"14","team":{"id":"1","displayName":"Hosts"},
                 "linescores":[{"displayValue":"7"},{"displayValue":"7"}]},
                {"homeAway":"away","score":"3","team":{"id":"2","displayName":"Visitors"},
                 "linescores":[{"displayValue":"3"}]}
            ],
            "status":{"displayClock":"1:43","period":2,"type":{"state":"in"}}
        }]},
        "drives": {
            "previous":[
                {"id":"1","team":{"id":"2"},"description":"1 play, 0 yards","displayResult":"Field Goal","isScore":true,
                 "plays":[{"id":"41","text":"Field goal","scoringPlay":true}]},
                {"id":"2","team":{"id":"8"},"plays":[{"id":"42","text":"Run"}]},
                {"id":"3","plays":[{"id":"40","text":"Older drive snapshot"}]}
            ],
            "current":{"id":"3","team":{"id":"2"},"isScore":false,
                       "plays":[{"id":"42","text":"Run updated by the current drive"},
                                {"id":"43","text":"Turnover","clock":{"displayValue":"1:43"},
                "team":{"id":"2"}, "end":{"team":{"id":"1"},"yardsToEndzone":34,
                "down":1,"distance":10,"downDistanceText":"1st & 10 at VIS 34"}}]}
        }
    });
    let parse = |source: &serde_json::Value| {
        details::parse(&serde_json::to_vec(source).unwrap(), "nfl", &selected, 0)
            .unwrap()
            .data
    };
    let data = parse(&summary);
    assert_eq!(
        data.event
            .plays
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["41", "42", "43"]
    );
    assert_eq!(data.event.plays[1].text, "Run updated by the current drive");
    assert_eq!(data.drives.len(), 2);
    assert_eq!(data.drives[0].id, "1");
    assert_eq!(data.drives[0].scoring, Some(true));
    assert_eq!(data.drives[0].result.as_deref(), Some("Field Goal"));
    assert_eq!(data.drives[0].play_ids, ["41"]);
    assert_eq!(data.drives[1].id, "3");
    assert_eq!(data.drives[1].scoring, Some(false));
    assert_eq!(data.drives[1].play_ids, ["42", "43"]);
    assert_eq!(data.drives[1].team_id.as_deref(), Some("2"));
    let progression = data.progression.unwrap();
    assert_eq!(progression.periods[1].away, None);
    assert_eq!(progression.periods[1].home.as_deref(), Some("7"));
    let position = progression.football.unwrap();
    assert_eq!(position.possession_team_id, "1");
    assert_eq!(position.yards_to_endzone, 34);
    let first_down = position.first_down.unwrap();
    assert_eq!(
        (first_down.yards_to_gain, first_down.yards_to_endzone),
        (10, 24)
    );

    summary["drives"]["previous"][1]["plays"][0]["id"] = json!("44");
    summary["drives"]["current"]["plays"][1]["end"]["distance"] = json!(35);
    let unknown = parse(&summary);
    assert_eq!(unknown.drives.len(), 3);
    assert_eq!(unknown.drives[1].team_id, None);
    assert_eq!(unknown.drives[1].scoring, None);
    assert!(
        unknown
            .progression
            .unwrap()
            .football
            .unwrap()
            .first_down
            .is_none()
    );

    summary["drives"]["current"]["plays"][1]["end"]["yardsToEndzone"] = json!(101);
    assert!(parse(&summary).progression.unwrap().football.is_none());

    summary["drives"]["current"] = serde_json::Value::Null;
    summary["drives"]["previous"] = json!(
        (1_u32..=70)
            .map(|id| json!({
                "id":id.to_string(),"plays":[{"id":id.to_string(),"text":"Fixture play"}]
            }))
            .collect::<Vec<_>>()
    );
    let bounded = parse(&summary);
    assert_eq!(bounded.drives.len(), 64);
    assert_eq!(bounded.drives.first().unwrap().id, "7");
    assert_eq!(bounded.drives.last().unwrap().id, "70");
}

#[test]
fn real_completed_summary_keeps_fourteen_stats_and_three_hundred_twenty_plays() {
    let selected = selected_detail("401892810", "37", "10");
    let board = details::parse(COMPLETED_GAME, "nhl", &selected, 0).unwrap();
    let event = board.data.event;
    assert_eq!(event.id, "401892810");
    assert_eq!(event.home.team.name, "Vegas Golden Knights");
    assert_eq!(event.away.team.name, "Montreal Canadiens");
    assert_eq!(event.home.score.as_deref(), Some("6"));
    assert_eq!(event.away.score.as_deref(), Some("2"));
    assert_eq!(event.status.state.as_deref(), Some("post"));
    assert_eq!(event.stats.len(), 14);
    assert_eq!(event.plays.len(), 320);
    assert_eq!(event.plays[0].id, "401892810000000540");
    assert_eq!(event.plays[0].text, "Start of 1st Period");
    assert_eq!(event.plays[0].home_score.as_deref(), Some("0"));
    assert!(event.plays.iter().any(|play| play.scoring));
    assert_eq!(event.name, "Selected scoreboard title");
    assert_eq!(event.date.as_deref(), Some("2026-11-29T00:00:00Z"));
    assert_eq!(event.venue.as_deref(), Some("Selected venue"));
    assert!(event.broadcasts.is_empty());
    assert!(board.data.players.is_empty());
}

#[test]
fn selected_broadcaster_names_cannot_create_verified_coverage() {
    for broadcasters in [
        json!(["Selected broadcaster"]),
        json!(["ESPN", "BBC", "Worldwide radio"]),
        json!([]),
    ] {
        let input = json!({
            "operation":"publicSportsEvent","league":"nhl",
            "event":{"id":"401892810","league":"nhl","name":"Selected game",
                     "homeId":"37","awayId":"10","broadcasts":broadcasters}
        });
        let output = complete(&input, COMPLETED_GAME, 0).unwrap();
        assert_eq!(output["event"]["broadcasts"], json!([]));
        assert_eq!(output["event"]["id"], "401892810");
    }
}

#[test]
fn scheduled_summary_has_comparisons_without_invented_plays() {
    let board = details::parse(
        SCHEDULED_GAME,
        "nhl",
        &selected_detail("401892824", "1", "22"),
        0,
    )
    .unwrap();
    assert_eq!(board.data.event.stats.len(), 11);
    assert!(board.data.event.plays.is_empty());
    assert_eq!(board.data.event.status.state.as_deref(), Some("pre"));
    let mut no_box: Value = serde_json::from_slice(SCHEDULED_GAME).unwrap();
    no_box.as_object_mut().unwrap().remove("boxscore");
    let board = details::parse(
        &serde_json::to_vec(&no_box).unwrap(),
        "nhl",
        &selected_detail("401892824", "1", "22"),
        0,
    )
    .unwrap();
    assert!(board.data.event.stats.is_empty() && board.data.event.plays.is_empty());
}

#[test]
fn summary_cannot_cross_game_league_or_home_away_identity() {
    for selected in [
        selected_detail("401892811", "37", "10"),
        selected_detail("401892810", "10", "37"),
        selected_detail("401892810", "37", "91"),
    ] {
        assert!(details::parse(COMPLETED_GAME, "nhl", &selected, 0).is_err());
    }
    let mut value: Value = serde_json::from_slice(COMPLETED_GAME).unwrap();
    value["header"]["league"]["slug"] = "nba".into();
    assert!(
        details::parse(
            &serde_json::to_vec(&value).unwrap(),
            "nhl",
            &selected_detail("401892810", "37", "10"),
            0
        )
        .is_err()
    );
}

#[test]
fn summary_and_standings_requests_have_fixed_routes_and_no_account_authority() {
    let mut input = json!({"operation":"publicSportsEvent","league":"nhl","event":{
        "id":"401892810","league":"nhl","name":"Montreal at Vegas","homeId":"37","awayId":"10"}});
    assert_eq!(
        Request::decode(&input).unwrap().url().unwrap().as_str(),
        "https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/summary?event=401892810"
    );
    input["event"]["id"] = "../private".into();
    assert_eq!(
        prepare(&input).unwrap_err(),
        "Invalid public sports request"
    );
    input["event"]["id"] = "401892810".into();
    input["event"]["homeId"] = "10".into();
    assert_eq!(
        prepare(&input).unwrap_err(),
        "Invalid public sports request"
    );
    let mut input = json!({"operation":"publicSportsStandings","league":"nhl"});
    assert_eq!(
        Request::decode(&input).unwrap().url().unwrap().as_str(),
        "https://site.api.espn.com/apis/v2/sports/hockey/nhl/standings"
    );
    input["token"] = "private".into();
    assert_eq!(
        prepare(&input).unwrap_err(),
        "Invalid public sports request"
    );
    input.as_object_mut().unwrap().remove("token");
    input["date"] = "2026-11-29".into();
    assert_eq!(
        prepare(&input).unwrap_err(),
        "Invalid public sports request"
    );
}

#[test]
fn summary_pairs_named_stats_and_keeps_only_the_last_thousand_unique_plays() {
    let mut value: Value = serde_json::from_slice(COMPLETED_GAME).unwrap();
    let rows = (0..60)
        .map(|index| json!({"name":format!("stat{index}"),"displayValue":index.to_string()}))
        .collect::<Vec<_>>();
    value["boxscore"]["teams"] = json!([
        {"team":{"id":"37"},"statistics":rows},
        {"team":{"id":"10"},"statistics":rows}
    ]);
    let mut play = value["plays"][0].clone();
    let plays = (1..=1005)
        .map(|index| {
            play["id"] = index.to_string().into();
            play.clone()
        })
        .collect::<Vec<_>>();
    value["plays"] = Value::Array(plays);
    let board = details::parse(
        &serde_json::to_vec(&value).unwrap(),
        "nhl",
        &selected_detail("401892810", "37", "10"),
        0,
    )
    .unwrap();
    assert_eq!(board.data.event.stats.len(), 50);
    assert_eq!(board.data.event.plays.len(), 1000);
    assert_eq!(board.data.event.plays[0].id, "6");
    assert_eq!(board.data.event.plays.last().unwrap().id, "1005");
    value["boxscore"]["teams"][1]["statistics"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    // Cap matched rows, so stat50 replaces the missing stat0 counterpart.
    let backfilled = details::parse(
        &serde_json::to_vec(&value).unwrap(),
        "nhl",
        &selected_detail("401892810", "37", "10"),
        0,
    )
    .unwrap();
    assert_eq!(backfilled.data.event.stats.len(), 50);
    for (index, stat) in backfilled.data.event.stats.iter().enumerate() {
        let value = (index + 1).to_string();
        assert_eq!(stat.name, format!("stat{value}"));
        assert_eq!(stat.home.as_deref(), Some(value.as_str()));
        assert_eq!(stat.away.as_deref(), Some(value.as_str()));
    }
    // Fifty home candidates leave forty-nine matches when stat0 is absent.
    value["boxscore"]["teams"][0]["statistics"]
        .as_array_mut()
        .unwrap()
        .truncate(50);
    let duplicate = value["plays"][0].clone();
    let mut invalid = duplicate.clone();
    invalid["id"] = "invalid".into();
    value["plays"] = json!([duplicate, duplicate, invalid]);
    let board = details::parse(
        &serde_json::to_vec(&value).unwrap(),
        "nhl",
        &selected_detail("401892810", "37", "10"),
        0,
    )
    .unwrap();
    assert_eq!(board.data.event.stats.len(), 49);
    for (index, stat) in board.data.event.stats.iter().enumerate() {
        let value = (index + 1).to_string();
        assert_eq!(stat.name, format!("stat{value}"));
        assert_eq!(stat.home.as_deref(), Some(value.as_str()));
        assert_eq!(stat.away.as_deref(), Some(value.as_str()));
    }
    assert_eq!(board.data.event.plays.len(), 1);
}

#[test]
fn real_standings_keep_two_conferences_exact_teams_ranks_and_provider_stats() {
    let board = standings::parse(STANDINGS, "nhl", 0).unwrap();
    assert_eq!(board.data.groups.len(), 2);
    assert_eq!(board.data.groups[0].name, "Eastern Conference");
    assert_eq!(board.data.groups[1].name, "Western Conference");
    assert!(
        board
            .data
            .groups
            .iter()
            .all(|group| group.entries.len() == 16)
    );
    let carolina = board.data.groups[0]
        .entries
        .iter()
        .find(|entry| entry.team.id == "7")
        .unwrap();
    assert_eq!(carolina.team.name, "Carolina Hurricanes");
    assert_eq!(carolina.rank, Some(1));
    assert_eq!(carolina.stats.get("points").map(String::as_str), Some("43"));
    assert!(carolina.team.logo.is_some());
    assert!(standings::parse(STANDINGS, "nba", 0).is_err());
    let mut missing: Value = serde_json::from_slice(STANDINGS).unwrap();
    missing.as_object_mut().unwrap().remove("uid");
    assert!(standings::parse(&serde_json::to_vec(&missing).unwrap(), "nhl", 0).is_err());
}

#[test]
fn standings_bound_children_entries_stats_and_do_not_infer_fractional_rank() {
    let mut value: Value = serde_json::from_slice(STANDINGS).unwrap();
    let mut child = value["children"][0].clone();
    let first = child["standings"]["entries"][0].clone();
    let entries = (1..=101)
        .map(|id| {
            let mut entry = first.clone();
            entry["team"]["id"] = id.to_string().into();
            entry
        })
        .collect::<Vec<_>>();
    child["standings"]["entries"] = Value::Array(entries);
    value["children"] = json!([child]);
    let board = standings::parse(&serde_json::to_vec(&value).unwrap(), "nhl", 0).unwrap();
    assert_eq!(board.data.groups[0].entries.len(), 100);

    let mut entry = first;
    let mut stats = (0..61)
        .map(|id| json!({"name":format!("stat{id}"),"displayValue":"first"}))
        .collect::<Vec<_>>();
    stats[0] = json!({"name":"rank","displayValue":"1.5","value":1.5});
    stats[1] = stats[2].clone(); // First displayed value wins for duplicate stat names.
    entry["stats"] = Value::Array(stats);
    value["children"][0]["standings"]["entries"] = json!([entry]);
    let board = standings::parse(&serde_json::to_vec(&value).unwrap(), "nhl", 0).unwrap();
    let entry = &board.data.groups[0].entries[0];
    assert_eq!(entry.rank, None);
    assert_eq!(entry.stats.len(), 59);
    assert!(!entry.stats.contains_key("stat60"));

    let first_group = value["children"][0].clone();
    value["children"] = Value::Array(
        (1..=21)
            .map(|id| {
                let mut group = first_group.clone();
                group["id"] = id.to_string().into();
                group["uid"] = format!("s:70~l:90~g:{id}").into();
                group
            })
            .collect(),
    );
    assert_eq!(
        standings::parse(&serde_json::to_vec(&value).unwrap(), "nhl", 0)
            .unwrap()
            .data
            .groups
            .len(),
        20
    );
}

#[test]
fn standings_refuse_foreign_or_excessively_nested_hierarchies() {
    let mut value: Value = serde_json::from_slice(STANDINGS).unwrap();
    value["children"][0]["uid"] = "s:40~l:46~g:7".into();
    assert!(standings::parse(&serde_json::to_vec(&value).unwrap(), "nhl", 0).is_err());
    let empty = json!({"uid":"s:70~l:90","id":"9","name":"NHL","children":[]});
    assert!(
        standings::parse(&serde_json::to_vec(&empty).unwrap(), "nhl", 0)
            .unwrap()
            .data
            .groups
            .is_empty()
    );
    let mut nested = empty;
    for _ in 0..10 {
        nested = json!({"uid":"s:70~l:90","id":"9","name":"NHL","children":[nested]});
    }
    assert!(standings::parse(&serde_json::to_vec(&nested).unwrap(), "nhl", 0).is_err());
}

#[test]
fn only_exact_public_png_catalog_urls_survive_normalization() {
    let approved = "https://a.espncdn.com/i/teamlogos/nhl/500/bos.png";
    assert_eq!(public_logo(approved).as_deref(), Some(approved));
    for raw in [
        "http://a.espncdn.com/i/teamlogos/nhl/500/bos.png",
        "https://other.example/i/teamlogos/nhl/500/bos.png",
        "https://a.espncdn.com.evil.example/i/teamlogos/nhl/500/bos.png",
        "https://a.espncdn.com:443/i/teamlogos/nhl/500/bos.png",
        "https://a.espncdn.com/i/teamlogos/../private.png",
        "https://a.espncdn.com/i/teamlogos/%2e%2e/private.png",
        "https://a.espncdn.com/i/teamlogos/nhl/500/bos.png?token=private",
        "https://a.espncdn.com/i/teamlogos/nhl/500/bos.svg",
    ] {
        assert!(public_logo(raw).is_none(), "{raw}");
    }
    let mut value = fixture();
    value["events"][0]["competitions"][0]["competitors"][0]["team"]["logo"] =
        "https://unapproved.example/pixel.png".into();
    let board = parse_value(&value).unwrap();
    assert!(board.data.events[0].home.team.logo.is_none());
}

#[test]
fn portable_prepare_complete_binds_exact_operation_and_has_no_account_input() {
    let input = request();
    let transport = prepare(&input).unwrap();
    assert_eq!(transport["maxBytes"], 2 * 1024 * 1024);
    let board = complete(&input, OBSERVED, 0).unwrap();
    assert_eq!(board["events"][0]["id"], "401892823");
    let mut wrong = input.clone();
    wrong["league"] = "nba".into();
    assert!(complete(&wrong, OBSERVED, 0).is_err());
    let mut private = input;
    private["token"] = "never-forward".into();
    assert!(prepare(&private).is_err());
    assert!(complete(&private, OBSERVED, 0).is_err());
}
