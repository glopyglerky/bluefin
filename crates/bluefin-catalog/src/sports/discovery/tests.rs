use super::*;
const NOW: u64 = 1_795_000_000;
fn raw(name: &str) -> Value {
    serde_json::from_str(match name {
        "sports" => include_str!("fixtures/sports-index.json"),
        "soccer" => include_str!("fixtures/soccer-directory.json"),
        "metadata" => include_str!("fixtures/laliga-metadata.json"),
        "football" => include_str!("fixtures/college-football.json"),
        "basketball" => include_str!("fixtures/womens-basketball.json"),
        "rugby" => include_str!("fixtures/rugby.json"),
        "afl" => include_str!("fixtures/afl.json"),
        "tennis" => include_str!("fixtures/tennis.json"),
        "golf" => include_str!("fixtures/golf.json"),
        "racing" => include_str!("fixtures/racing.json"),
        "mma" => include_str!("fixtures/mma.json"),
        "unsupported" => include_str!("fixtures/unsupported-volleyball.json"),
        "empty" => include_str!("fixtures/empty-mma.json"),
        "football-summary" => include_str!("fixtures/college-football-summary.json"),
        "basketball-summary" => include_str!("fixtures/womens-basketball-summary.json"),
        "soccer-summary" => include_str!("fixtures/laliga-summary.json"),
        _ => panic!("unknown primary fixture"),
    })
    .unwrap()
}
fn run(input: &Value, raw: &Value) -> Result<Value> {
    complete(input, &serde_json::to_vec(raw).unwrap(), NOW)
}
fn board(key: &str) -> Value {
    json!({"operation":"publicSportsCompetition","competitionId":key,"date":"2026-11-29"})
}
fn events(key: &str, id: &Value) -> Value {
    json!({"operation":"publicSportsEventContests","competitionId":key,"date":"2026-11-29","eventId":id})
}
fn selected(key: &str, event_id: &Value, contest: &Value) -> Value {
    let mut input = json!({"operation":"publicSportsContest","competitionId":key,"date":"2026-11-29","eventId":event_id,"contestId":contest["id"]});
    if matches!(contest["kind"].as_str(), Some("teamMatch" | "athleteMatch")) {
        input["participantIds"] = json!(
            contest["participants"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["id"].clone())
                .collect::<Vec<_>>()
        );
    }
    input
}
#[test]
fn requests_keep_fixed_origins_and_reject_private_authority_before_network() {
    let good = board("espn:soccer:esp.1");
    let prepared = prepare(&good).unwrap();
    assert_eq!(
        prepared["url"],
        "https://site.api.espn.com/apis/site/v2/sports/soccer/esp.1/scoreboard?dates=20261129"
    );
    for (field, value) in [
        ("token", json!("secret")),
        ("url", json!("https://example.org")),
        ("server", json!("https://example.org")),
        ("clientPlatform", json!("arbitrary")),
        ("eventId", json!("unexpected")),
    ] {
        let mut input = good.clone();
        input[field] = value;
        assert!(prepare(&input).is_err(), "{field}");
    }
    for key in [
        "espn:soccer:../eng.1",
        "espn:soccer:eng.1?token=x",
        "espn:Soccer:eng.1",
        "espn:soc_cer:eng.league_cup",
        "https://site.api.espn.com",
        "espn:foo:",
        "espn:foo:%2f",
    ] {
        let mut input = good.clone();
        input["competitionId"] = json!(key);
        assert!(prepare(&input).is_err(), "{key}");
    }
    for date in ["2026-02-29", "2026-13-01", "2026-11-29&x=1"] {
        let mut input = good.clone();
        input["date"] = json!(date);
        assert!(prepare(&input).is_err());
    }
}
#[test]
fn provider_directory_discovers_real_sports_without_a_seven_league_list() {
    let response = run(
        &json!({"operation":"publicSportsDirectory"}),
        &raw("sports"),
    )
    .unwrap();
    assert_eq!(response["kind"], "sports");
    assert_eq!(response["items"].as_array().unwrap().len(), 17);
    assert!(
        response["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["sport"] == "tennis")
    );
    assert!(
        response["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["sport"] == "cricket")
    );
    assert_eq!(response["availability"], "ready");
}
#[test]
fn real_soccer_directory_pages_are_scope_bound_and_metadata_names_are_explicit() {
    let input = json!({"operation":"publicSportsDirectory","sport":"soccer"});
    let response = run(&input, &raw("soccer")).unwrap();
    assert_eq!(response["items"].as_array().unwrap().len(), 20);
    assert_eq!(response["total"], 220);
    assert_eq!(response["items"][0]["id"], "espn:soccer:fifa.world");
    assert_eq!(response["items"][0]["nameStatus"], "providerKey");
    assert_eq!(response["items"][9]["id"], "espn:soccer:eng.league_cup");
    assert_eq!(
        prepare(&board("espn:soccer:eng.league_cup")).unwrap()["url"],
        "https://site.api.espn.com/apis/site/v2/sports/soccer/eng.league_cup/scoreboard?dates=20261129"
    );
    let cursor = response["nextCursor"].clone();
    assert!(cursor.is_string());
    let next = json!({"operation":"publicSportsDirectory","sport":"soccer","cursor":cursor});
    assert!(
        prepare(&next).unwrap()["url"]
            .as_str()
            .unwrap()
            .ends_with("page=2")
    );
    let mut wrong = next.clone();
    wrong["sport"] = json!("hockey");
    assert!(prepare(&wrong).is_err());
    assert!(run(&next, &raw("soccer")).is_err()); // page one cannot masquerade as page two
}
#[test]
fn league_metadata_requires_exact_core_reference_and_returns_real_name() {
    let input =
        json!({"operation":"publicSportsCompetitionInfo","competitionId":"espn:soccer:esp.1"});
    let response = run(&input, &raw("metadata")).unwrap();
    assert_eq!(response["competition"]["name"], "Spanish LALIGA");
    assert_eq!(response["competition"]["nameStatus"], "publisherName");
    let mut value = raw("metadata");
    value["slug"] = json!("eng.1");
    assert!(run(&input, &value).is_err());
    value = raw("metadata");
    value["$ref"] = json!("http://sports.core.api.espn.pvt/v2/sports/soccer/leagues/esp.1");
    assert!(run(&input, &value).is_err());
}
#[test]
fn observed_team_sports_keep_actual_home_away_and_contest_identity() {
    for (fixture, key) in [
        ("football", "espn:football:college-football"),
        ("basketball", "espn:basketball:womens-college-basketball"),
        ("rugby", "espn:rugby:2009"),
        ("afl", "espn:australian-football:afl"),
    ] {
        let data = raw(fixture);
        let response = run(&board(key), &data).unwrap();
        let event = &response["events"][0];
        assert_eq!(event["kind"], "teamMatch");
        let children = run(&events(key, &event["id"]), &data).unwrap();
        let contest = &children["contests"][0];
        let detail = run(&selected(key, &event["id"], contest), &data).unwrap();
        assert_eq!(
            detail["contest"]["participants"].as_array().unwrap().len(),
            2
        );
        assert!(
            detail["contest"]["participants"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["side"] == "home")
        );
        assert!(
            detail["contest"]["participants"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["side"] == "away")
        );
        assert_eq!(detail["identity"]["eventId"], data["events"][0]["id"]);
    }
}
#[test]
fn tennis_keeps_tournament_groupings_roster_members_and_reported_set_scores() {
    let key = "espn:tennis:atp";
    let data = raw("tennis");
    let response = run(&board(key), &data).unwrap();
    let event = &response["events"][0];
    assert_eq!(event["id"], "339-2026");
    assert_eq!(event["kind"], "tournament");
    let page = run(&events(key, &event["id"]), &data).unwrap();
    assert_eq!(page["total"], 30);
    let doubles = &page["contests"][0];
    assert_eq!(doubles["kind"], "athleteMatch");
    assert_eq!(doubles["grouping"]["name"], "Men's Doubles");
    let detail = run(&selected(key, &event["id"], doubles), &data).unwrap();
    let participant = &detail["contest"]["participants"][0];
    assert_eq!(participant["kind"], "roster");
    assert_eq!(participant["id"], "2725-2434");
    assert_eq!(participant["members"][0]["id"], "2725");
    assert_eq!(participant["segments"][0]["value"], "3.0");
    assert!(participant["segments"][0]["period"].is_null());
    assert_eq!(participant["segments"][2]["tiebreak"], "4");
}
#[test]
fn formula_one_exposes_each_session_and_pages_all_real_drivers() {
    let key = "espn:racing:f1";
    let data = raw("racing");
    let response = run(&board(key), &data).unwrap();
    let event = &response["events"][0];
    assert_eq!(event["id"], "600057450");
    assert_eq!(event["contestCount"], 5);
    let children = run(&events(key, &event["id"]), &data).unwrap();
    assert_eq!(children["contests"].as_array().unwrap().len(), 5);
    let contest = &children["contests"][0];
    assert_eq!(contest["id"], "401839138");
    assert_eq!(contest["kind"], "leaderboard");
    let mut input = selected(key, &event["id"], contest);
    let first = run(&input, &data).unwrap();
    assert_eq!(first["contest"]["participantCount"], 22);
    assert_eq!(
        first["contest"]["participants"].as_array().unwrap().len(),
        20
    );
    assert!(
        first["contest"]["participants"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["side"].is_null())
    );
    input["cursor"] = first["nextCursor"].clone();
    let last = run(&input, &data).unwrap();
    assert_eq!(last["contest"]["participants"].as_array().unwrap().len(), 2);
    assert!(last["nextCursor"].is_null());
}
#[test]
fn complete_golf_field_retains_round_hole_scores_and_every_participant() {
    let key = "espn:golf:pga";
    let data = raw("golf");
    let response = run(&board(key), &data).unwrap();
    let event = &response["events"][0];
    assert_eq!(event["kind"], "leaderboard");
    assert_eq!(event["participantCount"], 147);
    let children = run(&events(key, &event["id"]), &data).unwrap();
    let mut input = selected(key, &event["id"], &children["contests"][0]);
    let mut seen = BTreeSet::new();
    loop {
        let result = run(&input, &data).unwrap();
        assert!(result["contest"]["participants"].as_array().unwrap().len() <= PAGE_SIZE);
        for p in result["contest"]["participants"].as_array().unwrap() {
            assert!(seen.insert(p["id"].as_str().unwrap().to_string()));
        }
        if seen.len() <= 20 {
            let p = &result["contest"]["participants"][0];
            assert_eq!(p["score"], "-16");
            assert_eq!(p["segments"][0]["period"], 1);
            assert_eq!(p["segments"][0]["children"][0]["period"], 10);
        }
        if result["nextCursor"].is_null() {
            break;
        }
        input["cursor"] = result["nextCursor"].clone();
    }
    assert_eq!(seen.len(), 147);
}
#[test]
fn mma_preserves_separate_bouts_without_fabricated_home_and_away() {
    let key = "espn:mma:ufc";
    let data = raw("mma");
    let result = run(&board(key), &data).unwrap();
    let event = &result["events"][0];
    assert_eq!(event["contestCount"], 13);
    let page = run(&events(key, &event["id"]), &data).unwrap();
    assert!(
        page["contests"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["kind"] == "athleteMatch")
    );
    let detail = run(&selected(key, &event["id"], &page["contests"][0]), &data).unwrap();
    assert!(
        detail["contest"]["participants"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["kind"] == "athlete" && p["side"].is_null())
    );
}
#[test]
fn upstream_empty_day_and_unsupported_placeholders_have_distinct_states() {
    let empty = run(&board("espn:mma:ufc"), &raw("empty")).unwrap();
    assert_eq!(empty["availability"], "empty");
    let unknown = run(
        &board("espn:volleyball:womens-college-volleyball"),
        &raw("unsupported"),
    )
    .unwrap();
    assert_eq!(unknown["availability"], "unsupported");
    assert_eq!(unknown["unsupportedRecords"], 16);
    assert_eq!(unknown["events"], json!([]));
    let mut malformed = raw("empty");
    malformed.as_object_mut().unwrap().remove("events");
    assert!(run(&board("espn:mma:ufc"), &malformed).is_err());
}
#[test]
fn exact_match_participants_are_required_and_never_substituted() {
    let key = "espn:football:college-football";
    let data = raw("football");
    let page = run(&events(key, &data["events"][0]["id"]), &data).unwrap();
    let mut input = selected(key, &data["events"][0]["id"], &page["contests"][0]);
    input.as_object_mut().unwrap().remove("participantIds");
    assert!(run(&input, &data).is_err());
    input["participantIds"] = json!(["1", "2"]);
    assert!(run(&input, &data).is_err());
    input["participantIds"] = json!(["1", "1"]);
    assert!(prepare(&input).is_err());
}
#[test]
fn cursor_is_bound_to_exact_event_contest_date_and_current_provider_identity_order() {
    let key = "espn:racing:f1";
    let mut data = raw("racing");
    let event = data["events"][0]["id"].clone();
    let page = run(&events(key, &event), &data).unwrap();
    let mut input = selected(key, &event, &page["contests"][0]);
    let first = run(&input, &data).unwrap();
    input["cursor"] = first["nextCursor"].clone();
    let mut moved = input.clone();
    moved["date"] = json!("2026-11-30");
    assert!(prepare(&moved).is_err());
    moved = input.clone();
    moved["contestId"] = json!("401839139");
    assert!(prepare(&moved).is_err());
    data["events"][0]["competitions"][0]["competitors"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    assert!(run(&input, &data).unwrap_err().contains("Refresh"));
}
#[test]
fn foreign_league_duplicate_event_and_duplicate_participant_fail_closed() {
    let key = "espn:football:college-football";
    let mut value = raw("football");
    value["leagues"][0]["slug"] = json!("nfl");
    assert!(run(&board(key), &value).is_err());
    value = raw("football");
    let duplicate = value["events"][0].clone();
    value["events"].as_array_mut().unwrap().push(duplicate);
    assert!(run(&board(key), &value).is_err());
    value = raw("football");
    let duplicate = value["events"][0]["competitions"][0]["competitors"][0].clone();
    value["events"][0]["competitions"][0]["competitors"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    assert!(run(&board(key), &value).is_err());
}
#[test]
fn provider_listing_handoffs_carry_event_identity_and_no_stream_authority() {
    let key = "espn:football:college-football";
    let data = raw("football");
    let input = events(key, &data["events"][0]["id"]);
    let value = run(&input, &data).unwrap();
    assert_eq!(value["coverage"]["event"]["competitionId"], key);
    assert_eq!(value["coverage"]["scope"], "event");
    for offer in value["coverage"]["offers"].as_array().unwrap() {
        assert_eq!(offer["playback"], "sourceOnly");
        assert_eq!(offer["territory"], "unverified");
        assert_eq!(offer["entitlement"], "unknown");
        assert!(offer.get("streamUrl").is_none());
        assert!(
            offer["sourceUrl"]
                .as_str()
                .unwrap()
                .starts_with("https://www.espn.com/college-football/game/_/gameId/")
        );
    }
    let mut bad = data.clone();
    for link in bad["events"][0]["links"].as_array_mut().unwrap() {
        link["href"] = json!("https://video.example.test/live.m3u8");
    }
    let result = run(&input, &bad).unwrap();
    assert!(result["event"]["sourceUrl"].is_null());
    assert_eq!(result["coverage"]["offers"], json!([]));
}
#[test]
fn request_and_provider_bounds_reject_oversized_continuations_and_collections() {
    let mut input = board("espn:golf:pga");
    input["cursor"] = json!("a".repeat(1025));
    assert!(prepare(&input).is_err());
    assert!(complete(&board("espn:golf:pga"), &vec![b' '; MAX_BYTES + 1], NOW).is_err());
    let mut data = raw("racing");
    let p = data["events"][0]["competitions"][0]["competitors"][0].clone();
    data["events"][0]["competitions"][0]["competitors"] = json!(vec![p; MAX_PARTICIPANTS + 1]);
    assert!(run(&board("espn:racing:f1"), &data).is_err());
}
#[test]
fn actual_periods_and_missing_optional_state_are_not_replaced_by_array_positions() {
    let key = "espn:tennis:atp";
    let data = raw("tennis");
    let page = run(&events(key, &data["events"][0]["id"]), &data).unwrap();
    let input = selected(key, &data["events"][0]["id"], &page["contests"][0]);
    let detail = run(&input, &data).unwrap();
    assert!(detail["contest"]["participants"][0]["segments"][0]["period"].is_null());
    assert_eq!(detail["contest"]["status"]["state"], "post");
    assert_eq!(detail["contest"]["state"], json!({}));
    assert!(detail["contest"]["participants"][0]["segments"][0]["label"].is_null());
}
#[test]
fn typed_following_matches_exact_competition_kind_and_verified_roster_member() {
    let key = CompetitionKey::parse("espn:tennis:atp").unwrap();
    let data = raw("tennis");
    let page = run(&events(&key.id(), &data["events"][0]["id"]), &data).unwrap();
    let c = &page["contests"][0];
    let target = FollowTarget {
        competition_id: key.id(),
        participant_kind: "roster".into(),
        participant_id: "2725-2434".into(),
    };
    assert!(target.matches(&key, c));
    let mut wrong = target.clone();
    wrong.participant_kind = "team".into();
    assert!(!wrong.matches(&key, c));
    let athlete = FollowTarget {
        competition_id: key.id(),
        participant_kind: "athlete".into(),
        participant_id: "2725".into(),
    };
    assert!(athlete.matches(&key, c));
    assert!(!athlete.matches(&CompetitionKey::parse("espn:tennis:wta").unwrap(), c));
    assert_eq!(
        legacy_follow_target("espn:nhl:1").unwrap().competition_id,
        "espn:hockey:nhl"
    );
    assert!(legacy_follow_target("espn:unknown:1").is_none());
}
#[test]
fn existing_shared_prepare_complete_serialization_accepts_all_additive_operations() {
    for (input, fixture) in [
        (json!({"operation":"publicSportsDirectory"}), "sports"),
        (
            json!({"operation":"publicSportsCompetitionInfo","competitionId":"espn:soccer:esp.1"}),
            "metadata",
        ),
        (board("espn:mma:ufc"), "mma"),
        (events("espn:mma:ufc", &json!("600062700")), "mma"),
    ] {
        assert_eq!(
            super::super::prepare(&input).unwrap(),
            prepare(&input).unwrap()
        );
        assert_eq!(
            super::super::complete(&input, &serde_json::to_vec(&raw(fixture)).unwrap(), NOW)
                .unwrap(),
            run(&input, &raw(fixture)).unwrap()
        );
    }
    assert_eq!(
        CompetitionKey::parse("epl").unwrap().id(),
        "espn:soccer:eng.1"
    );
    assert!(
        super::super::prepare(
            &json!({"operation":"publicSportsScoreboard","league":"epl","date":"2026-11-29"})
        )
        .is_ok()
    );
}

fn summary_request(key: &str, data: &Value) -> Value {
    let c = &data["header"]["competitions"][0];
    let entries = c["competitors"].as_array().unwrap();
    let home = entries.iter().find(|v| v["homeAway"] == "home").unwrap();
    let away = entries.iter().find(|v| v["homeAway"] == "away").unwrap();
    json!({"operation":"publicSportsContest","competitionId":key,"date":"2026-11-29",
        "eventId":data["header"]["id"],"contestId":c["id"],
        "participantIds":[home["team"]["id"],away["team"]["id"]],"detail":true})
}
#[test]
fn observed_team_summaries_reuse_paired_statistics_and_available_play_history() {
    for (fixture, key, min_stats, min_plays) in [
        (
            "football-summary",
            "espn:football:college-football",
            10,
            100,
        ),
        (
            "basketball-summary",
            "espn:basketball:womens-college-basketball",
            20,
            400,
        ),
        ("soccer-summary", "espn:soccer:esp.1", 20, 1),
    ] {
        let data = raw(fixture);
        let input = summary_request(key, &data);
        assert!(
            prepare(&input).unwrap()["url"]
                .as_str()
                .unwrap()
                .contains("/summary?event=")
        );
        let result = run(&input, &data).unwrap();
        let c = &result["contest"];
        assert_eq!(c["detailCapabilities"]["source"], "summary");
        assert_eq!(c["detailCapabilities"]["stats"], "available");
        assert_eq!(c["detailCapabilities"]["plays"], "available");
        assert!(c["stats"].as_array().unwrap().len() >= min_stats);
        assert!(c["plays"].as_array().unwrap().len() >= min_plays);
        assert_eq!(
            &c["latestPlay"],
            c["plays"].as_array().unwrap().last().unwrap()
        );
        assert_eq!(c["reportedState"]["latestPlay"], c["latestPlay"]);
        assert_eq!(
            result["identity"]["participantIds"],
            input["participantIds"]
        );
    }
}
#[test]
fn detailed_summary_rejects_different_event_contest_league_or_pair() {
    let data = raw("football-summary");
    let input = summary_request("espn:football:college-football", &data);
    for mutate in [0, 1, 2, 3] {
        let mut wrong = data.clone();
        match mutate {
            0 => wrong["header"]["id"] = json!("401000000"),
            1 => wrong["header"]["competitions"][0]["id"] = json!("401000000"),
            2 => wrong["header"]["league"]["slug"] = json!("nfl"),
            _ => wrong["header"]["competitions"][0]["competitors"][0]["team"]["id"] = json!("999"),
        }
        assert!(run(&input, &wrong).is_err());
    }
    let mut wrong = input.clone();
    wrong["participantIds"].as_array_mut().unwrap().reverse();
    assert!(run(&wrong, &data).is_err());
    let mut wrong = input.clone();
    wrong["competitionId"] = json!("espn:tennis:atp");
    assert!(prepare(&wrong).is_err());
}
#[test]
fn detailed_capabilities_distinguish_current_missing_data_from_unsupported_formats() {
    let mut data = raw("basketball-summary");
    let input = summary_request("espn:basketball:womens-college-basketball", &data);
    for name in ["boxscore", "plays", "keyEvents", "drives"] {
        data.as_object_mut().unwrap().remove(name);
    }
    let result = run(&input, &data).unwrap();
    assert_eq!(result["contest"]["detailCapabilities"]["summary"], true);
    assert_eq!(
        result["contest"]["detailCapabilities"]["stats"],
        "notReported"
    );
    assert_eq!(
        result["contest"]["detailCapabilities"]["plays"],
        "notReported"
    );
    assert_eq!(result["contest"]["plays"], json!([]));
    assert!(result["contest"]["latestPlay"].is_null());
    let racing = raw("racing");
    let key = "espn:racing:f1";
    let page = run(&events(key, &racing["events"][0]["id"]), &racing).unwrap();
    assert_eq!(page["contests"][0]["detailCapabilities"]["summary"], false);
    assert_eq!(
        page["contests"][0]["detailCapabilities"]["plays"],
        "unsupported"
    );
    let key = "espn:football:college-football";
    let mut nested = raw("football");
    nested["events"][0]["competitions"][0]["id"] = json!("401000001");
    let page = run(&events(key, &nested["events"][0]["id"]), &nested).unwrap();
    assert_eq!(page["contests"][0]["kind"], "teamMatch");
    assert_eq!(page["contests"][0]["detailCapabilities"]["summary"], false);
}

#[test]
fn following_searches_beyond_first_page_and_keeps_typed_live_contest_identity() {
    let mut data = raw("racing");
    let key = "espn:racing:f1";
    let entries = data["events"][0]["competitions"].as_array_mut().unwrap();
    for entry in entries.iter_mut() {
        entry["status"]["type"]["state"] = json!("post");
    }
    let race = entries.last_mut().unwrap();
    race["status"]["type"]["state"] = json!("in");
    let id = race["competitors"].as_array().unwrap().last().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let contest_id = race["id"].clone();
    let target = FollowTarget {
        competition_id: key.into(),
        participant_kind: "athlete".into(),
        participant_id: id.clone(),
    };
    let result = followed_contests(
        &board(key),
        &serde_json::to_vec(&data).unwrap(),
        core::slice::from_ref(&target),
        NOW,
    )
    .unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0]["identity"]["contestId"], contest_id);
    assert!(result[0]["identity"]["participantIds"].is_null());
    assert!(
        result[0]["contest"]["participants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == id)
    );
    let mut foreign = target;
    foreign.competition_id = "espn:racing:irl".into();
    assert!(
        followed_contests(
            &board(key),
            &serde_json::to_vec(&data).unwrap(),
            &[foreign],
            NOW
        )
        .is_err()
    );
}
