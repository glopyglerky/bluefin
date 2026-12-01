//! Conservative, provider-independent playlist metadata comparisons.
//! These pure functions grant no account, playback or write authority.
//! Callers retain source order and the successful occurrence high-water history.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

mod import;
pub use import::{
    ImportFormat, ImportRequest, ImportResult, MAX_IMPORT_BYTES, MAX_IMPORT_ITEMS, import_playlist,
};

pub const MAX_REQUEST_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_CANDIDATES: usize = 50;
pub const MAX_PLAYLIST_ITEMS: usize = 10_000;
const MAX_ID_BYTES: usize = 256;
const MAX_TOTAL_ID_BYTES: usize = 1_500_000;
const MAX_TITLE_BYTES: usize = 1024;
const MAX_ARTISTS: usize = 16;
const MAX_ARTIST_BYTES: usize = 512;
const MAX_DURATION_MS: u64 = 24 * 60 * 60 * 1000;

/// Provider identities are opaque values, never paths or URLs. Unicode metadata
/// is retained separately and is never transliterated into an ASCII match key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artists: Vec<String>,
    #[serde(default)]
    pub isrc: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub explicit: Option<bool>,
    #[serde(default)]
    pub playable: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchRequest {
    pub source: Track,
    pub candidates: Vec<Track>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchKind {
    Matched,
    Review,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchResult {
    pub kind: MatchKind,
    pub selected_id: Option<String>,
    pub candidate_ids: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdditionsRequest {
    /// The retained successful occurrence high-water history, not the last
    /// source snapshot. Do not drop occurrences when the source removes them.
    pub previous: Vec<String>,
    /// Complete current source order. Never concatenate independently diffed pages.
    pub current: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdditionsResult {
    pub indices: Vec<usize>,
}

pub fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ID_BYTES
        && !matches!(value, "." | "..")
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

fn valid_name(value: &str, max: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= max
        && !value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
}

/// Case and whitespace only. Punctuation, accents, scripts and version suffixes
/// remain meaningful. Different Unicode normalizations require user review.
fn name(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn artists(track: &Track) -> BTreeSet<String> {
    track.artists.iter().map(|artist| name(artist)).collect()
}

fn isrc(value: &str) -> Option<String> {
    if value.len() > 15 {
        return None;
    }
    let result = value.replace('-', "").to_ascii_uppercase();
    let bytes = result.as_bytes();
    (bytes.len() == 12
        && bytes[..2].iter().all(u8::is_ascii_uppercase)
        && bytes[2..5].iter().all(u8::is_ascii_alphanumeric)
        && bytes[5..].iter().all(u8::is_ascii_digit))
    .then_some(result)
}

fn validate(track: &Track) -> Result<(), &'static str> {
    if !valid_id(&track.id) {
        return Err("Invalid music item identity.");
    }
    if !valid_name(&track.title, MAX_TITLE_BYTES) {
        return Err("Invalid music item title.");
    }
    if track.artists.is_empty()
        || track.artists.len() > MAX_ARTISTS
        || track
            .artists
            .iter()
            .any(|artist| !valid_name(artist, MAX_ARTIST_BYTES))
        || artists(track).len() != track.artists.len()
    {
        return Err("Invalid music item artists.");
    }
    if track
        .isrc
        .as_deref()
        .is_some_and(|value| isrc(value).is_none())
    {
        return Err("Invalid music recording code.");
    }
    if track
        .duration_ms
        .is_some_and(|duration| duration == 0 || duration > MAX_DURATION_MS)
    {
        return Err("Invalid music item duration.");
    }
    Ok(())
}

fn compatible(source: &Track, candidate: &Track) -> bool {
    name(&source.title) == name(&candidate.title)
        && artists(source) == artists(candidate)
        && !matches!((source.explicit, candidate.explicit), (Some(a), Some(b)) if a != b)
        && !matches!((source.duration_ms, candidate.duration_ms), (Some(a), Some(b)) if a.abs_diff(b) > 2000)
}

fn result(kind: MatchKind, candidates: Vec<&Track>, reason: &str) -> MatchResult {
    let selected_id = if kind == MatchKind::Matched {
        candidates.first().map(|t| t.id.clone())
    } else {
        None
    };
    MatchResult {
        kind,
        selected_id,
        candidate_ids: candidates
            .into_iter()
            .map(|track| track.id.clone())
            .collect(),
        reason: reason.into(),
    }
}

/// Choose automatically only a unique, positively playable ISRC match whose
/// available metadata agrees. Metadata-only and ambiguous results need review.
pub fn match_track(request: &MatchRequest) -> Result<MatchResult, &'static str> {
    validate(&request.source)?;
    if request.candidates.len() > MAX_CANDIDATES {
        return Err("Too many music match candidates.");
    }
    let mut ids = HashSet::new();
    for candidate in &request.candidates {
        validate(candidate)?;
        if !ids.insert(&candidate.id) {
            return Err("Duplicate music match candidate identity.");
        }
    }
    let source_isrc = request.source.isrc.as_deref().and_then(isrc);
    let exact: Vec<_> = request
        .candidates
        .iter()
        .filter(|candidate| {
            source_isrc.is_some() && candidate.isrc.as_deref().and_then(isrc) == source_isrc
        })
        .collect();
    // Even an unavailable duplicate proves the provider returned several
    // editions for this code. Do not silently pick one as the unique recording.
    if !exact.is_empty() {
        let visible: Vec<_> = exact
            .iter()
            .copied()
            .filter(|candidate| candidate.playable != Some(false))
            .collect();
        if visible.is_empty() {
            return Ok(result(
                MatchKind::Unavailable,
                vec![],
                "This recording is unavailable in the destination library.",
            ));
        }
        if exact.len() != 1 {
            return Ok(result(
                MatchKind::Review,
                visible,
                "More than one destination recording has this recording code.",
            ));
        }
        let candidate = exact[0];
        if !compatible(&request.source, candidate) {
            return Ok(result(
                MatchKind::Review,
                visible,
                "The recording code matches, but the title, artists, duration or explicit version differs.",
            ));
        }
        if candidate.playable != Some(true) {
            return Ok(result(
                MatchKind::Review,
                visible,
                "Confirm that this recording is available in your destination account.",
            ));
        }
        return Ok(result(
            MatchKind::Matched,
            visible,
            "One playable recording matches the recording code and metadata.",
        ));
    }
    let metadata: Vec<_> = request
        .candidates
        .iter()
        .filter(|candidate| {
            candidate.playable != Some(false) && compatible(&request.source, candidate)
        })
        .collect();
    if metadata.is_empty() {
        Ok(result(
            MatchKind::Unavailable,
            vec![],
            "No playable destination match was found.",
        ))
    } else {
        Ok(result(
            MatchKind::Review,
            metadata,
            "The title and artists match. Review the recording before adding it.",
        ))
    }
}

/// Return occurrence increases in source order. It never removes or reorders
/// destination items. The caller advances its high-water history only after a
/// confirmed destination write, and retains it across source deletion/readdition.
pub fn additions(request: &AdditionsRequest) -> Result<AdditionsResult, &'static str> {
    if request.previous.len() > MAX_PLAYLIST_ITEMS || request.current.len() > MAX_PLAYLIST_ITEMS {
        return Err("Playlist history exceeds the supported item limit. No items were selected.");
    }
    let mut bytes = 0usize;
    for id in request.previous.iter().chain(&request.current) {
        if !valid_id(id) {
            return Err("Invalid playlist item identity.");
        }
        bytes = bytes
            .checked_add(id.len())
            .ok_or("Playlist identity limit exceeded.")?;
        if bytes > MAX_TOTAL_ID_BYTES {
            return Err("Playlist identity limit exceeded.");
        }
    }
    let mut previous = HashMap::<&str, usize>::new();
    for id in &request.previous {
        *previous.entry(id).or_default() += 1;
    }
    let mut seen = HashMap::<&str, usize>::new();
    let mut indices = Vec::new();
    for (index, id) in request.current.iter().enumerate() {
        let count = seen.entry(id).or_default();
        *count += 1;
        if *count > previous.get(id.as_str()).copied().unwrap_or(0) {
            indices.push(index);
        }
    }
    Ok(AdditionsResult { indices })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> Track {
        Track {
            id: id.into(),
            title: "東京の夜".into(),
            artists: vec!["Björk".into()],
            isrc: Some("USAAA2600001".into()),
            duration_ms: Some(180_000),
            explicit: Some(false),
            playable: Some(true),
        }
    }
    fn classify(candidate: Track) -> MatchResult {
        match_track(&MatchRequest {
            source: track("source"),
            candidates: vec![candidate],
        })
        .unwrap()
    }
    fn diff(previous: &[&str], current: &[&str]) -> Vec<usize> {
        additions(&AdditionsRequest {
            previous: previous.iter().map(|s| (*s).into()).collect(),
            current: current.iter().map(|s| (*s).into()).collect(),
        })
        .unwrap()
        .indices
    }
    #[test]
    fn unique_isrc_and_unicode_metadata_select_original_provider_id() {
        let mut candidate = track("destination");
        candidate.title = "  東京の夜  ".into();
        candidate.artists = vec!["BJÖRK".into()];
        candidate.isrc = Some("us-aaa-26-00001".into());
        let result = classify(candidate);
        assert_eq!(result.kind, MatchKind::Matched);
        assert_eq!(result.selected_id.as_deref(), Some("destination"));
        assert_eq!(result.candidate_ids, ["destination"]);
    }
    #[test]
    fn matching_code_never_overrides_a_different_version_artist_or_duration() {
        for candidate in [
            Track {
                title: "東京の夜 - Live".into(),
                ..track("live")
            },
            Track {
                artists: vec!["Bjork".into()],
                ..track("artist")
            },
            Track {
                duration_ms: Some(210_000),
                ..track("long")
            },
            Track {
                explicit: Some(true),
                ..track("explicit")
            },
        ] {
            let result = classify(candidate);
            assert_eq!(result.kind, MatchKind::Review);
            assert_eq!(result.selected_id, None);
        }
    }
    #[test]
    fn duplicate_isrc_editions_are_ambiguous_even_when_one_is_unavailable() {
        let mut second = track("second");
        second.playable = Some(false);
        let result = match_track(&MatchRequest {
            source: track("source"),
            candidates: vec![track("first"), second],
        })
        .unwrap();
        assert_eq!(result.kind, MatchKind::Review);
        assert_eq!(result.selected_id, None);
        assert_eq!(result.candidate_ids, ["first"]);
    }
    #[test]
    fn metadata_only_and_unknown_playability_require_review() {
        let mut candidate = track("metadata");
        candidate.isrc = None;
        assert_eq!(classify(candidate).kind, MatchKind::Review);
        let mut candidate = track("unknown");
        candidate.playable = None;
        assert_eq!(classify(candidate).kind, MatchKind::Review);
    }
    #[test]
    fn unplayable_candidates_are_not_selected_or_shown_as_available() {
        let mut candidate = track("blocked");
        candidate.playable = Some(false);
        let result = classify(candidate);
        assert_eq!(result.kind, MatchKind::Unavailable);
        assert!(result.candidate_ids.is_empty());
        assert_eq!(result.selected_id, None);
    }
    #[test]
    fn invalid_candidate_fails_whole_request_instead_of_partially_matching() {
        let request = MatchRequest {
            source: track("source"),
            candidates: vec![track("valid"), track("../invalid")],
        };
        assert!(match_track(&request).is_err());
        let request = MatchRequest {
            source: track("source"),
            candidates: vec![track("same"), track("same")],
        };
        assert!(match_track(&request).is_err());
    }
    #[test]
    fn empty_oversized_and_path_identities_are_rejected() {
        for id in [
            "",
            ".",
            "..",
            "../song",
            "a/b",
            "a\\b",
            "https://example/song",
            "file:/song",
            "a%2Fb",
            "a?x",
            "a#x",
            " a",
            "a\n",
        ] {
            assert!(!valid_id(id), "{id:?}");
            assert!(
                additions(&AdditionsRequest {
                    previous: vec![],
                    current: vec![id.into()]
                })
                .is_err()
            );
        }
        assert!(!valid_id(&"a".repeat(257)));
        assert!(valid_id("spotify:track:123"));
    }
    #[test]
    fn invalid_metadata_and_codes_fail_without_echoing_them() {
        for candidate in [
            Track {
                title: String::new(),
                ..track("empty")
            },
            Track {
                artists: vec![],
                ..track("noArtist")
            },
            Track {
                isrc: Some("invalid".into()),
                ..track("badIsrc")
            },
            Track {
                duration_ms: Some(0),
                ..track("badDuration")
            },
        ] {
            assert!(
                match_track(&MatchRequest {
                    source: track("source"),
                    candidates: vec![candidate]
                })
                .is_err()
            );
        }
    }
    #[test]
    fn additions_preserve_source_order_and_duplicate_occurrences() {
        assert_eq!(
            diff(&["a", "b", "a"], &["a", "a", "a", "c", "b", "c"]),
            [2, 3, 5]
        );
        assert_eq!(diff(&[], &["b", "a", "b"]), [0, 1, 2]);
    }
    #[test]
    fn retained_high_water_prevents_readdition_after_source_deletion() {
        let high_water = ["a", "a", "b"];
        assert!(diff(&high_water, &["a"]).is_empty());
        assert!(diff(&high_water, &["a", "b", "a"]).is_empty());
        assert_eq!(diff(&high_water, &["a", "b", "a", "a"]), [3]);
    }
    #[test]
    fn invalid_or_oversized_history_never_returns_partial_additions() {
        assert!(
            additions(&AdditionsRequest {
                previous: vec!["old".into()],
                current: vec!["new".into(), "../invalid".into()],
            })
            .is_err()
        );
        assert!(
            additions(&AdditionsRequest {
                previous: vec!["old".into(); MAX_PLAYLIST_ITEMS + 1],
                current: vec!["new".into()],
            })
            .is_err()
        );
        assert!(
            match_track(&MatchRequest {
                source: track("source"),
                candidates: vec![track("candidate"); MAX_CANDIDATES + 1],
            })
            .is_err()
        );
    }
    #[test]
    fn wire_contract_rejects_credentials_and_unknown_fields() {
        assert!(
            serde_json::from_value::<AdditionsRequest>(serde_json::json!({
                "previous": [], "current": [], "token": "not-an-input"
            }))
            .is_err()
        );
        let request = MatchRequest {
            source: track("source"),
            candidates: vec![track("destination")],
        };
        let result = match_track(&request).unwrap();
        let value = serde_json::to_value(result).unwrap();
        assert_eq!(value["kind"], "matched");
        assert_eq!(value["selectedId"], "destination");
        assert_eq!(value["candidateIds"], serde_json::json!(["destination"]));
    }
}
