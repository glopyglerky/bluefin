use super::*;

fn list<'a>(value: &'a Value, key: &str, max: usize) -> Result<&'a [Value]> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(v)) if v.len() <= max => Ok(v),
        _ => Err(err("Provider sports collection is malformed or too large")),
    }
}
fn status(raw: &Value) -> Value {
    let state = match raw["type"]["state"].as_str() {
        Some("pre") => "pre",
        Some("in") => "in",
        Some("post") => "post",
        _ => "unknown",
    };
    json!({"state":state,"detail":text(&raw["type"]["detail"],256).or_else(||text(&raw["type"]["description"],256)),
        "period":raw["period"].as_u64().filter(|v|*v<=10000),"clock":text(&raw["displayClock"],64),
        "completed":raw["type"]["completed"].as_bool()})
}
fn metric(raw: &Value) -> Option<Value> {
    let name = text(&raw["name"], 96)?;
    let label = text(&raw["displayName"], 128)
        .or_else(|| text(&raw["label"], 128))
        .unwrap_or_else(|| name.clone());
    let value = scalar(&raw["displayValue"], 128).or_else(|| scalar(&raw["value"], 128))?;
    Some(json!({"name":name,"label":label,"value":value}))
}
fn metrics(raw: &Value) -> Result<Vec<Value>> {
    let rows = raw.as_array().map(Vec::as_slice).unwrap_or(&[]);
    if rows.len() > 100 {
        return Err(err("Too many participant statistics"));
    }
    let mut seen = BTreeSet::new();
    Ok(rows
        .iter()
        .filter_map(metric)
        .filter(|m| seen.insert(m["name"].as_str().unwrap_or("").to_string()))
        .take(20)
        .collect())
}
fn segments(raw: &Value, depth: usize, budget: &mut usize) -> Result<Vec<Value>> {
    let Some(rows) = raw.as_array() else {
        return Ok(vec![]);
    };
    if rows.len() > 100 || depth > 2 {
        return Err(err("Too many score segments"));
    }
    let mut result = Vec::new();
    for row in rows {
        *budget += 1;
        if *budget > 256 {
            return Err(err("Too many score segments"));
        }
        let value = scalar(&row["displayValue"], 64).or_else(|| scalar(&row["value"], 64));
        if value.is_none() {
            continue;
        }
        let children = if row["linescores"].is_array() {
            segments(&row["linescores"], depth + 1, budget)?
        } else {
            vec![]
        };
        result.push(json!({"period":row["period"].as_u64().filter(|v|*v<=10000),
            "label":text(&row["label"],64).or_else(||text(&row["displayName"],64)),
            "value":value,"tiebreak":scalar(&row["tiebreak"],32),"winner":row["winner"].as_bool(),"children":children}));
    }
    Ok(result)
}
fn athlete_link_id(raw: &Value) -> Option<String> {
    for link in raw["links"].as_array()? {
        let Some(href) = link["href"].as_str() else {
            continue;
        };
        let Ok(u) = Url::parse(href) else { continue };
        if u.scheme() != "https"
            || u.host_str() != Some("www.espn.com")
            || u.port().is_some()
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
        {
            continue;
        }
        let path = u.path().trim_matches('/').split('/').collect::<Vec<_>>();
        if path.len() >= 5
            && path[1] == "player"
            && path[2] == "_"
            && path[3] == "id"
            && super::super::valid_id(path[4])
        {
            return Some(path[4].into());
        }
    }
    None
}
fn participant(raw: &Value) -> Result<Value> {
    let id = raw["id"]
        .as_str()
        .filter(|v| identifier(v))
        .ok_or_else(|| err("Invalid participant identity"))?;
    let (kind, entity) = if raw["team"].is_object() {
        if raw["type"] != "team" || raw["team"]["id"].as_str() != Some(id) {
            return Err(err("Different provider team identity"));
        }
        ("team", &raw["team"])
    } else if raw["roster"].is_object() {
        if raw["type"] != "team" {
            return Err(err("Invalid roster participant"));
        }
        ("roster", &raw["roster"])
    } else if raw["athlete"].is_object() {
        if raw["type"] != "athlete"
            || raw["athlete"]
                .get("id")
                .is_some_and(|v| v.as_str() != Some(id))
        {
            return Err(err("Different athlete identity"));
        }
        ("athlete", &raw["athlete"])
    } else {
        return Err(err("Unsupported participant type"));
    };
    let name = text(&entity["displayName"], 256)
        .or_else(|| text(&entity["fullName"], 256))
        .ok_or_else(|| err("Missing participant name"))?;
    let mut members = Vec::new();
    if kind == "roster" {
        let athletes = list(entity, "athletes", 4)?;
        if athletes.is_empty() {
            return Err(err("Empty participant roster"));
        }
        for athlete in athletes {
            let name = text(&athlete["displayName"], 256)
                .or_else(|| text(&athlete["fullName"], 256))
                .ok_or_else(|| err("Missing roster member name"))?;
            let member_id = athlete["id"]
                .as_str()
                .filter(|v| identifier(v))
                .map(String::from)
                .or_else(|| athlete_link_id(athlete));
            members.push(json!({"id":member_id,"name":name}));
        }
    }
    let side = raw["homeAway"]
        .as_str()
        .filter(|v| matches!(*v, "home" | "away"));
    Ok(
        json!({"id":id,"kind":kind,"name":name,"abbreviation":text(&entity["abbreviation"],32),
        "shortName":text(&entity["shortName"],128).or_else(||text(&entity["shortDisplayName"],128)),
        "side":side,"order":raw["order"].as_u64().filter(|v|*v<=10000),
        "score":scalar(&raw["score"],64),"winner":raw["winner"].as_bool(),
        "segments":segments(&raw["linescores"],0,&mut 0)?,"metrics":metrics(&raw["statistics"])?,"members":members,
        "logo":entity["logo"].as_str().and_then(super::super::public_logo)}),
    )
}
fn contest_kind(key: &CompetitionKey, participants: &[Value]) -> &'static str {
    if participants.len() == 2
        && participants.iter().all(|v| v["kind"] == "team")
        && participants.iter().any(|v| v["side"] == "home")
        && participants.iter().any(|v| v["side"] == "away")
    {
        return "teamMatch";
    }
    if participants.len() == 2
        && participants
            .iter()
            .all(|v| matches!(v["kind"].as_str(), Some("athlete" | "roster")))
    {
        return "athleteMatch";
    }
    if matches!(key.sport.as_str(), "golf" | "racing")
        && participants.iter().all(|v| v["kind"] == "athlete")
    {
        return "leaderboard";
    }
    "unsupported"
}
fn contest(
    key: &CompetitionKey,
    event: &Value,
    raw: &Value,
    grouping: Option<&Value>,
) -> Result<Value> {
    let id = raw["id"]
        .as_str()
        .filter(|v| identifier(v))
        .ok_or_else(|| err("Missing contest identity"))?;
    let mut participants = Vec::new();
    let mut seen = BTreeSet::new();
    for row in list(raw, "competitors", MAX_PARTICIPANTS)? {
        let p = participant(row)?;
        if !seen.insert(p["id"].as_str().unwrap_or("").to_string()) {
            return Err(err("Repeated contest participant"));
        }
        participants.push(p);
    }
    let kind = contest_kind(key, &participants);
    if kind == "teamMatch" {
        participants.sort_by_key(|p| if p["side"] == "home" { 0 } else { 1 });
    }
    let name = text(&raw["name"], 256)
        .or_else(|| text(&raw["type"]["text"], 128))
        .or_else(|| text(&raw["type"]["abbreviation"], 128))
        .or_else(|| text(&raw["round"]["displayName"], 128))
        .or_else(|| text(&event["name"], 256));
    let grouping =
        grouping.map(|g| json!({"id":text(&g["id"],64),"name":text(&g["displayName"],128)}));
    // These are reported coordinates/counts only; no position is inferred from list order.
    let situation = &raw["situation"];
    let possession = situation["possession"]
        .as_str()
        .filter(|id| participants.iter().any(|v| v["id"].as_str() == Some(*id)));
    let live = raw["status"]["type"]["state"] == "in";
    let state = if live {
        json!({
            "possessionParticipantId":possession,
            "downAndDistance":text(&situation["downDistanceText"],128).or_else(||text(&situation["shortDownDistanceText"],128)),
            "yardsToEndzone":situation["yardsToEndzone"].as_u64().filter(|v|*v<=100),
            "balls":situation["balls"].as_u64().filter(|v|*v<=4),"strikes":situation["strikes"].as_u64().filter(|v|*v<=3),
            "outs":situation["outs"].as_u64().filter(|v|*v<=3),
            "onFirst":situation["onFirst"].as_bool(),"onSecond":situation["onSecond"].as_bool(),"onThird":situation["onThird"].as_bool()
        })
    } else {
        json!({})
    };
    let supported = kind == "teamMatch"
        && summary_supported(key)
        && event["id"].as_str() == Some(id)
        && super::super::valid_id(id)
        && participants
            .iter()
            .all(|p| p["id"].as_str().is_some_and(super::super::valid_id));
    let has_metrics = participants
        .iter()
        .any(|p| p["metrics"].as_array().is_some_and(|v| !v.is_empty()));
    let has_state = state
        .as_object()
        .is_some_and(|v| v.values().any(|v| !v.is_null()));
    Ok(json!({"id":id,"kind":kind,"name":name,"grouping":grouping,
        "date":raw["date"].as_str().and_then(timestamp),"endDate":raw["endDate"].as_str().and_then(timestamp),
        "status":status(&raw["status"]),"round":text(&raw["round"]["displayName"],128),
        "participantCount":participants.len(),"participants":participants,"state":state,
        "playByPlayAvailable":raw["playByPlayAvailable"].as_bool(),
        "stats":[],"plays":[],"latestPlay":null,"reportedState":null,"football":null,"drives":[],
        "detailCapabilities":{"summary":supported,"stats":if has_metrics{"available"}else{"notReported"},
            "plays":if supported{"notReported"}else{"unsupported"},"state":if has_state{"available"}else{"notReported"},"source":"scoreboard"}}))
}
fn contests(key: &CompetitionKey, event: &Value) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in list(event, "competitions", MAX_CONTESTS)? {
        let normalized = contest(key, event, raw, None)?;
        if !seen.insert(normalized["id"].as_str().unwrap_or("").to_string()) {
            return Err(err("Repeated event contest"));
        }
        rows.push(normalized);
    }
    for group in list(event, "groupings", 32)? {
        for raw in list(group, "competitions", MAX_CONTESTS)? {
            let normalized = contest(key, event, raw, Some(&group["grouping"]))?;
            if !seen.insert(normalized["id"].as_str().unwrap_or("").to_string()) {
                return Err(err("Repeated grouped contest"));
            }
            rows.push(normalized);
            if rows.len() > MAX_CONTESTS {
                return Err(err("Too many event contests"));
            }
        }
    }
    Ok(rows)
}
fn event_source(key: &CompetitionKey, event: &Value) -> Option<String> {
    let id = event["id"].as_str()?;
    for link in event["links"].as_array()? {
        if !link["rel"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == "summary"))
        {
            continue;
        }
        let Some(raw) = link["href"].as_str() else {
            continue;
        };
        if raw.len() > 1024
            || !raw.is_ascii()
            || raw.contains('%')
            || raw.contains('\\')
            || raw.contains("..")
        {
            continue;
        }
        let Ok(u) = Url::parse(raw) else { continue };
        if u.scheme() != "https"
            || u.host_str() != Some("www.espn.com")
            || u.port().is_some()
            || !u.username().is_empty()
            || u.password().is_some()
            || u.fragment().is_some()
        {
            continue;
        }
        let segments = u.path().trim_matches('/').split('/').collect::<Vec<_>>();
        let prefix = segments.first().copied().unwrap_or("");
        let allowed_prefix = match key.sport.as_str() {
            "soccer" | "rugby" | "tennis" | "golf" | "mma" => prefix == key.sport,
            "australian-football" => prefix == "afl",
            "racing" => prefix == key.slug || prefix == "racing",
            _ => prefix == key.slug || prefix == key.sport,
        };
        if !allowed_prefix {
            continue;
        }
        if key.sport == "golf" {
            if u.path() == "/golf/leaderboard"
                && u.query() == Some(format!("tournamentId={id}").as_str())
            {
                return Some(u.to_string());
            }
        } else if u.query().is_none()
            && segments
                .windows(2)
                .any(|parts| matches!(parts[0], "gameId" | "eventId" | "id") && parts[1] == id)
        {
            return Some(u.to_string());
        }
    }
    None
}
fn coverage(raw: &Value, url: Option<&str>, now: u64) -> Result<Value> {
    let Some(url) = url else {
        return Ok(
            json!({"observedAt":utc_timestamp(now)?,"offers":[],"scope":"event","playback":"sourceOnly"}),
        );
    };
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |name: String,
                   medium: &str,
                   country: Option<String>,
                   market: Option<String>,
                   language: Option<String>| {
        let identity = digest(&[
            url.into(),
            name.clone(),
            medium.into(),
            country.clone().unwrap_or_default(),
            market.clone().unwrap_or_default(),
            language.clone().unwrap_or_default(),
        ]);
        if seen.insert(identity.clone()) && rows.len() < 32 {
            rows.push(json!({"id":format!("espn-listing:{identity}"),"broadcaster":name,"medium":medium,
                "reportedCountry":country,"market":market,"language":language,"territory":"unverified",
                "carriage":"providerListing","entitlement":"unknown","playback":"sourceOnly","sourceUrl":url}));
        }
    };
    for comp in list(raw, "competitions", MAX_CONTESTS)? {
        for row in list(comp, "geoBroadcasts", 64)? {
            let Some(name) =
                text(&row["media"]["shortName"], 160).or_else(|| text(&row["media"]["name"], 160))
            else {
                continue;
            };
            let raw_type = row["type"]["shortName"].as_str().unwrap_or("");
            let medium = match raw_type.to_ascii_lowercase().as_str() {
                "tv" | "television" => "television",
                "radio" => "radio",
                "stream" | "streaming" | "online" => "online",
                _ => "unknown",
            };
            let country = text(&row["market"]["country"], 2)
                .filter(|v| v.bytes().all(|b| b.is_ascii_uppercase()));
            add(
                name,
                medium,
                country,
                text(&row["market"]["type"], 64),
                text(&row["lang"], 16),
            );
        }
        for broadcast in list(comp, "broadcasts", 64)? {
            for name in list(broadcast, "names", 32)?
                .iter()
                .filter_map(|v| text(v, 160))
            {
                add(name, "unknown", None, text(&broadcast["market"], 64), None);
            }
        }
    }
    Ok(
        json!({"observedAt":utc_timestamp(now)?,"offers":rows,"scope":"event","playback":"sourceOnly"}),
    )
}
fn event_summary(key: &CompetitionKey, event: &Value, contests: &[Value]) -> Result<Value> {
    let id = event["id"]
        .as_str()
        .filter(|v| identifier(v))
        .ok_or_else(|| err("Missing provider event identity"))?;
    let name = text(&event["name"], 256).ok_or_else(|| err("Missing provider event name"))?;
    let kind = if contests.len() == 1 {
        contests[0]["kind"].as_str().unwrap_or("unsupported")
    } else if !contests.is_empty() || event.get("groupings").is_some() {
        "tournament"
    } else {
        "unsupported"
    };
    let preview = if contests.len() == 1 {
        contests[0]["participants"]
            .as_array()
            .into_iter()
            .flatten()
            .take(2)
            .cloned()
            .collect::<Vec<_>>()
    } else {
        vec![]
    };
    Ok(
        json!({"id":id,"kind":kind,"name":name,"date":event["date"].as_str().and_then(timestamp),
        "endDate":event["endDate"].as_str().and_then(timestamp),"status":status(&event["status"]),
        "sourceUrl":event_source(key,event),"contestCount":contests.len(),
        "participantCount":if contests.len()==1{contests[0]["participantCount"].clone()}else{Value::Null},
        "participants":preview}),
    )
}
fn summary(mut contest: Value) -> Value {
    if let Some(rows) = contest["participants"].as_array() {
        contest["participants"] = Value::Array(rows.iter().take(2).cloned().collect());
    }
    contest
}
type NormalizedEvents<'a> = (Value, Vec<(&'a Value, Value, Vec<Value>)>, usize);
fn normalized_events<'a>(request: &Request, raw: &'a Value) -> Result<NormalizedEvents<'a>> {
    let key = request.competition.as_ref().expect("validated competition");
    let leagues = list(raw, "leagues", 20)?;
    let league = leagues
        .iter()
        .find(|v| v["slug"] == key.slug)
        .ok_or_else(|| err("The provider returned a different competition"))?;
    let name =
        text(&league["name"], 256).ok_or_else(|| err("Missing provider competition name"))?;
    let competition = competition_record(key, Some(name), text(&league["abbreviation"], 64));
    if !raw["events"].is_array() {
        return Err(err("Missing provider event collection"));
    }
    let events = list(raw, "events", 512)?;
    let mut valid = Vec::new();
    let mut unsupported = 0;
    let mut seen = BTreeSet::new();
    let mut total_contests = 0;
    for event in events {
        // An upstream placeholder is unsupported data, never a fabricated empty day.
        if !event["id"].as_str().is_some_and(identifier) || text(&event["name"], 256).is_none() {
            unsupported += 1;
            continue;
        }
        let normalized = contests(key, event)?;
        total_contests += normalized.len();
        if total_contests > MAX_CONTESTS {
            return Err(err("Too many competition contests"));
        }
        let summary = event_summary(key, event, &normalized)?;
        if !seen.insert(summary["id"].as_str().unwrap_or("").to_string()) {
            return Err(err("Repeated provider event identity"));
        }
        valid.push((event, summary, normalized));
    }
    Ok((competition, valid, unsupported))
}
pub(super) fn complete(request: &Request, raw: &Value, now: u64) -> Result<Value> {
    let key = request.competition.as_ref().expect("validated competition");
    let (competition, valid, unsupported) = normalized_events(request, raw)?;
    let unsupported_events = valid
        .iter()
        .filter(|(_, event, _)| event["kind"] == "unsupported")
        .count();
    let mut result = json!({"schema":1,"provider":"ESPN","competition":competition,"date":request.date,
        "fetchedAt":utc_timestamp(now)?,"stale":false,"sourceUrl":request.url(),
        "dataAuthorization":"operatorEvidenceRequired","unsupportedRecords":unsupported,
        "availability":if valid.is_empty(){if unsupported>0{"unsupported"}else{"empty"}}else if unsupported_events==valid.len(){"unsupported"}else if unsupported>0||unsupported_events>0{"partial"}else{"ready"}});
    if request.operation == "publicSportsCompetition" {
        let summaries = valid.iter().map(|(_, v, _)| v.clone()).collect::<Vec<_>>();
        let ids = summaries
            .iter()
            .map(|v| v["id"].as_str().unwrap_or("").to_string())
            .collect();
        let total = summaries.len();
        let (page, next) = request.page(summaries, ids)?;
        result["events"] = json!(page);
        result["total"] = json!(total);
        result["nextCursor"] = json!(next);
        return Ok(result);
    }
    let (event, event_summary, contests) = valid
        .into_iter()
        .find(|(_, v, _)| v["id"].as_str() == request.event_id.as_deref())
        .ok_or_else(|| err("The selected event is not in the current provider response"))?;
    result["event"] = event_summary;
    result["coverage"] = coverage(event, result["event"]["sourceUrl"].as_str(), now)?;
    result["coverage"]["event"] =
        json!({"providerId":"espn","competitionId":key.id(),"eventId":request.event_id});
    if request.operation == "publicSportsEventContests" {
        let ids = contests
            .iter()
            .map(|v| v["id"].as_str().unwrap_or("").to_string())
            .collect();
        let total = contests.len();
        let (page, next) = request.page(contests.into_iter().map(summary).collect(), ids)?;
        result["contests"] = json!(page);
        result["total"] = json!(total);
        result["nextCursor"] = json!(next);
        if total == 0 {
            result["availability"] = json!(if result["event"]["kind"] == "unsupported" {
                "unsupported"
            } else {
                "empty"
            });
            result["reason"] = json!("contestsNotReported");
        }
        return Ok(result);
    }
    let mut selected = contests
        .into_iter()
        .find(|v| v["id"].as_str() == request.contest_id.as_deref())
        .ok_or_else(|| err("The selected contest is not in this event"))?;
    let participants = selected["participants"]
        .as_array()
        .cloned()
        .ok_or_else(|| err("Missing contest participants"))?;
    let ids = participants
        .iter()
        .map(|v| v["id"].as_str().unwrap_or("").to_string())
        .collect::<Vec<_>>();
    if matches!(
        selected["kind"].as_str(),
        Some("teamMatch" | "athleteMatch")
    ) {
        if request.participants.as_ref() != Some(&ids) {
            return Err(err("The selected match participants changed"));
        }
    } else if request.participants.is_some() {
        return Err(err(
            "A leaderboard does not use a two-participant selection",
        ));
    }
    let (page, next) = request.page(participants, ids)?;
    selected["participants"] = json!(page);
    if selected["kind"] == "unsupported" {
        result["availability"] = json!("unsupported");
    }
    result["contest"] = selected;
    result["nextCursor"] = json!(next);
    result["identity"] = json!({"providerId":"espn","competitionId":key.id(),"eventId":request.event_id,
        "contestId":request.contest_id,"participantIds":request.participants});
    Ok(result)
}

pub(super) fn followed(
    request: &Request,
    raw: &Value,
    targets: &[FollowTarget],
    now: u64,
) -> Result<Vec<Value>> {
    let key = request.competition.as_ref().expect("validated competition");
    let (competition, events, _) = normalized_events(request, raw)?;
    let mut result = Vec::new();
    for (_, event, contests) in events {
        for contest in contests {
            if contest["status"]["state"] != "in"
                || !targets.iter().any(|target| target.matches(key, &contest))
            {
                continue;
            }
            let pair =
                matches!(contest["kind"].as_str(), Some("teamMatch" | "athleteMatch")).then(|| {
                    contest["participants"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|p| p["id"].clone())
                        .collect::<Vec<_>>()
                });
            result.push(
                json!({"schema":1,"provider":"ESPN","competition":competition,"date":request.date,
                "fetchedAt":utc_timestamp(now)?,"stale":false,"sourceUrl":request.url(),
                "dataAuthorization":"operatorEvidenceRequired","event":event,"contest":contest,
                "identity":{"providerId":"espn","competitionId":key.id(),"eventId":event["id"],
                    "contestId":contest["id"],"participantIds":pair}}),
            );
            if result.len() > 32 {
                return Err(err("Too many followed live contests"));
            }
        }
    }
    if serde_json::to_vec(&result)
        .map_err(|_| err("Invalid followed contests"))?
        .len()
        > MAX_BYTES
    {
        return Err(err("Followed contest response is too large"));
    }
    Ok(result)
}
