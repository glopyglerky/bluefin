use super::*;
use crate::{AssistanceController, AssistanceInput, ResultPurpose};

fn simplify() -> TextInput {
    TextInput::Simplify {
        item: CatalogItem {
            id: "private-item".into(),
            title: "The supplied title".into(),
            description: "A traveler visits a coastal town. Friends share a meal.".into(),
            year: None,
            minutes: None,
        },
    }
}
fn cue(ordinal: u16, start: u64, end: u64, text: &str) -> TranscriptSegment {
    TranscriptSegment {
        ordinal,
        start_ticks: start,
        end_ticks: end,
        text: text.into(),
    }
}
fn transcript(mode: TranscriptMode) -> TextInput {
    TextInput::Transcript {
        item_id: "private-item".into(),
        media_source_id: Some("private-source".into()),
        runtime_ticks: Some(100_000_000),
        mode,
        segments: vec![
            cue(7, 10_000_000, 20_000_000, "The first speaker says hello."),
            cue(8, 30_000_000, 40_000_000, "The second speaker answers."),
        ],
        watched: if mode == TranscriptMode::Watched {
            vec![WatchedInterval {
                start_ticks: 10_000_000,
                end_ticks: 20_000_000,
            }]
        } else {
            vec![]
        },
        authorized: true,
    }
}
fn complete(input: TextInput, output: &str) -> Result<Option<TextResult>, AssistError> {
    let mut owner = AssistanceController::default();
    let prepared = owner.prepare(
        "fixture-context",
        AssistanceInput::Text { request: input },
        10,
    )?;
    let result = owner.complete("fixture-context", prepared.ticket, output.as_bytes(), 11)?;
    assert_eq!(
        result.authorize_use(ResultPurpose::ModelTrainingOrImprovement),
        Err(AssistError::ProhibitedUse)
    );
    assert!(result.grounded.is_none() && result.music_intent.is_none() && result.items.is_empty());
    Ok(result.transformed)
}

#[test]
fn simplification_has_its_own_schema_and_original_source_citations() {
    let prepared = Prepared::prepare(simplify()).unwrap();
    assert_eq!(prepared.response_format, ResponseFormat::TextTransform);
    assert!(!prepared.prompt.to_string().contains("private-item"));
    let result = complete(
        simplify(),
        r#"{"text":"A traveler visits a town by the sea.","sentences":[0]}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(result.purpose, TextPurpose::Simplify);
    assert_eq!(result.source_item_id, "private-item");
    assert_eq!(
        result.generated_text.as_deref(),
        Some("A traveler visits a town by the sea.")
    );
    assert_eq!(
        result.citations[0].text,
        "A traveler visits a coastal town."
    );
    assert_eq!(result.citations[0].ordinal, None);
}

#[test]
fn generated_text_requires_ordered_existing_citations_and_cannot_add_actions() {
    for output in [
        r#"{"text":"A reading aid.","sentences":[]}"#,
        r#"{"text":"A reading aid.","sentences":[8]}"#,
        r#"{"text":"A reading aid.","sentences":[1,0]}"#,
        r#"{"text":"A reading aid.","sentences":[0,0]}"#,
        r#"{"text":"","sentences":[0]}"#,
        r#"{"text":"A reading aid.","sentences":[0],"play":"private-item"}"#,
        r#"{"text":"See https://example.com","sentences":[0]}"#,
        r#"{"items":[],"sentences":[0]}"#,
    ] {
        assert_eq!(
            complete(simplify(), output),
            Err(AssistError::InvalidOutput),
            "{output}"
        );
    }
    assert_eq!(
        complete(simplify(), r#"{"text":"","sentences":[]}"#).unwrap(),
        None
    );
    let oversized = json!({"text":"x".repeat(1025),"sentences":[0]}).to_string();
    assert_eq!(
        complete(simplify(), &oversized),
        Err(AssistError::InvalidOutput)
    );
}

#[test]
fn recap_keeps_source_timing_and_authority_out_of_model_context() {
    let prepared = Prepared::prepare(transcript(TranscriptMode::Recap)).unwrap();
    let prompt = prepared.prompt.to_string();
    for forbidden in [
        "private-item",
        "private-source",
        "start_ticks",
        "authorized",
    ] {
        assert!(!prompt.contains(forbidden));
    }
    let result = complete(
        transcript(TranscriptMode::Recap),
        r#"{"text":"Two speakers greet one another.","sentences":[0,1]}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(result.purpose, TextPurpose::Recap);
    assert_eq!(result.media_source_id.as_deref(), Some("private-source"));
    assert_eq!(result.citations[1].ordinal, Some(8));
    assert_eq!(result.citations[1].start_ticks, Some(30_000_000));
    assert_eq!(result.citations[1].text, "The second speaker answers.");
}

#[test]
fn watched_highlights_only_offer_complete_played_cues_and_never_generated_dialogue() {
    let prepared = Prepared::prepare(transcript(TranscriptMode::Watched)).unwrap();
    assert_eq!(prepared.response_format, ResponseFormat::Selection);
    let prompt = prepared.prompt.to_string();
    assert!(prompt.contains("The first speaker says hello."));
    assert!(!prompt.contains("The second speaker answers."));
    let result = complete(
        transcript(TranscriptMode::Watched),
        r#"{"items":[],"sentences":[0]}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(result.purpose, TextPurpose::Watched);
    assert_eq!(result.generated_text, None);
    assert_eq!(result.citations[0].ordinal, Some(7));
    for output in [
        r#"{"items":[],"sentences":[1]}"#,
        r#"{"items":["private-item"],"sentences":[]}"#,
        r#"{"items":[],"sentences":[0],"text":"Invented dialogue"}"#,
    ] {
        assert_eq!(
            complete(transcript(TranscriptMode::Watched), output),
            Err(AssistError::InvalidOutput)
        );
    }
}

#[test]
fn partial_or_disjoint_playback_cannot_authorize_an_entire_cue() {
    for watched in [
        vec![],
        vec![WatchedInterval {
            start_ticks: 15_000_000,
            end_ticks: 20_000_000,
        }],
        vec![WatchedInterval {
            start_ticks: 10_000_000,
            end_ticks: 19_999_999,
        }],
        vec![
            WatchedInterval {
                start_ticks: 10_000_000,
                end_ticks: 15_000_000,
            },
            WatchedInterval {
                start_ticks: 15_000_001,
                end_ticks: 20_000_000,
            },
        ],
    ] {
        let mut input = transcript(TranscriptMode::Watched);
        if let TextInput::Transcript { watched: value, .. } = &mut input {
            *value = watched;
        }
        assert!(matches!(
            Prepared::prepare(input),
            Err(AssistError::InvalidInput)
        ));
    }
}

#[test]
fn transcript_permission_runtime_and_chronology_are_checked_before_generation() {
    let mut cases = Vec::new();
    let mut input = transcript(TranscriptMode::Recap);
    if let TextInput::Transcript { authorized, .. } = &mut input {
        *authorized = false;
    }
    cases.push(input);
    let mut input = transcript(TranscriptMode::Recap);
    if let TextInput::Transcript { runtime_ticks, .. } = &mut input {
        *runtime_ticks = Some(35_000_000);
    }
    cases.push(input);
    let mut input = transcript(TranscriptMode::Recap);
    if let TextInput::Transcript { segments, .. } = &mut input {
        segments.swap(0, 1);
    }
    cases.push(input);
    let mut input = transcript(TranscriptMode::Recap);
    if let TextInput::Transcript { segments, .. } = &mut input {
        segments[1].ordinal = 7;
    }
    cases.push(input);
    let mut input = transcript(TranscriptMode::Recap);
    if let TextInput::Transcript { segments, .. } = &mut input {
        segments[0].end_ticks = segments[0].start_ticks;
    }
    cases.push(input);
    let mut input = transcript(TranscriptMode::Recap);
    if let TextInput::Transcript { watched, .. } = &mut input {
        watched.push(WatchedInterval {
            start_ticks: 1,
            end_ticks: 2,
        });
    }
    cases.push(input);
    for input in cases {
        assert!(matches!(
            Prepared::prepare(input),
            Err(AssistError::InvalidInput)
        ));
    }
}

#[test]
fn overlapping_chronological_cues_keep_their_exact_source_identity() {
    let mut input = transcript(TranscriptMode::Recap);
    if let TextInput::Transcript { segments, .. } = &mut input {
        segments[1].start_ticks = 15_000_000;
    }
    let result = complete(input, r#"{"text":"Two voices speak.","sentences":[0,1]}"#)
        .unwrap()
        .unwrap();
    assert_eq!(result.citations[0].end_ticks, Some(20_000_000));
    assert_eq!(result.citations[1].start_ticks, Some(15_000_000));
}

#[test]
fn strict_input_shape_rejects_transport_and_oversized_source() {
    assert!(
        serde_json::from_value::<AssistanceInput>(json!({
            "task":"text","request":{"kind":"transcript","item_id":"known","mode":"recap",
            "segments":[{"ordinal":0,"start_ticks":1,"end_ticks":2,"text":"Supplied."}],
            "watched":[],"authorized":true,"server_url":"https://private.example"}
        }))
        .is_err()
    );
    let mut input = transcript(TranscriptMode::Recap);
    if let TextInput::Transcript { segments, .. } = &mut input {
        segments[0].text = "x".repeat(801);
    }
    assert!(matches!(
        Prepared::prepare(input),
        Err(AssistError::TooLarge)
    ));
}

#[test]
fn new_text_format_still_consumes_tickets_and_fences_account_changes() {
    let mut owner = AssistanceController::default();
    let first = owner
        .prepare(
            "context-one",
            AssistanceInput::Text {
                request: simplify(),
            },
            10,
        )
        .unwrap();
    assert_eq!(first.maximum_response_tokens, 256);
    let output = br#"{"text":"A traveler visits a town.","sentences":[0]}"#;
    owner
        .complete("context-one", first.ticket, output, 11)
        .unwrap();
    assert_eq!(
        owner.complete("context-one", first.ticket, output, 12),
        Err(AssistError::Stale)
    );
    let second = owner
        .prepare(
            "context-one",
            AssistanceInput::Text {
                request: simplify(),
            },
            13,
        )
        .unwrap();
    let _ = owner
        .prepare(
            "context-two",
            AssistanceInput::Text {
                request: simplify(),
            },
            14,
        )
        .unwrap();
    assert_eq!(
        owner.complete("context-one", second.ticket, output, 15),
        Err(AssistError::Stale)
    );
}
