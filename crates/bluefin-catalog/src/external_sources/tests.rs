use super::*;
fn request(kind: &str) -> Value {
    let descriptor = json!({"kind":kind,"url":if kind=="peertube"{"https://video.example.org"}else{"https://media.example.org/feed"}});
    let inspected =
        inspect(&json!({"operation":"externalSourceInspect","source":descriptor})).unwrap();
    json!({"operation":"externalSourceBrowse","source":inspected["descriptor"],"sourceId":inspected["source"]["id"],
        "country":"unselected","enabled":true,"freeLibrariesEnabled":true})
}
#[test]
fn descriptors_have_stable_identity_without_accepting_accounts_or_media() {
    let mut input = request("rss");
    assert!(prepare(&input).is_ok());
    input["token"] = json!("private");
    assert!(prepare(&input).is_err());
    input.as_object_mut().unwrap().remove("token");
    input["source"]["streamUrl"] = json!("https://media.example.org/private.mp3");
    assert!(prepare(&input).is_err());
    let mut input = request("rss");
    input["sourceId"] = json!("custom-000000000000000000000000");
    assert!(prepare(&input).is_err());
}
#[test]
fn public_url_rejects_credentials_local_hosts_downgrades_and_literals() {
    for url in [
        "http://media.example.org/feed",
        "https://user:secret@media.example.org/feed",
        "https://127.0.0.1/feed",
        "https://[::1]/feed",
        "https://metadata.internal/feed",
        "https://device.local/feed",
        "https://media.example.org:8443/feed",
        "https://media.example.org/feed#hidden",
    ] {
        assert!(public_url(url).is_err(), "{url}");
    }
}
#[test]
fn switches_and_territory_precede_fetch_and_cache() {
    let mut input = request("rss");
    input["enabled"] = json!(false);
    assert!(prepare(&input).is_err());
    input["enabled"] = json!(true);
    input["freeLibrariesEnabled"] = json!(false);
    assert!(prepare(&input).is_err());
    let d = json!({"kind":"opds","url":"https://www.gutenberg.org/ebooks/search.opds/"});
    let response = inspect(&json!({"source":d})).unwrap();
    assert_eq!(response["source"]["eligibility"]["eligible"], false);
    assert_eq!(
        inspect(&json!({"source":d,"country":"US"})).unwrap()["source"]["eligibility"]["eligible"],
        true
    );
}
#[test]
fn browser_and_native_receive_the_same_bounded_anonymous_request() {
    let prepared = prepare(&request("rss")).unwrap();
    assert_eq!(prepared["maxBytes"], 2 * 1024 * 1024);
    assert_eq!(prepared["url"], "https://media.example.org/feed");
    assert!(prepared.get("headers").is_none());
}
#[test]
fn cursor_cannot_select_another_origin_or_create_unbounded_offset() {
    let mut input = request("rss");
    input["cursor"] = json!(
        encode_cursor(
            &Url::parse("https://elsewhere.example.org/feed").unwrap(),
            0
        )
        .unwrap()
    );
    assert!(prepare(&input).is_err());
    input["cursor"] = json!(
        encode_cursor(
            &Url::parse("https://media.example.org/feed").unwrap(),
            100001
        )
        .unwrap()
    );
    assert!(prepare(&input).is_err());
}
#[test]
fn websites_and_youtube_are_handoffs_and_never_scraped() {
    for kind in ["website", "youtube"] {
        let d = json!({"kind":kind,"url":if kind=="youtube"{"https://www.youtube.com/watch?v=dQw4w9WgXcQ"}else{"https://publisher.example.org/library"}});
        let inspected = inspect(&json!({"source":d})).unwrap();
        let mut input = json!({"operation":"externalSourceBrowse","source":inspected["descriptor"],"sourceId":inspected["source"]["id"],"enabled":true,"freeLibrariesEnabled":true});
        let prepared = prepare(&input).unwrap();
        assert!(prepared.get("url").is_none());
        assert_eq!(
            prepared["response"]["items"][0]["permittedActions"],
            json!(["openSource"])
        );
        input["operation"] = json!("externalSourcePlan");
        input["itemId"] = prepared["response"]["items"][0]["id"].clone();
        assert!(prepare(&input).is_err());
    }
}
#[cfg(feature = "feeds")]
const RSS: &str = r#"<rss version="2.0"><channel><title>Publisher</title><item><guid>chapter-one</guid><title>Science &amp; space</title><link>https://media.example.org/one</link><enclosure url="https://cdn.example.org/one.mp3" type="audio/mpeg" length="20"/></item></channel></rss>"#;
#[cfg(feature = "feeds")]
#[test]
fn rss_entities_and_exact_fresh_record_plan_are_preserved() {
    let mut input = request("rss");
    let page = complete(&input, RSS).unwrap();
    let item = &page["items"][0];
    assert_eq!(item["title"], "Science & space");
    assert!(item.get("streamUrl").is_none());
    input["operation"] = json!("externalSourcePlan");
    input["itemId"] = item["id"].clone();
    input["cursor"] = item["catalogCursor"].clone();
    let plan = complete(&input, RSS).unwrap();
    assert_eq!(plan["streamUrl"], "https://cdn.example.org/one.mp3");
    input["itemId"] = json!("entry-00000000000000000000000000000000");
    assert!(complete(&input, RSS).is_err());
}
#[cfg(feature = "feeds")]
#[test]
fn xml_entities_and_dtds_cannot_read_local_documents() {
    let body = r#"<!DOCTYPE rss [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><rss><channel><item><title>&xxe;</title></item></channel></rss>"#;
    assert!(complete(&request("rss"), body).is_err());
}
#[cfg(feature = "feeds")]
#[test]
fn opds_borrow_and_purchase_do_not_become_free_read_plans() {
    let body = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><id>borrow</id><title>Borrowed book</title><link rel="http://opds-spec.org/acquisition/borrow" type="application/epub+zip" href="https://books.example.org/borrow.epub"/></entry><entry><id>generic</id><title>Generic acquisition</title><link rel="http://opds-spec.org/acquisition" type="application/pdf" href="https://books.example.org/pay.pdf"/></entry><entry><id>open</id><title>Open book</title><link rel="http://opds-spec.org/acquisition/open-access" type="text/plain" href="https://books.example.org/open.txt"/></entry></feed>"#;
    let mut input = request("opds");
    let page = complete(&input, body).unwrap();
    assert_eq!(page["items"][0]["permittedActions"], json!(["openSource"]));
    assert_eq!(page["items"][1]["permittedActions"], json!(["openSource"]));
    assert!(
        page["items"][2]["permittedActions"]
            .as_array()
            .unwrap()
            .contains(&json!("read"))
    );
    input["operation"] = json!("externalSourcePlan");
    input["itemId"] = page["items"][2]["id"].clone();
    input["action"] = json!("read");
    assert_eq!(complete(&input, body).unwrap()["mimeType"], "text/plain");
}
#[cfg(feature = "feeds")]
#[test]
fn opds_navigation_stays_with_the_selected_source() {
    let body = r#"<feed><entry><id>section</id><title>Books by title</title><link type="application/atom+xml;profile=opds-catalog" href="/titles"/></entry><link rel="next" href="https://attacker.example.org/next"/></feed>"#;
    let input = request("opds");
    let page = complete(&input, body).unwrap();
    assert_eq!(page["items"][0]["hasChildren"], true);
    assert!(page["nextCursor"].is_null());
    let mut next = input;
    next["cursor"] = page["items"][0]["catalogCursor"].clone();
    assert_eq!(
        prepare(&next).unwrap()["url"],
        "https://media.example.org/titles"
    );
}
#[cfg(feature = "feeds")]
#[test]
fn feed_pages_are_twenty_items_and_a_later_item_can_be_resolved() {
    let entries=(0..45).map(|i|format!(r#"<item><guid>{i}</guid><title>Episode {i}</title><enclosure url="https://cdn.example.org/{i}.mp3" type="audio/mpeg" length="1"/></item>"#)).collect::<String>();
    let body = format!("<rss><channel>{entries}</channel></rss>");
    let mut input = request("rss");
    let first = complete(&input, &body).unwrap();
    assert_eq!(first["items"].as_array().unwrap().len(), 20);
    input["cursor"] = first["nextCursor"].clone();
    let second = complete(&input, &body).unwrap();
    assert_eq!(second["items"][0]["title"], "Episode 20");
    input["operation"] = json!("externalSourcePlan");
    input["itemId"] = second["items"][0]["id"].clone();
    input["cursor"] = second["items"][0]["catalogCursor"].clone();
    assert_eq!(
        complete(&input, &body).unwrap()["streamUrl"],
        "https://cdn.example.org/20.mp3"
    );
}
#[test]
fn peertube_requires_public_published_detail_and_honors_download_control() {
    let uuid = "1d98d1c3-4d1e-42ab-a3f8-55446ce12660";
    let row = json!({"uuid":uuid,"name":"Publisher video","url":"https://video.example.org/w/one","privacy":{"id":1},"state":{"id":1},"downloadEnabled":false,"files":[{"fileUrl":"https://cdn.example.org/movie.mp4"}]});
    let mut input = request("peertube");
    let page = complete(&input, &json!({"data":[row],"total":1}).to_string()).unwrap();
    input["operation"] = json!("externalSourcePlan");
    input["itemId"] = page["items"][0]["id"].clone();
    assert!(
        prepare(&input).unwrap()["url"]
            .as_str()
            .unwrap()
            .ends_with(uuid)
    );
    let plan = complete(&input, &row.to_string()).unwrap();
    assert_eq!(plan["streamUrl"], "https://cdn.example.org/movie.mp4");
    input["action"] = json!("download");
    assert!(complete(&input, &row.to_string()).is_err());
    input["action"] = json!("play");
    let mut private = row;
    private["privacy"]["id"] = json!(2);
    assert!(complete(&input, &private.to_string()).is_err());
}
#[test]
fn publisher_country_restrictions_survive_custom_catalog_projection() {
    let mut input = request("catalog");
    let body=json!({"schema":1,"items":[{"id":"one","title":"One","kind":"audio","sourceUrl":"https://publisher.example.org/one","allowedCountries":["US"],"streamUrl":"https://cdn.example.org/one.mp3","mimeType":"audio/mpeg","permittedActions":["play"]}]}).to_string();
    assert!(
        complete(&input, &body).unwrap()["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    input["country"] = json!("US");
    assert_eq!(
        complete(&input, &body).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[cfg(feature = "feeds")]
#[test]
fn epub_remains_an_explicit_download_without_claiming_an_embedded_reader() {
    let body = r#"<feed><entry><id>epub</id><title>Open EPUB</title><link rel="http://opds-spec.org/acquisition/open-access" type="application/epub+zip" href="https://books.example.org/open.epub"/></entry></feed>"#;
    let mut input = request("opds");
    let page = complete(&input, body).unwrap();
    let actions = page["items"][0]["permittedActions"].as_array().unwrap();
    assert!(actions.contains(&json!("download")));
    assert!(!actions.contains(&json!("read")));
    input["operation"] = json!("externalSourcePlan");
    input["itemId"] = page["items"][0]["id"].clone();
    input["action"] = json!("read");
    assert!(complete(&input, body).is_err());
    input["action"] = json!("download");
    assert_eq!(
        complete(&input, body).unwrap()["mimeType"],
        "application/epub+zip"
    );
}

#[cfg(feature = "feeds")]
#[test]
fn opds_enclosures_without_open_access_remain_at_the_publisher() {
    let body = r#"<feed><entry><id>implicit</id><title>Publisher book</title><enclosure type="application/pdf" url="https://books.example.org/book.pdf"/></entry></feed>"#;
    let page = complete(&request("opds"), body).unwrap();
    assert_eq!(page["items"][0]["permittedActions"], json!(["openSource"]));
}
#[test]
fn custom_catalog_download_only_assets_retain_only_the_offered_action() {
    let mut input = request("catalog");
    let body = json!({"schema":1,"items":[{"id":"epub","title":"Open EPUB","kind":"book",
        "sourceUrl":"https://books.example.org/book","streamUrl":"https://books.example.org/book.epub",
        "mimeType":"application/epub+zip","permittedActions":["download"]}]}).to_string();
    let page = complete(&input, &body).unwrap();
    assert_eq!(
        page["items"][0]["permittedActions"],
        json!(["openSource", "download"])
    );
    input["operation"] = json!("externalSourcePlan");
    input["itemId"] = page["items"][0]["id"].clone();
    input["action"] = json!("download");
    assert_eq!(
        complete(&input, &body).unwrap()["mimeType"],
        "application/epub+zip"
    );
    input["action"] = json!("read");
    assert!(complete(&input, &body).is_err());
}
#[test]
fn malformed_or_conflicting_catalog_territories_cannot_disappear() {
    for restrictions in [json!("US"), json!({"US":true})] {
        let body = json!({"schema":1,"items":[{"id":"one","title":"Restricted","kind":"audio",
            "sourceUrl":"https://media.example.org/item","allowedCountries":restrictions}]})
        .to_string();
        assert!(complete(&request("catalog"), &body).is_err());
    }
    let body = json!({"schema":1,"items":[{"id":"one","title":"Restricted","kind":"audio",
        "sourceUrl":"https://media.example.org/item","allowedCountries":[],"countries":["US"]}]})
    .to_string();
    assert!(complete(&request("catalog"), &body).is_err());
}

#[cfg(feature = "feeds")]
#[test]
fn declared_xml_versions_preserve_entities_cdata_and_attribute_urls() {
    for version in ["1.0", "1.1"] {
        let body = format!(
            r#"<?xml version="{version}"?><rss version="2.0"><channel><item><guid>chapter</guid><title><![CDATA[Science & space]]> &#x1F30D;</title><enclosure url="https://cdn.example.org/one.mp3?edition=1&amp;part=2" type="audio/mpeg" length="20"/></item></channel></rss>"#
        );
        let mut input = request("rss");
        let page = complete(&input, &body).unwrap();
        assert_eq!(page["items"][0]["title"], "Science & space 🌍");
        input["operation"] = json!("externalSourcePlan");
        input["itemId"] = page["items"][0]["id"].clone();
        assert_eq!(
            complete(&input, &body).unwrap()["streamUrl"],
            "https://cdn.example.org/one.mp3?edition=1&part=2"
        );
    }
}

#[cfg(feature = "feeds")]
#[test]
fn unsupported_or_repeated_xml_declarations_and_unknown_entities_are_rejected() {
    for body in [
        r#"<?xml version="2.0"?><rss><channel/></rss>"#,
        r#"<?xml version="1.0"?><?xml version="1.1"?><rss><channel/></rss>"#,
        r#"<rss><channel><item><title>&unknown;</title></item></channel></rss>"#,
    ] {
        assert!(complete(&request("rss"), body).is_err(), "{body}");
    }
}

#[test]
fn saved_catalog_search_matches_series_and_ranks_exact_titles_before_mentions() {
    let mut search = request("catalog");
    let source = inspect(&json!({"source":search["source"]})).unwrap();
    for kind in ["movie", "series"] {
        assert!(
            source["source"]["mediaTypes"]
                .as_array()
                .unwrap()
                .contains(&json!(kind))
        );
    }
    search["query"] = json!("LOOK Around You");
    let item = |id, title, desc| {
        json!({"id":id, "sourceUrl":"https://publisher.example.org/catalog",
        "kind":"series", "title":title, "description":desc})
    };
    let body = json!({"schema":1,"items":[
        item("a", "Behind the Scenes", "A film about Look Around You"),
        item("b", "Look Around You Revisited", ""),
        item("c", "Look Around You", ""),
        item("d", "Around You: Look", ""),
    ]})
    .to_string();
    let page = complete(&search, &body).unwrap();
    let titles: Vec<_> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Look Around You",
            "Look Around You Revisited",
            "Around You: Look",
            "Behind the Scenes"
        ]
    );
}
