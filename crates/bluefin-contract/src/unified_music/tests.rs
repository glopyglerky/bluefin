use super::*;
use serde_json::json;

fn track(id: &str) -> Observation {
    Observation {
        kind: Kind::Track,
        source: Source {
            provider: "personalLibrary".into(),
            account: "local-account".into(),
            id: id.into(),
        },
        title: "Northern Lights".into(),
        artists: vec!["Example Artist".into()],
        album: Some("First Album".into()),
        identities: vec![],
        isrc: None,
        duration_ms: Some(180_000),
        explicit: Some(false),
        version: None,
        year: Some(1995),
        genres: vec!["Jazz".into()],
        available: true,
    }
}
fn mb(number: u128) -> Identity {
    Identity {
        namespace: Namespace::MusicbrainzRecording,
        id: uuid::Uuid::from_u128(number).to_string(),
    }
}
fn apple(id: &str) -> Identity {
    Identity {
        namespace: Namespace::AppleMusicCatalog,
        id: id.into(),
    }
}
fn search(index: &LibraryIndex, query: &str) -> SearchRequest {
    SearchRequest {
        context: "test".into(),
        revision: index.revision.clone(),
        query: query.into(),
        offset: 0,
        limit: 100,
        intent: None,
    }
}
#[test]
fn strong_identity_keeps_all_sources_and_deterministic_display() {
    let mut a = track("a");
    let mut b = track("b");
    a.identities = vec![mb(1)];
    b.identities = vec![mb(1)];
    b.source.provider = "appleMusic".into();
    let left = LibraryIndex::build(vec![a.clone(), b.clone()]).unwrap();
    let right = LibraryIndex::build(vec![b, a]).unwrap();
    assert_eq!(left.entities, right.entities);
    assert_eq!(left.summary(), right.summary());
    assert_eq!(left.entities.len(), 1);
    assert_eq!(left.entities[0].sources.len(), 2);
}
#[test]
fn duplicate_source_observation_is_idempotent_and_conflict_is_atomic() {
    let a = track("a");
    let single = LibraryIndex::build(vec![a.clone()]).unwrap();
    let duplicate = LibraryIndex::build(vec![a.clone(), a.clone()]).unwrap();
    assert_eq!(single.summary(), duplicate.summary());
    let mut changed = a.clone();
    changed.title = "Changed".into();
    assert!(LibraryIndex::build(vec![a, changed]).is_err());
}
#[test]
fn conflicting_component_never_partially_merges_for_any_permutation() {
    let mut a = track("a");
    a.identities = vec![mb(1), apple("1")];
    let mut b = track("b");
    b.identities = vec![mb(1), apple("2")];
    let mut c = track("c");
    c.identities = vec![mb(2), apple("2")];
    let rows = [a, b, c];
    let reference = LibraryIndex::build(rows.to_vec()).unwrap();
    assert_eq!(reference.entities.len(), 3);
    assert!(
        reference
            .summary
            .conflicts
            .iter()
            .any(|c| c.reason.starts_with("Strong identities") && c.sources.len() == 3)
    );
    for permutation in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let index = LibraryIndex::build(permutation.map(|i| rows[i].clone()).to_vec()).unwrap();
        assert_eq!(index.entities, reference.entities);
        assert_eq!(index.summary(), reference.summary());
    }
}
#[test]
fn isrc_duration_chain_does_not_merge_conflicting_endpoints() {
    let mut a = track("a");
    a.isrc = Some("USABC2600001".into());
    a.duration_ms = Some(180_000);
    let mut b = a.clone();
    b.source.id = "b".into();
    b.duration_ms = Some(181_500);
    let mut c = a.clone();
    c.source.id = "c".into();
    c.duration_ms = Some(183_000);
    let index = LibraryIndex::build(vec![c, b, a]).unwrap();
    assert_eq!(index.entities.len(), 3);
    assert!(index.summary.conflicts.iter().any(|c| c.sources.len() == 3));
}
#[test]
fn exact_compatible_isrc_merges_but_missing_artist_does_not() {
    let mut a = track("a");
    a.isrc = Some("us-abc-26-00001".into());
    let mut b = a.clone();
    b.source.id = "b".into();
    b.duration_ms = Some(181_000);
    let mut unknown = a.clone();
    unknown.source.id = "unknown".into();
    unknown.artists.clear();
    let index = LibraryIndex::build(vec![a, b, unknown]).unwrap();
    assert_eq!(index.entities.len(), 2);
    assert!(index.entities.iter().any(|e| e.sources.len() == 2));
}
#[test]
fn live_remastered_and_clean_versions_are_not_collapsed_by_shared_recording() {
    let mut a = track("a");
    a.identities = vec![mb(1)];
    let mut live = a.clone();
    live.source.id = "live".into();
    live.version = Some("Live".into());
    let mut remaster = a.clone();
    remaster.source.id = "remaster".into();
    remaster.title += " (2026 Remaster)";
    let mut explicit = a.clone();
    explicit.source.id = "explicit".into();
    explicit.explicit = Some(true);
    let index = LibraryIndex::build(vec![a, live, remaster, explicit]).unwrap();
    assert_eq!(index.entities.len(), 4);
}
#[test]
fn release_groups_are_family_evidence_and_release_ids_are_edition_anchors() {
    let mut a = track("a");
    a.kind = Kind::Album;
    a.duration_ms = None;
    a.identities = vec![Identity {
        namespace: Namespace::MusicbrainzReleaseGroup,
        id: uuid::Uuid::from_u128(10).to_string(),
    }];
    let mut b = a.clone();
    b.source.id = "b".into();
    let family = LibraryIndex::build(vec![a.clone(), b.clone()]).unwrap();
    assert_eq!(family.entities.len(), 2);
    assert!(
        family
            .summary
            .conflicts
            .iter()
            .any(|c| c.reason.contains("album family"))
    );
    let release = Identity {
        namespace: Namespace::MusicbrainzRelease,
        id: uuid::Uuid::from_u128(11).to_string(),
    };
    a.identities.push(release.clone());
    b.identities.push(release);
    assert_eq!(
        LibraryIndex::build(vec![a.clone(), b.clone()])
            .unwrap()
            .entities
            .len(),
        1
    );
    b.year = Some(2026);
    assert_eq!(LibraryIndex::build(vec![a, b]).unwrap().entities.len(), 2);
}
#[test]
fn names_are_grouped_for_review_without_automatic_merge() {
    let index = LibraryIndex::build(vec![track("a"), track("b"), track("c")]).unwrap();
    assert_eq!(index.entities.len(), 3);
    assert_eq!(index.summary.conflicts.len(), 1);
    assert_eq!(index.summary.conflicts[0].sources.len(), 3);
}
#[test]
fn source_kind_and_account_are_part_of_identity_and_playlist_names_do_not_merge() {
    let a = track("same");
    let mut b = a.clone();
    b.source.account = "another-account".into();
    let mut c = a.clone();
    c.kind = Kind::Playlist;
    let mut d = c.clone();
    d.source.id = "another-playlist".into();
    let index = LibraryIndex::build(vec![a, b, c, d]).unwrap();
    assert_eq!(index.entities.len(), 4);
    assert_eq!(index.summary.counts.playlists, 2);
}
#[test]
fn provider_policy_is_fixed_and_unknown_policy_override_is_rejected() {
    let mut spotify = track("spotify");
    spotify.source.provider = "spotify".into();
    let mut tidal = track("tidal");
    tidal.source.provider = "tidal".into();
    let index = LibraryIndex::build(vec![spotify, track("local"), tidal]).unwrap();
    assert_eq!(index.entities.len(), 1);
    assert_eq!(index.summary.excluded_providers, vec!["spotify", "tidal"]);
    let mut cache = LibraryCache::default();
    assert!(
        cache
            .execute(
                "musicLibraryReplace",
                &json!({"context":"x","observations":[],"allowSpotify":true}).to_string()
            )
            .is_err()
    );
}
#[test]
fn identity_names_keep_accents_while_search_folds_them() {
    let mut a = track("a");
    a.title = "Écho".into();
    a.artists = vec!["José".into()];
    a.isrc = Some("USABC2600001".into());
    let mut b = a.clone();
    b.source.id = "b".into();
    b.artists = vec!["Jose".into()];
    let index = LibraryIndex::build(vec![a, b]).unwrap();
    assert_eq!(index.entities.len(), 2);
    assert_eq!(index.search(&search(&index, "echo jose")).unwrap().total, 2);
}
#[test]
fn cached_search_handles_unicode_short_prefixes_and_stable_pages() {
    let mut rows = Vec::new();
    for n in 0..7 {
        let mut item = track(&format!("{n}"));
        item.title = format!("Beyoncé Échos {n}");
        rows.push(item);
    }
    let index = LibraryIndex::build(rows).unwrap();
    for query in ["beyonce", "écho", "é", "be", "BÉYONCÉ"] {
        assert_eq!(index.search(&search(&index, query)).unwrap().total, 7);
    }
    let mut request = search(&index, "echo");
    request.limit = 3;
    let first = index.search(&request).unwrap();
    request.offset = 3;
    let second = index.search(&request).unwrap();
    assert!(first.has_more && second.has_more);
    assert!(
        first
            .items
            .iter()
            .all(|a| second.items.iter().all(|b| a.id != b.id))
    );
    assert_eq!(
        first,
        index
            .search(&SearchRequest {
                offset: 0,
                ..request
            })
            .unwrap()
    );
}
#[test]
fn explicit_filters_cannot_be_broadened_by_interpreted_intent() {
    let studio = track("studio");
    let mut live = studio.clone();
    live.source.id = "live".into();
    live.version = Some("Live".into());
    let mut explicit = studio.clone();
    explicit.source.id = "explicit".into();
    explicit.explicit = Some(true);
    let mut modern = studio.clone();
    modern.source.id = "modern".into();
    modern.year = Some(2026);
    let index = LibraryIndex::build(vec![studio, live, explicit, modern]).unwrap();
    let mut request = search(&index, "genre:jazz year:1990..1999 explicit:false -live");
    request.intent = Some(Intent {
        year_min: Some(1000),
        year_max: Some(3000),
        exclude_live: Some(false),
        ..Default::default()
    });
    let result = index.search(&request).unwrap();
    assert_eq!(result.total, 1);
    assert!(result.interpreted);
    assert_eq!(result.items[0].sources[0].id, "studio");
    request.intent.as_mut().unwrap().explicit = Some(true);
    assert_eq!(index.search(&request).unwrap().total, 0);
}
#[test]
fn textual_live_exclusion_survives_intent_and_missing_year_is_not_a_match() {
    let mut a = track("studio");
    a.year = None;
    let mut b = track("live");
    b.title = "Northern Lights (Live)".into();
    let index = LibraryIndex::build(vec![a, b]).unwrap();
    let mut request = search(&index, "without live versions year:1990..1999");
    request.intent = Some(Intent {
        exclude_live: Some(false),
        ..Default::default()
    });
    assert_eq!(index.search(&request).unwrap().total, 0);
    assert!(index.search(&search(&index, "artist:\"unclosed")).is_err());
}
#[test]
fn live_exclusion_preserves_ordinary_title_words_without_edition_evidence() {
    let titles = [
        "Long Live",
        "We Live Forever",
        "Live and Let Die",
        "Live at Last",
        "Live From Somewhere",
        "Long Live (Album Version)",
        "Long Live (Long Live)",
        "Long Live - Anniversary Edition",
        "Long Live (Live",
        "Long Live-Live",
        "Northern Lights (Live Forever)",
        "Northern Lights [Live Forever]",
        "Northern Lights - Live Forever",
        "Northern Lights (Live Wire)",
        "Northern Lights [Live at]",
    ];
    let rows = titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            let mut row = track(&format!("ordinary-{i}"));
            row.title = (*title).into();
            row
        })
        .collect::<Vec<_>>();
    let expected = rows
        .iter()
        .map(|row| row.source.id.clone())
        .collect::<BTreeSet<_>>();
    let index = LibraryIndex::build(rows).unwrap();
    for query in ["-live", "live -live", "without live versions"] {
        let result = index.search(&search(&index, query)).unwrap();
        assert_eq!(result.total, titles.len(), "{query}");
        assert_eq!(
            result
                .items
                .iter()
                .map(|item| item.sources[0].id.clone())
                .collect::<BTreeSet<_>>(),
            expected
        );
    }
}
#[test]
fn live_exclusion_uses_explicit_version_metadata_and_delimited_title_editions() {
    let titles = [
        "Northern Lights (Live)",
        "Northern Lights [Live at the Hall]",
        "Northern Lights - Live at the Hall",
        "Northern Lights – LIVE from the Hall",
        "Northern Lights — Live 1995",
        "Northern Lights (Live) (2026 Remaster)",
        "Northern Lights [ LIVE ]",
        "Northern Lights (Live Version)",
        "Northern Lights [Live Recording]",
        "Northern Lights (Live Performance)",
        "Northern Lights [Live Session]",
    ];
    let versions = ["Live", "Recorded Live at the Hall", "Acoustic Live Version"];
    let mut acoustic = track("acoustic");
    acoustic.version = Some("Acoustic".into());
    let mut rows = vec![track("studio"), acoustic];
    for (i, title) in titles.iter().enumerate() {
        let mut row = track(&format!("title-edition-{i}"));
        row.title = (*title).into();
        rows.push(row);
    }
    for (i, version) in versions.iter().enumerate() {
        let mut row = track(&format!("version-edition-{i}"));
        row.version = Some((*version).into());
        rows.push(row);
    }
    let index = LibraryIndex::build(rows).unwrap();
    assert_eq!(
        index.search(&search(&index, "northern")).unwrap().total,
        2 + titles.len() + versions.len()
    );
    let expected = BTreeSet::from(["acoustic".to_owned(), "studio".to_owned()]);
    for query in ["northern -live", "northern without live versions"] {
        let result = index.search(&search(&index, query)).unwrap();
        assert_eq!(result.total, 2);
        assert_eq!(
            result
                .items
                .iter()
                .map(|item| item.sources[0].id.clone())
                .collect::<BTreeSet<_>>(),
            expected
        );
    }
    let mut request = search(&index, "northern");
    request.intent = Some(Intent {
        terms: Some("northern".into()),
        exclude_live: Some(true),
        ..Default::default()
    });
    let result = index.search(&request).unwrap();
    assert_eq!(
        result
            .items
            .iter()
            .map(|item| item.sources[0].id.clone())
            .collect::<BTreeSet<_>>(),
        expected
    );
}
#[test]
fn stale_context_revision_and_clear_cannot_access_another_library() {
    let mut cache = LibraryCache::default();
    let replace =
        |context: &str| json!({"context":context,"observations":[track("a")]}).to_string();
    let first: serde_json::Value = serde_json::from_str(
        &cache
            .execute("musicLibraryReplace", &replace("first"))
            .unwrap(),
    )
    .unwrap();
    cache
        .execute("musicLibraryReplace", &replace("second"))
        .unwrap();
    assert!(
        cache
            .execute(
                "musicLibraryPage",
                &json!({"context":"first","revision":first["revision"],"limit":10}).to_string()
            )
            .is_err()
    );
    assert!(
        cache
            .execute("musicLibraryClear", r#"{"context":"first"}"#)
            .is_err()
    );
    assert!(
        cache
            .execute(
                "musicLibraryPage",
                &json!({"context":"second","revision":"0".repeat(64),"limit":10}).to_string()
            )
            .is_err()
    );
    assert!(
        cache
            .execute(
                "musicLibraryPage",
                &json!({"context":"second","revision":first["revision"],"limit":10}).to_string()
            )
            .is_ok()
    );
    cache
        .execute("musicLibraryClear", r#"{"context":"second"}"#)
        .unwrap();
    assert!(
        cache
            .execute(
                "musicLibraryPage",
                &json!({"context":"second","revision":first["revision"],"limit":10}).to_string()
            )
            .is_err()
    );
}
#[test]
fn invalid_bounds_are_errors_and_failed_replace_preserves_previous_snapshot() {
    let mut cache = LibraryCache::default();
    let response: serde_json::Value = serde_json::from_str(
        &cache
            .execute(
                "musicLibraryReplace",
                &json!({"context":"x","observations":[track("a")]}).to_string(),
            )
            .unwrap(),
    )
    .unwrap();
    let mut invalid = track("b");
    invalid.source.id = "x".repeat(257);
    assert!(
        cache
            .execute(
                "musicLibraryReplace",
                &json!({"context":"x","observations":[invalid]}).to_string()
            )
            .is_err()
    );
    assert!(
        cache
            .execute("musicLibraryReplace", &" ".repeat(MAX_REQUEST_BYTES + 1))
            .is_err()
    );
    let page = cache
        .execute(
            "musicLibraryPage",
            &json!({"context":"x","revision":response["revision"],"limit":1}).to_string(),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<PageResponse>(&page).unwrap().total,
        1
    );
    let mut wrong = track("wrong");
    wrong.identities = vec![Identity {
        namespace: Namespace::MusicbrainzArtist,
        id: uuid::Uuid::from_u128(1).to_string(),
    }];
    assert!(LibraryIndex::build(vec![wrong]).is_err());
    assert!(LibraryIndex::build(vec![track("a"); MAX_OBSERVATIONS + 1]).is_err());
}
#[test]
fn recommendations_are_deterministic_local_selection_signals_and_diverse() {
    let mut rows = Vec::new();
    for i in 0..8 {
        let mut row = track(&format!("{i}"));
        row.artists = vec![format!("Artist {}", i % 2)];
        row.album = Some(format!("Album {}", i % 2));
        rows.push(row);
    }
    let index = LibraryIndex::build(rows).unwrap();
    let mut distinct_artists = BTreeSet::new();
    let signals = index
        .entities
        .iter()
        .filter(|e| distinct_artists.insert(e.artists.clone()))
        .take(2)
        .map(|e| Signal {
            id: e.id.clone(),
            selected_count: 2,
            liked: true,
            last_selected_day: Some(1),
        })
        .collect::<Vec<_>>();
    let request = RecommendRequest {
        context: "x".into(),
        revision: index.revision.clone(),
        signals,
        now_day: 10,
        limit: 4,
    };
    let result = index.recommend(&request).unwrap();
    assert_eq!(result, index.recommend(&request).unwrap());
    assert_eq!(result.items.len(), 4);
    assert_ne!(result.items[0].artists, result.items[1].artists);
    assert_eq!(
        result
            .items
            .iter()
            .map(|e| e.id.as_str())
            .collect::<BTreeSet<_>>()
            .len(),
        4
    );
    assert!(result.reasons.iter().all(|r| !r.reason.contains("played")));
    let mut reversed = request.clone();
    reversed.signals.reverse();
    assert_eq!(result, index.recommend(&reversed).unwrap());
    let mut invalid = request.clone();
    invalid.signals[0].last_selected_day = Some(11);
    assert!(index.recommend(&invalid).is_err());
    invalid = request.clone();
    invalid.signals.push(invalid.signals[0].clone());
    assert!(index.recommend(&invalid).is_err());
    assert!(
        index
            .recommend(&RecommendRequest {
                signals: vec![],
                ..request
            })
            .unwrap()
            .items
            .is_empty()
    );
}

#[test]
fn artist_and_album_likes_use_the_entitys_own_identity() {
    let song = track("song");
    let mut artist = track("artist");
    artist.kind = Kind::Artist;
    artist.title = "Example Artist".into();
    artist.artists.clear();
    artist.album = None;
    artist.duration_ms = None;
    artist.genres.clear();
    let mut album = artist.clone();
    album.kind = Kind::Album;
    album.source.id = "album".into();
    album.title = "First Album".into();
    let index = LibraryIndex::build(vec![song, artist, album]).unwrap();
    for kind in [Kind::Artist, Kind::Album] {
        let liked = index.entities.iter().find(|e| e.kind == kind).unwrap();
        let result = index
            .recommend(&RecommendRequest {
                context: "x".into(),
                revision: index.revision.clone(),
                signals: vec![Signal {
                    id: liked.id.clone(),
                    selected_count: 0,
                    liked: true,
                    last_selected_day: None,
                }],
                now_day: 10,
                limit: 10,
            })
            .unwrap();
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].sources[0].id, "song");
        assert!(result.reasons[0].reason.contains(if kind == Kind::Artist {
            "artists"
        } else {
            "albums"
        }));
    }
}
#[test]
fn removed_history_is_reported_without_blocking_valid_local_likes() {
    let mut song = track("song");
    song.artists.clear();
    song.album = None;
    song.genres.clear();
    let index = LibraryIndex::build(vec![song]).unwrap();
    let stale = format!("music-{}", "0".repeat(64));
    let result = index
        .recommend(&RecommendRequest {
            context: "x".into(),
            revision: index.revision.clone(),
            signals: vec![
                Signal {
                    id: stale.clone(),
                    selected_count: 1,
                    liked: false,
                    last_selected_day: None,
                },
                Signal {
                    id: index.entities[0].id.clone(),
                    selected_count: 0,
                    liked: true,
                    last_selected_day: None,
                },
            ],
            now_day: 10,
            limit: 10,
        })
        .unwrap();
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.reasons[0].reason, "You liked this song");
    assert_eq!(result.ignored_signal_ids, vec![stale]);
}
#[test]
fn repeated_character_query_verifies_the_entire_term_after_posting_intersection() {
    let mut long = track("long");
    long.title = "a".repeat(1000);
    let mut short = track("short");
    short.title = "aaa".into();
    let index = LibraryIndex::build(vec![long, short]).unwrap();
    let result = index.search(&search(&index, &"a".repeat(1000))).unwrap();
    assert_eq!(result.total, 1);
    assert_eq!(result.items[0].sources[0].id, "long");
}
