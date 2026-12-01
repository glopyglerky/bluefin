use super::*;
use serde_json::json;

fn browse(source: &str, country: &str) -> Value {
    json!({"operation":"freeLibraryBrowse","sourceId":source,"country":country,
        "enabled":true,"freeLibrariesEnabled":true})
}
fn plan(source: &str, id: &str, country: &str) -> Value {
    json!({"operation":"freeLibraryPlan","sourceId":source,"itemId":id,"country":country,
        "enabled":true,"freeLibrariesEnabled":true})
}
#[test]
fn default_sources_keep_explicit_country_and_truthful_actions() {
    let unselected = sources(None);
    assert!(
        ["blender", "ccmixter", "librivox", "loc"]
            .iter()
            .all(|id| unselected.iter().any(|source| source.id == *id))
    );
    assert!(
        unselected
            .iter()
            .all(|source| !source.requires_account && source.default_enabled)
    );
    for id in ["blender", "incompetech", "ccmixter"] {
        assert!(
            unselected
                .iter()
                .find(|source| source.id == id)
                .unwrap()
                .eligibility
                .eligible
        );
    }
    for id in ["librivox", "dvids", "loc", "gutenberg"] {
        let source = unselected.iter().find(|source| source.id == id).unwrap();
        assert!(!source.eligibility.eligible);
        assert_eq!(source.eligibility.allowed_countries, vec!["US"]);
        assert!(
            sources(Some("US"))
                .iter()
                .find(|source| source.id == id)
                .unwrap()
                .eligibility
                .eligible
        );
        assert!(
            !sources(Some("GB"))
                .iter()
                .find(|source| source.id == id)
                .unwrap()
                .eligibility
                .eligible
        );
    }
    assert_eq!(
        unselected
            .iter()
            .find(|source| source.id == "ccmixter")
            .unwrap()
            .permitted_actions,
        vec!["openSource"]
    );
    assert!(
        !unselected
            .iter()
            .any(|source| source.id == "jamendo" || source.id == "archive")
    );
}
#[test]
fn source_and_master_off_prevent_even_bundled_plans() {
    for key in ["enabled", "freeLibrariesEnabled"] {
        let mut value = plan("blender", "sample-bunny", "unselected");
        value[key] = json!(false);
        assert_eq!(
            Request::parse(&value).unwrap_err(),
            "This free library is turned off"
        );
        value.as_object_mut().unwrap().remove(key);
        assert!(Request::parse(&value).is_err());
    }
}
#[test]
fn public_requests_reject_private_authority_and_caller_destinations() {
    for field in [
        "server",
        "token",
        "account",
        "userId",
        "headers",
        "streamUrl",
        "url",
        "source",
        "mesh",
    ] {
        let mut input = browse("blender", "US");
        input[field] = json!("private");
        assert!(Request::parse(&input).is_err(), "{field}");
    }
    let mut input = browse("blender", "unselected");
    input["relayAllowlist"] = json!([]);
    input["clientPlatform"] = json!("android");
    assert!(Request::parse(&input).is_ok());
}
#[test]
fn public_domain_catalog_and_plan_require_confirmed_us_country() {
    for country in ["unselected", "GB", "CA", "DE"] {
        assert!(Request::parse(&browse("librivox", country)).is_err());
        assert!(Request::parse(&plan("loc", "film-2023602025", country)).is_err());
    }
    assert_eq!(
        Request::parse(&browse("librivox", "us"))
            .unwrap()
            .country
            .as_deref(),
        Some("US")
    );
}
#[test]
fn identities_pages_and_query_bounds_reject_ambiguous_routes() {
    for id in [
        "https://example.invalid/a.mp3",
        "book-0253-section-124135",
        "book-253-section-0",
        "book-253-section-124135/other",
        "book-253?token=x",
    ] {
        assert!(Request::parse(&plan("librivox", id, "US")).is_err(), "{id}");
    }
    for cursor in [
        "0",
        "remote:-1",
        "remote:01",
        "remote:19",
        "remote:100020",
        "chapters:50",
    ] {
        let mut input = browse("ccmixter", "US");
        input["cursor"] = json!(cursor);
        assert!(Request::parse(&input).is_err(), "{cursor}");
    }
    let mut input = browse("librivox", "US");
    input["query"] = json!("x".repeat(121));
    assert!(Request::parse(&input).is_err());
    input["query"] = json!("hello\nworld");
    assert!(Request::parse(&input).is_err());
}
#[test]
fn reviewed_starter_is_small_credited_and_does_not_expose_streams_while_browsing() {
    let input = Request::parse(&browse("blender", "unselected")).unwrap();
    let result = local_response(&input).unwrap().unwrap();
    assert_eq!(result["items"].as_array().unwrap().len(), 20);
    assert_eq!(result["nextCursor"], "remote:0");
    assert_eq!(result["items"][0]["id"], "sample-bunny");
    assert!(!result.to_string().contains("streamUrl"));
    for source in [
        "blender",
        "incompetech",
        "dvids",
        "ccmixter",
        "librivox",
        "loc",
        "commons",
        "internet-archive",
        "gutenberg",
        "radio-browser",
    ] {
        for record in reviewed_records(source).unwrap() {
            assert!(!record.item.title.is_empty() && !record.item.creator.is_empty());
            assert!(!record.item.attribution.is_empty() && !record.item.license.url.is_empty());
            assert!(record.item.source_url.starts_with("https://"));
            if let Some(artwork) = record.item.artwork {
                assert!(!artwork.license_url.is_empty() && !artwork.attribution.is_empty());
            }
        }
    }
}
#[test]
fn exact_bundled_plan_preserves_identity_license_and_delivery() {
    let request = Request::parse(&plan("blender", "sample-bunny", "unselected")).unwrap();
    let response = local_response(&request).unwrap().unwrap();
    assert_eq!(response["item"]["id"], "sample-bunny");
    assert_eq!(response["item"]["license"]["name"], "CC BY 3.0");
    assert_eq!(
        response["streamUrl"],
        "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8"
    );
    let mut download = plan("blender", "sample-bunny", "US");
    download["action"] = json!("download");
    assert!(local_response(&Request::parse(&download).unwrap()).is_err());
    let mismatch = reviewed_records("loc").unwrap().remove(0);
    assert!(playback_plan(&request, &mismatch).is_err());
}
#[test]
fn complete_librivox_book_expands_every_chapter_with_distinct_exact_plans() {
    let records = reviewed_records("librivox").unwrap();
    let book = records
        .iter()
        .find(|row| row.item.id == "book-253")
        .unwrap();
    assert!(book.item.has_children);
    assert!(book.stream_url.is_none());
    let mut input = browse("librivox", "US");
    input["parentItemId"] = json!("book-253");
    let page = local_page(&Request::parse(&input).unwrap(), &records).unwrap();
    assert_eq!(page.items.len(), 37);
    assert!(page.next_cursor.is_none());
    let mut ids = BTreeSet::new();
    for item in page.items {
        assert!(ids.insert(item.id.clone()));
        assert!(!item.has_children);
        let request = Request::parse(&plan("librivox", &item.id, "US")).unwrap();
        let response = local_response(&request).unwrap().unwrap();
        assert_eq!(response["itemId"], item.id);
        assert!(response["streamUrl"].as_str().unwrap().ends_with(".mp3"));
    }
    assert!(local_response(&Request::parse(&plan("librivox", "book-253", "US")).unwrap()).is_err());
}
#[test]
fn librivox_rejects_incomplete_books_cross_book_streams_and_duplicate_sections() {
    let fixture: Value = serde_json::from_str(include_str!("data/librivox.json")).unwrap();
    for mutate in 0..3 {
        let mut body = fixture.clone();
        body["books"].as_array_mut().unwrap().truncate(1);
        if mutate == 0 {
            body["books"][0]["sections"].as_array_mut().unwrap().pop();
        }
        if mutate == 1 {
            body["books"][0]["sections"][0]["listen_url"] =
                json!("https://archive.org/download/other/book.mp3");
        }
        if mutate == 2 {
            body["books"][0]["sections"][1]["id"] = body["books"][0]["sections"][0]["id"].clone();
        }
        assert!(librivox_records(&body).unwrap().is_empty());
    }
}
#[test]
fn complete_chapter_pages_are_bounded_without_losing_later_chapters() {
    let mut body: Value = serde_json::from_str(include_str!("data/librivox.json")).unwrap();
    body["books"].as_array_mut().unwrap().truncate(1);
    let template = body["books"][0]["sections"][0].clone();
    body["books"][0]["sections"] = Value::Array(
        (1..=73)
            .map(|position| {
                let mut section = template.clone();
                section["id"] = json!((200000 + position).to_string());
                section["section_number"] = json!(position.to_string());
                section
            })
            .collect(),
    );
    body["books"][0]["num_sections"] = json!("73");
    let records = librivox_records(&body).unwrap();
    let mut input = browse("librivox", "US");
    input["parentItemId"] = json!("book-253");
    let first = local_page(&Request::parse(&input).unwrap(), &records).unwrap();
    assert_eq!(first.items.len(), 50);
    assert_eq!(first.next_cursor.as_deref(), Some("chapters:50"));
    input["cursor"] = json!(first.next_cursor);
    let rest = local_page(&Request::parse(&input).unwrap(), &records).unwrap();
    assert_eq!(rest.items.len(), 23);
    assert!(rest.next_cursor.is_none());
}
#[test]
fn ccmixter_keeps_only_exact_cc_by_audio_and_own_source_identity() {
    let fixture: Value = serde_json::from_str(include_str!("data/ccmixter.json")).unwrap();
    assert_eq!(ccmixter_records(&fixture).unwrap().len(), 3);
    for mutation in 0..5 {
        let mut body = fixture.clone();
        body.as_array_mut().unwrap().truncate(1);
        match mutation {
            0 => body[0]["license_url"] = json!("https://creativecommons.org/licenses/by-nc/3.0/"),
            1 => {
                body[0]["license_url"] =
                    json!("https://creativecommons.org.evil.invalid/licenses/by/3.0/")
            }
            2 => {
                body[0]["files"][0]["download_url"] =
                    json!("https://ccmixter.org/content/other/file.mp3")
            }
            3 => body[0]["files"][0]["file_upload"] = json!(999),
            _ => body[0]["file_page_url"] = json!("https://ccmixter.org/files/other/71497"),
        }
        assert!(ccmixter_records(&body).unwrap().is_empty(), "{mutation}");
    }
}
#[test]
fn ccmixter_media_restriction_is_honest_and_artwork_has_no_assumed_license() {
    for record in reviewed_records("ccmixter").unwrap() {
        assert_eq!(record.item.permitted_actions, vec!["openSource"]);
        assert!(record.item.artwork.is_none());
        let request = Request::parse(&plan("ccmixter", &record.item.id, "US")).unwrap();
        assert!(playback_plan(&request, &record).is_err());
        assert!(local_response(&request).is_err());
    }
}
#[test]
fn additional_provider_pages_do_not_repeat_bundled_seed_cards() {
    let request = Request::parse(&browse("ccmixter", "US")).unwrap();
    let records = reviewed_records("ccmixter").unwrap();
    assert!(remote_page(&request, &records, 3).unwrap().items.is_empty());
    let mut input = browse("ccmixter", "US");
    input["query"] = json!("Connections");
    assert_eq!(
        remote_page(&Request::parse(&input).unwrap(), &records, 3)
            .unwrap()
            .items
            .len(),
        3
    );
    assert!(remote_page(&request, &records, 21).is_err());
}
#[test]
fn unsigned_country_change_cannot_reuse_an_earlier_us_plan() {
    let records = reviewed_records("loc").unwrap();
    let mut request = Request::parse(&plan("loc", "film-2023602025", "US")).unwrap();
    request.country = None;
    assert!(playback_plan(&request, &records[0]).is_err());
    request.country = Some("GB".into());
    assert!(playback_plan(&request, &records[0]).is_err());
}

#[test]
fn rejected_provider_delivery_does_not_advertise_playback() {
    let records = reviewed_records("loc").unwrap();
    let unavailable = records
        .iter()
        .find(|row| row.item.id == "film-00694220")
        .unwrap();
    assert_eq!(unavailable.item.permitted_actions, vec!["openSource"]);
    let request = Request::parse(&plan("loc", "film-00694220", "US")).unwrap();
    assert!(playback_plan(&request, unavailable).is_err());
    let available = records
        .iter()
        .find(|row| row.item.id == "film-2023602025")
        .unwrap();
    assert!(
        available
            .item
            .permitted_actions
            .iter()
            .any(|action| action == "play")
    );
}

#[test]
fn worldwide_reviewed_song_is_immediately_playable_and_downloadable() {
    let source = sources(None)
        .into_iter()
        .find(|source| source.id == "incompetech")
        .unwrap();
    assert!(source.eligibility.eligible && source.default_enabled);
    let response = local_response(
        &Request::parse(&plan("incompetech", "sample-carefree", "unselected")).unwrap(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(response["item"]["creator"], "Kevin MacLeod");
    assert_eq!(response["item"]["license"]["name"], "CC BY 4.0");
    assert_eq!(
        response["streamUrl"],
        "https://incompetech.com/music/royalty-free/mp3-royaltyfree/Carefree.mp3"
    );
    let mut download = plan("incompetech", "sample-carefree", "unselected");
    download["action"] = json!("download");
    assert!(
        local_response(&Request::parse(&download).unwrap())
            .unwrap()
            .is_some()
    );
}
#[test]
fn reviewed_dvids_entries_preserve_kind_territory_creator_artwork_and_notice() {
    let records = reviewed_records("dvids").unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].item.kind, "episode");
    assert_eq!(records[1].item.kind, "musicVideo");
    for row in records {
        assert_eq!(row.item.allowed_countries, vec!["US"]);
        assert!(row.item.attribution.contains(starter_media::DVIDS_NOTICE));
        assert!(
            row.item
                .artwork
                .as_ref()
                .unwrap()
                .attribution
                .contains(starter_media::DVIDS_NOTICE)
        );
        assert!(
            !row.item
                .permitted_actions
                .iter()
                .any(|action| action == "download")
        );
        for country in ["unselected", "GB", "CA"] {
            assert!(Request::parse(&plan("dvids", &row.item.id, country)).is_err());
        }
        assert!(
            local_response(&Request::parse(&plan("dvids", &row.item.id, "US")).unwrap())
                .unwrap()
                .is_some()
        );
    }
}
#[test]
fn new_source_plans_still_require_current_switches_and_exact_legacy_ids() {
    for (source, id) in [
        ("incompetech", "sample-carefree"),
        ("dvids", "sample-citizen-soldiers"),
        ("dvids", "sample-m-pact"),
    ] {
        assert!(valid_item_id(source, id));
        assert!(!valid_item_id(source, &format!("{id}-changed")));
        let mut request = plan(source, id, "US");
        request["enabled"] = json!(false);
        assert!(Request::parse(&request).is_err());
    }
    assert!(!valid_item_id("incompetech", "sample-m-pact"));
    assert!(!valid_item_id("dvids", "sample-carefree"));
}
#[test]
fn full_provider_searches_bypass_the_reviewed_first_page() {
    for source in [
        "incompetech",
        "blender",
        "gutenberg",
        "commons",
        "loc",
        "dvids",
        "internet-archive",
        "radio-browser",
    ] {
        let mut value = browse(source, "US");
        value["query"] = json!("a title beyond the first page");
        assert!(
            local_response(&Request::parse(&value).unwrap())
                .unwrap()
                .is_none()
        );
    }
}
#[test]
fn all_named_sources_are_enabled_but_keep_explicit_country_and_item_actions() {
    let available = sources(None);
    assert_eq!(available.len(), 10);
    assert!(
        available
            .iter()
            .all(|s| s.default_enabled && s.supports_search && !s.requires_account)
    );
    assert!(
        !available
            .iter()
            .find(|s| s.id == "gutenberg")
            .unwrap()
            .eligibility
            .eligible
    );
    assert!(
        sources(Some("US"))
            .iter()
            .find(|s| s.id == "gutenberg")
            .unwrap()
            .eligibility
            .eligible
    );
    assert!(
        !available
            .iter()
            .find(|s| s.id == "radio-browser")
            .unwrap()
            .permitted_actions
            .contains(&"download".into())
    );
    for source in ["internet-archive", "radio-browser"] {
        assert!(
            local_response(&Request::parse(&browse(source, "US")).unwrap())
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn commons_spring_plan_keeps_exact_film_and_separately_credited_frame() {
    let request = Request::parse(&plan("commons", "commons-spring", "unselected")).unwrap();
    let response = local_response(&request).unwrap().unwrap();
    assert_eq!(
        response["streamUrl"],
        "https://video.blender.org/object-storage/web_videos/3d95fb3d-c866-42c8-9db1-fe82f48ccb95-720.mp4"
    );
    assert_eq!(response["mimeType"], "video/mp4");
    assert_eq!(response["item"]["id"], "commons-spring");
    assert_eq!(
        response["item"]["creator"],
        "Andy Goralczyk / Blender Foundation"
    );
    assert_eq!(response["item"]["license"]["name"], "CC BY 4.0");
    assert_eq!(response["item"]["artwork"]["licenseName"], "CC BY 4.0");
    assert!(
        response["item"]["artwork"]["attribution"]
            .as_str()
            .unwrap()
            .contains("Blender Foundation")
    );
    assert_eq!(
        response["item"]["artwork"]["url"],
        "https://thumb.wikimedia.org/wikipedia/commons/thumb/a/a5/Spring_-_Blender_Open_Movie.webm/960px-Spring_-_Blender_Open_Movie.webm.jpg"
    );
    let mut download = plan("commons", "commons-spring", "US");
    download["action"] = json!("download");
    assert_eq!(
        local_response(&Request::parse(&download).unwrap())
            .unwrap()
            .unwrap()["streamUrl"],
        response["streamUrl"]
    );
    let mut search = browse("commons", "unselected");
    search["query"] = json!("not a released title");
    assert!(
        local_response(&Request::parse(&search).unwrap())
            .unwrap()
            .is_none()
    );
}

#[test]
fn directories_never_gain_a_media_plan_or_unconfirmed_public_domain_access() {
    for source in ["internet-archive", "radio-browser"] {
        for action in ["play", "download"] {
            let mut input = plan(source, "directory", "US");
            input["action"] = json!(action);
            assert!(Request::parse(&input).is_err());
        }
        assert!(Request::parse(&plan(source, "commons-spring", "US")).is_err());
    }
    for country in ["unselected", "GB", "CA"] {
        assert!(Request::parse(&browse("gutenberg", country)).is_err());
    }
    for source in ["commons", "internet-archive", "gutenberg", "radio-browser"] {
        let mut input = browse(source, "US");
        input["enabled"] = json!(false);
        assert!(Request::parse(&input).is_err());
        input["enabled"] = json!(true);
        input["freeLibrariesEnabled"] = json!(false);
        assert!(Request::parse(&input).is_err());
    }
}

#[test]
fn reviewed_gutenberg_editions_coexist_with_the_full_catalog_without_duplicate_tiles() {
    let source = sources(Some("US"))
        .into_iter()
        .find(|row| row.id == "gutenberg")
        .unwrap();
    assert!(source.default_enabled && !source.requires_account && source.supports_search);
    assert_eq!(
        source.permitted_actions,
        vec!["read", "download", "openSource"]
    );
    let result = local_response(&Request::parse(&browse("gutenberg", "US")).unwrap())
        .unwrap()
        .unwrap();
    let items = result["items"].as_array().unwrap();
    assert_eq!(items.len(), 32);
    assert_eq!(items[0]["id"], "book-11");
    assert_eq!(items[1]["id"], "book-1342");
    assert!(items.iter().any(|item| item["id"] == "ebook-84"));
    assert!(!items.iter().any(|item| matches!(
        item["id"].as_str(),
        Some("ebook-11" | "ebook-1342" | "directory")
    )));
    let works: BTreeSet<_> = items
        .iter()
        .map(|item| item["sourceUrl"].as_str().unwrap())
        .collect();
    assert_eq!(works.len(), items.len());
    assert_eq!(result["nextCursor"], "remote:0");
    assert!(!result.to_string().contains("streamUrl"));
    for item in &items[..2] {
        assert_eq!(item["kind"], "book");
        assert_eq!(item["hasChildren"], false);
        assert_eq!(item["allowedCountries"], json!(["US"]));
        assert_eq!(
            item["permittedActions"],
            json!(["read", "download", "openSource"])
        );
        assert_eq!(
            item["license"]["name"],
            "Public domain in the United States"
        );
        assert!(item["artwork"].is_null());
        assert!(
            item["attribution"]
                .as_str()
                .unwrap()
                .contains("Project Gutenberg")
        );
        assert!(item["attribution"].as_str().unwrap().contains("XMission"));
    }
    assert_eq!(items[0]["creator"], "Lewis Carroll");
    assert!(
        items[0]["attribution"]
            .as_str()
            .unwrap()
            .contains("Arthur DiBianca and David Widger")
    );
    assert_eq!(items[1]["creator"], "Jane Austen");
    assert!(
        items[1]["attribution"]
            .as_str()
            .unwrap()
            .contains("Chuck Greif")
    );
}

#[test]
fn reviewed_gutenberg_read_and_download_plans_resolve_only_the_observed_full_texts() {
    let evidence: Value =
        serde_json::from_str(include_str!("data/gutenberg-reviewed.json")).unwrap();
    for observed in evidence["books"].as_array().unwrap() {
        let id = observed["itemId"].as_str().unwrap();
        for action in ["read", "download"] {
            let mut input = plan("gutenberg", id, "US");
            input["action"] = json!(action);
            let result = local_response(&Request::parse(&input).unwrap())
                .unwrap()
                .unwrap();
            assert_eq!(result["itemId"], id);
            assert_eq!(result["streamUrl"], observed["textUrl"]);
            assert_eq!(result["mimeType"], "text/plain");
            assert_eq!(result["item"]["sourceUrl"], observed["publisherPage"]);
            assert_eq!(observed["observedStatus"], 200);
            assert_eq!(observed["completeUtf8"], true);
            assert!(observed["accessControlAllowOrigin"].is_null());
        }
        assert!(local_response(&Request::parse(&plan("gutenberg", id, "US")).unwrap()).is_err());
    }
    let mut directory = plan("gutenberg", "directory", "US");
    directory["action"] = json!("read");
    assert!(Request::parse(&directory).is_err());
}

#[test]
fn reviewed_book_requests_reject_stale_territory_switches_private_fields_and_unknown_books() {
    for id in ["book-11", "book-1342"] {
        for country in ["unselected", "GB", "CA"] {
            let mut input = plan("gutenberg", id, country);
            input["action"] = json!("read");
            assert!(Request::parse(&input).is_err());
        }
        for disabled in ["enabled", "freeLibrariesEnabled"] {
            let mut input = plan("gutenberg", id, "US");
            input["action"] = json!("read");
            input[disabled] = json!(false);
            assert!(Request::parse(&input).is_err());
        }
        for forbidden in ["url", "streamUrl", "token", "server", "headers", "userId"] {
            let mut input = plan("gutenberg", id, "US");
            input["action"] = json!("read");
            input[forbidden] = json!("caller-controlled");
            assert!(Request::parse(&input).is_err());
        }
        let record = reviewed_records("gutenberg")
            .unwrap()
            .into_iter()
            .find(|row| row.item.id == id)
            .unwrap();
        let mut input = plan("gutenberg", id, "US");
        input["action"] = json!("read");
        let mut stale = Request::parse(&input).unwrap();
        stale.country = None;
        assert!(playback_plan(&stale, &record).is_err());
    }
    for id in ["book-0011", "book-12", "11", "book-11-section-1", "../11"] {
        let mut input = plan("gutenberg", id, "US");
        input["action"] = json!("read");
        assert!(Request::parse(&input).is_err());
    }
    let mut film = plan("blender", "sample-bunny", "US");
    film["action"] = json!("read");
    assert!(local_response(&Request::parse(&film).unwrap()).is_err());
}

#[test]
fn full_book_search_keeps_reviewed_editions_and_both_exact_plan_identities() {
    let mut input = browse("gutenberg", "US");
    input["query"] = json!("Alice");
    let request = Request::parse(&input).unwrap();
    assert!(local_response(&request).unwrap().is_none());
    let mut body: Value = serde_json::from_str(include_str!("data/gutenberg.json")).unwrap();
    body["results"]
        .as_array_mut()
        .unwrap()
        .retain(|row| row["id"] == 11);
    let result = remote::remote_response(&request, &body).unwrap();
    assert_eq!(result["items"].as_array().unwrap().len(), 1);
    assert_eq!(result["items"][0]["id"], "book-11");
    assert!(result["nextCursor"].is_null());
    for (id, host) in [
        ("book-11", "mirrors.xmission.com"),
        ("ebook-11", "gutenberg.pglaf.org"),
        ("book-1342", "mirrors.xmission.com"),
        ("ebook-1342", "gutenberg.pglaf.org"),
    ] {
        let mut input = plan("gutenberg", id, "US");
        input["action"] = json!("read");
        let value = local_response(&Request::parse(&input).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(value["itemId"], id);
        assert_eq!(
            Url::parse(value["streamUrl"].as_str().unwrap())
                .unwrap()
                .host_str(),
            Some(host)
        );
        assert_eq!(value["mimeType"], "text/plain");
    }
    input["query"] = json!("not a bundled book");
    assert!(
        local_response(&Request::parse(&input).unwrap())
            .unwrap()
            .is_none()
    );
    input["cursor"] = json!("remote:32");
    assert!(Request::parse(&input).is_ok());
    input["cursor"] = json!("remote:20");
    assert!(Request::parse(&input).is_err());
}
