use super::*;
use crate::{AssistanceController, AssistanceInput, ResultPurpose};

fn item(id: &str, description: &str) -> CatalogItem {
    CatalogItem {
        id: id.into(),
        title: "Supplied title".into(),
        description: description.into(),
        year: None,
        minutes: None,
    }
}
fn complete(input: GroundedInput, output: &str) -> Result<GroundedResult, AssistError> {
    let mut owner = AssistanceController::default();
    let prepared = owner.prepare(
        "fixture-context",
        AssistanceInput::Grounded { request: input },
        10,
    )?;
    let result = owner.complete("fixture-context", prepared.ticket, output.as_bytes(), 11)?;
    assert_eq!(
        result.authorize_use(ResultPurpose::ModelTrainingOrImprovement),
        Err(AssistError::ProhibitedUse)
    );
    result.grounded.ok_or(AssistError::InvalidOutput)
}
fn comparison() -> GroundedInput {
    GroundedInput::Compare {
        items: vec![
            item(
                "private-a",
                "A traveler visits a coastal town. Friends share a meal.",
            ),
            item(
                "private-b",
                "A detective searches a mountain village. Snow covers the roads.",
            ),
        ],
    }
}

#[test]
fn comparison_returns_exact_cited_sources_and_keeps_ids_out_of_prompt() {
    let prepared = Prepared::prepare(comparison()).unwrap();
    let prompt = prepared.prompt.to_string();
    assert!(!prompt.contains("private-a"));
    assert!(!prompt.contains("private-b"));
    assert!(prompt.contains("source_0000"));
    let GroundedResult::Evidence { purpose, excerpts } =
        complete(comparison(), r#"{"items":[],"sentences":[1,2]}"#).unwrap()
    else {
        panic!("evidence expected")
    };
    assert_eq!(purpose, EvidencePurpose::Comparison);
    assert_eq!(excerpts[0].source_item_id, "private-a");
    assert_eq!(excerpts[0].sentence_index, 1);
    assert_eq!(excerpts[0].text, "Friends share a meal.");
    assert_eq!(excerpts[1].source_item_id, "private-b");
    assert_eq!(excerpts[1].text, "A detective searches a mountain village.");
    for output in [
        r#"{"items":[],"sentences":[0,1]}"#,
        r#"{"items":[],"sentences":[2,0]}"#,
        r#"{"items":[],"sentences":[0,99]}"#,
        r#"{"items":[],"sentences":[0,2],"summary":"invented"}"#,
    ] {
        assert_eq!(
            complete(comparison(), output),
            Err(AssistError::InvalidOutput)
        );
    }
}

#[test]
fn match_and_mood_use_evidence_with_bounded_labels() {
    let source = item("known", "Friends laugh together. A storm approaches.");
    let GroundedResult::Evidence { purpose, excerpts } = complete(
        GroundedInput::Match {
            query: "friendship".into(),
            item: source.clone(),
        },
        r#"{"items":[],"sentences":[0]}"#,
    )
    .unwrap() else {
        panic!("evidence expected")
    };
    assert_eq!(purpose, EvidencePurpose::Match);
    assert_eq!(excerpts[0].text, "Friends laugh together.");
    let GroundedResult::Mood {
        labels, excerpts, ..
    } = complete(
        GroundedInput::Mood {
            item: source.clone(),
        },
        r#"{"items":["mood_0002"],"sentences":[0]}"#,
    )
    .unwrap()
    else {
        panic!("mood expected")
    };
    assert_eq!(labels, ["Funny"]);
    assert_eq!(excerpts.len(), 1);
    for output in [
        r#"{"items":["mood_0002"],"sentences":[]}"#,
        r#"{"items":["mood_9999"],"sentences":[0]}"#,
        r#"{"items":["mood_0002","mood_0002"],"sentences":[0]}"#,
    ] {
        assert_eq!(
            complete(
                GroundedInput::Mood {
                    item: source.clone()
                },
                output
            ),
            Err(AssistError::InvalidOutput)
        );
    }
}

#[test]
fn duration_uses_integer_arithmetic_and_reports_unknown_runtime() {
    let input = GroundedInput::Duration {
        amount: 2,
        unit: TimeUnit::Hours,
        relation: DurationRelation::AtMost,
        items: vec![
            TimedItem {
                id: "short".into(),
                title: "Short".into(),
                runtime_ticks: Some(60 * TICKS_PER_MINUTE),
            },
            TimedItem {
                id: "exact".into(),
                title: "Exact".into(),
                runtime_ticks: Some(120 * TICKS_PER_MINUTE),
            },
            TimedItem {
                id: "long".into(),
                title: "Long".into(),
                runtime_ticks: Some(121 * TICKS_PER_MINUTE),
            },
            TimedItem {
                id: "unknown".into(),
                title: "Unknown".into(),
                runtime_ticks: None,
            },
        ],
    };
    let GroundedResult::Duration {
        filter,
        matches,
        unknown_count,
        examined_count,
    } = complete(
        input.clone(),
        r#"{"items":["duration_0000"],"sentences":[]}"#,
    )
    .unwrap()
    else {
        panic!("duration expected")
    };
    assert_eq!(filter.ticks, 72_000_000_000);
    assert_eq!(
        matches
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        ["short", "exact"]
    );
    assert_eq!((unknown_count, examined_count), (1, 4));
    assert_eq!(
        complete(input, r#"{"items":["duration_0001"],"sentences":[]}"#),
        Err(AssistError::InvalidOutput)
    );
    assert!(DurationFilter::new(0, TimeUnit::Minutes, DurationRelation::AtMost).is_err());
    assert!(DurationFilter::new(25, TimeUnit::Hours, DurationRelation::AtMost).is_err());
    assert!(
        DurationFilter::new(24, TimeUnit::Hours, DurationRelation::AtLeast)
            .unwrap()
            .includes(MAX_RUNTIME_TICKS)
    );
}

#[test]
fn unknown_rating_and_genre_remain_explicitly_unknown() {
    for input in [
        GroundedInput::Genre {
            genre: "An unlisted genre".into(),
        },
        GroundedInput::Rating {
            rating: "ZX".into(),
            system: RatingSystem::UsFilm,
        },
        GroundedInput::Rating {
            rating: "PG".into(),
            system: RatingSystem::Unspecified,
        },
    ] {
        let GroundedResult::References { entries, .. } =
            complete(input, r#"{"items":["ref_0000"],"sentences":[]}"#).unwrap()
        else {
            panic!("reference expected")
        };
        assert_eq!(entries.len(), 1);
        assert!(
            entries[0]
                .paragraphs
                .iter()
                .any(|text| text.contains("no entry") || text.contains("does not identify"))
        );
    }
}

#[test]
fn curated_help_tracks_capabilities_and_accessibility_return_only_known_entries() {
    for hevc in [false, true] {
        for av1 in [false, true] {
            let supplied = serde_json::json!({
                "media_kind": "movie", "has_sources": false, "codec": "hevc",
                "hevc_hardware": hevc, "av1_hardware": av1,
                "hdr_eligible": false, "hdr_source": true
            });
            let restored: CapabilityInput = serde_json::from_value(supplied.clone()).unwrap();
            assert_eq!(bool::from(restored.hevc_hardware), hevc);
            assert_eq!(bool::from(restored.av1_hardware), av1);
            assert_eq!(serde_json::to_value(restored).unwrap(), supplied);
        }
    }
    let inputs = vec![
        GroundedInput::Help {
            query: "How do I download a title?".into(),
        },
        GroundedInput::Tracks {
            tracks: vec![TrackInput {
                kind: TrackKind::Audio,
                index: 3,
                label: "Original audio".into(),
                codec: TrackCodec::Flac,
                language: Some("en".into()),
            }],
        },
        GroundedInput::Capability {
            observation: CapabilityInput {
                media_kind: CapabilityMediaKind::Movie,
                has_sources: false,
                codec: VideoCodec::Hevc,
                hevc_hardware: HardwareDecode::NotReported,
                av1_hardware: HardwareDecode::NotReported,
                hdr_eligible: false,
                hdr_source: true,
            },
        },
        GroundedInput::Accessibility {
            setting: AccessibilitySetting::Captions,
        },
    ];
    for input in inputs {
        let GroundedResult::References { entries, .. } =
            complete(input.clone(), r#"{"items":["ref_0000"],"sentences":[]}"#).unwrap()
        else {
            panic!("reference expected")
        };
        assert_eq!(entries.len(), 1);
        assert_ne!(entries[0].paragraphs, [] as [String; 0]);
        assert_eq!(
            complete(input, r#"{"items":["ref_9999"],"sentences":[]}"#),
            Err(AssistError::InvalidOutput)
        );
    }
}

#[test]
fn hardware_support_preserves_flat_boolean_schema_and_reference_choices() {
    for hevc in [false, true] {
        for av1 in [false, true] {
            for codec in ["hevc", "av1"] {
                let value = json!({
                    "media_kind": "movie",
                    "has_sources": true,
                    "codec": codec,
                    "hevc_hardware": hevc,
                    "av1_hardware": av1,
                    "hdr_eligible": false,
                    "hdr_source": false,
                });
                let decoded: CapabilityInput = serde_json::from_value(value.clone()).unwrap();
                assert_eq!(bool::from(decoded.hevc_hardware), hevc);
                assert_eq!(bool::from(decoded.av1_hardware), av1);
                let entries = crate::references::capability(&decoded);
                let available = if codec == "hevc" { hevc } else { av1 };
                assert_eq!(entries.iter().any(|entry| entry.id == codec), !available);
                assert_eq!(serde_json::to_value(decoded).unwrap(), value);
                for field in ["hevc_hardware", "av1_hardware"] {
                    for invalid in [Value::Null, json!(0), json!("true"), json!("available")] {
                        let mut invalid_value = value.clone();
                        invalid_value[field] = invalid;
                        assert!(serde_json::from_value::<CapabilityInput>(invalid_value).is_err());
                    }
                    let mut missing = value.clone();
                    missing.as_object_mut().unwrap().remove(field);
                    assert!(serde_json::from_value::<CapabilityInput>(missing).is_err());
                }
                let mut extra = value;
                extra["hardware_support"] = json!(true);
                assert!(serde_json::from_value::<CapabilityInput>(extra).is_err());
            }
        }
    }
}

#[test]
fn grouping_keeps_unassigned_items_and_rejects_multiple_assignments() {
    let input = GroundedInput::Group {
        items: vec![item("a", "Friends laugh."), item("b", "A quiet journey.")],
    };
    let GroundedResult::Groups { groups } = complete(
        input.clone(),
        r#"{"items":["group_0000_0002"],"sentences":[]}"#,
    )
    .unwrap() else {
        panic!("groups expected")
    };
    assert_eq!(groups[0].title, "Funny");
    assert_eq!(groups[0].items[0].id, "a");
    assert_eq!(groups[1].title, "Ungrouped");
    assert_eq!(groups[1].items[0].id, "b");
    for output in [
        r#"{"items":["group_0000_0002","group_0000_0001"],"sentences":[]}"#,
        r#"{"items":["group_0009_0002"],"sentences":[]}"#,
        r#"{"items":["group_0_2"],"sentences":[]}"#,
    ] {
        assert_eq!(
            complete(input.clone(), output),
            Err(AssistError::InvalidOutput)
        );
    }
}

#[test]
fn shortlist_requires_explicit_preferences_and_returns_existing_ids() {
    let items = vec![item("a", "Friends laugh."), item("b", "A quiet journey.")];
    assert!(
        Prepared::prepare(GroundedInput::Shortlist {
            preferences: vec![],
            items: items.clone()
        })
        .is_err()
    );
    let input = GroundedInput::Shortlist {
        preferences: vec!["Something quiet".into()],
        items,
    };
    let GroundedResult::Shortlist { items } =
        complete(input.clone(), r#"{"items":["item_0001"],"sentences":[]}"#).unwrap()
    else {
        panic!("shortlist expected")
    };
    assert_eq!(items[0].id, "b");
    assert_eq!(
        complete(input, r#"{"items":["a"],"sentences":[]}"#),
        Err(AssistError::InvalidOutput)
    );
}

fn chapters(mode: ChapterMode) -> GroundedInput {
    GroundedInput::Chapters {
        item_id: "private-film".into(),
        media_source_id: Some("private-source".into()),
        runtime_ticks: Some(20 * TICKS_PER_MINUTE),
        mode,
        query: if mode == ChapterMode::Find {
            "Coast".into()
        } else {
            String::new()
        },
        notes_authorized: true,
        chapters: vec![
            ChapterInput {
                identity: ChapterIdentity {
                    ordinal: 1,
                    start_ticks: 3 * TICKS_PER_MINUTE,
                },
                name: "Coast".into(),
                annotation: "The traveler arrives at the coast. Friends wave.".into(),
            },
            ChapterInput {
                identity: ChapterIdentity {
                    ordinal: 4,
                    start_ticks: 10 * TICKS_PER_MINUTE,
                },
                name: "Village".into(),
                annotation: "A storm reaches the village.".into(),
            },
        ],
    }
}

#[test]
fn chapter_highlights_and_find_keep_exact_source_identity() {
    let prompt = Prepared::prepare(chapters(ChapterMode::Find))
        .unwrap()
        .prompt
        .to_string();
    assert!(!prompt.contains("private-film"));
    assert!(!prompt.contains("private-source"));
    assert!(!prompt.contains("start_ticks"));
    let GroundedResult::Chapters {
        item_id,
        media_source_id,
        chapters,
        ..
    } = complete(
        chapters(ChapterMode::Highlights),
        r#"{"items":[],"sentences":[1,2]}"#,
    )
    .unwrap()
    else {
        panic!("chapters expected")
    };
    assert_eq!(item_id, "private-film");
    assert_eq!(media_source_id.as_deref(), Some("private-source"));
    assert_eq!(
        chapters[0].identity,
        ChapterIdentity {
            ordinal: 1,
            start_ticks: 3 * TICKS_PER_MINUTE
        }
    );
    assert_eq!(chapters[0].excerpts, ["Friends wave."]);
    assert_eq!(chapters[1].identity.ordinal, 4);
}

#[test]
fn chapter_inputs_require_authorized_notes_and_valid_playback_boundaries() {
    for bad in 0..4 {
        let mut input = chapters(ChapterMode::Find);
        if let GroundedInput::Chapters {
            notes_authorized,
            chapters,
            runtime_ticks,
            ..
        } = &mut input
        {
            match bad {
                0 => *notes_authorized = false,
                1 => chapters[1].identity.ordinal = chapters[0].identity.ordinal,
                2 => chapters[1].identity.start_ticks = runtime_ticks.unwrap(),
                _ => chapters[0].annotation = "https://private.example/token".into(),
            }
        }
        assert!(Prepared::prepare(input).is_err());
    }
    assert_eq!(
        complete(
            chapters(ChapterMode::Find),
            r#"{"items":["chapter_0000"],"sentences":[0]}"#
        ),
        Err(AssistError::InvalidOutput)
    );
}

#[test]
fn changed_context_and_consumed_tickets_reject_delayed_grounded_output() {
    let mut owner = AssistanceController::default();
    let old = owner
        .prepare(
            "old-context",
            AssistanceInput::Grounded {
                request: comparison(),
            },
            10,
        )
        .unwrap();
    let current = owner
        .prepare(
            "new-context",
            AssistanceInput::Grounded {
                request: comparison(),
            },
            11,
        )
        .unwrap();
    let output = br#"{"items":[],"sentences":[0,2]}"#;
    assert_eq!(
        owner.complete("old-context", old.ticket, output, 12),
        Err(AssistError::Stale)
    );
    assert!(
        owner
            .complete("new-context", current.ticket, output, 13)
            .is_ok()
    );
    assert_eq!(
        owner.complete("new-context", current.ticket, output, 14),
        Err(AssistError::Stale)
    );
}

#[test]
fn grounded_input_rejects_extra_authority_and_limits_do_not_expand_legacy_contracts() {
    assert!(
        serde_json::from_value::<AssistanceInput>(json!({
            "task":"grounded","request":{"kind":"help","query":"Search","grant_access":true}
        }))
        .is_err()
    );
    let mut owner = AssistanceController::default();
    let request = owner
        .prepare(
            "fixture-context",
            AssistanceInput::Summary {
                item: item("a", "One. Two. Three. Four."),
            },
            10,
        )
        .unwrap();
    assert_eq!(
        owner.complete(
            "fixture-context",
            request.ticket,
            br#"{"items":[],"sentences":[0,1,2,3]}"#,
            11
        ),
        Err(AssistError::InvalidOutput)
    );
}
