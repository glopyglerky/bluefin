//! Bounded public lyric matching and line timing shared by native clients.
//! Provider response data never supplies a request URL or playback authority.
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use serde::{Deserialize, Serialize};

pub const RESPONSE_LIMIT: usize = 256 * 1024;
const TEXT_LIMIT: usize = 64 * 1024;
const LINE_LIMIT: usize = 2_000;
const TICKS: f64 = 10_000_000.0;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LyricsRequest {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_seconds: Option<f64>,
}
impl LyricsRequest {
    pub fn validate(&self) -> Result<(), &'static str> {
        for text in [&self.title, &self.artist] {
            if !metadata(text) {
                return Err("Track title and artist are required");
            }
        }
        if self.album.as_ref().is_some_and(|value| !metadata(value)) {
            return Err("Invalid track album");
        }
        if self
            .duration_seconds
            .is_some_and(|value| !value.is_finite() || !(1.0..=3600.0).contains(&value))
        {
            return Err("Unsupported lyric track duration");
        }
        Ok(())
    }
}
fn metadata(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)
}
fn normalized(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
fn same(left: &str, right: &str) -> bool {
    let left = normalized(left);
    !left.is_empty() && left == normalized(right)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum LyricsStatus {
    #[serde(rename = "available")]
    Available,
    #[serde(rename = "notFound")]
    NotFound,
    #[serde(rename = "instrumental")]
    Instrumental,
    #[serde(rename = "mismatch")]
    Mismatch,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LyricsResponse {
    pub status: LyricsStatus,
    pub provider: String,
    pub source_url: Option<String>,
    pub lyrics: Option<LyricsDocument>,
}
impl LyricsResponse {
    pub fn absent(status: LyricsStatus) -> Self {
        Self {
            status,
            provider: "LRCLIB".into(),
            source_url: None,
            lyrics: None,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LyricsDocument {
    #[serde(rename = "Metadata")]
    pub metadata: LyricsMetadata,
    #[serde(rename = "Lyrics")]
    pub lyrics: Vec<LyricLine>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LyricsMetadata {
    #[serde(rename = "IsSynced")]
    pub is_synced: bool,
    #[serde(rename = "Offset")]
    pub offset: i64,
    #[serde(rename = "Length")]
    pub length: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LyricLine {
    #[serde(rename = "Text")]
    pub text: String,
    #[serde(rename = "Start")]
    pub start: Option<i64>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: u64,
    track_name: String,
    artist_name: String,
    album_name: Option<String>,
    duration: f64,
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}
pub fn parse_response(
    request: &LyricsRequest,
    bytes: &[u8],
) -> Result<LyricsResponse, &'static str> {
    request.validate()?;
    if bytes.len() > RESPONSE_LIMIT {
        return Err("Lyrics response is too large");
    }
    let record: Record = serde_json::from_slice(bytes).map_err(|_| "Invalid lyrics response")?;
    if record.id == 0 || !record.duration.is_finite() || !(1.0..=3600.0).contains(&record.duration)
    {
        return Err("Invalid lyrics record");
    }
    if !same(&request.title, &record.track_name)
        || !same(&request.artist, &record.artist_name)
        || request.album.as_ref().is_some_and(|album| {
            !record
                .album_name
                .as_deref()
                .is_some_and(|value| same(album, value))
        })
        || request
            .duration_seconds
            .is_some_and(|seconds| (seconds - record.duration).abs() > 2.0)
    {
        return Ok(LyricsResponse::absent(LyricsStatus::Mismatch));
    }
    let source_url = Some(format!("https://lrclib.net/api/get/{}", record.id));
    if record.instrumental {
        return Ok(LyricsResponse {
            status: LyricsStatus::Instrumental,
            provider: "LRCLIB".into(),
            source_url,
            lyrics: None,
        });
    }
    // Timing is enabled only when the current recording's duration also matched.
    let synced = if request.duration_seconds.is_some() {
        record
            .synced_lyrics
            .as_deref()
            .and_then(|value| parse_lrc(value, record.duration))
    } else {
        None
    };
    let (lines, is_synced, offset) = if let Some((lines, offset)) = synced {
        (lines, true, offset)
    } else if let Some(lines) = record.plain_lyrics.as_deref().and_then(parse_plain) {
        (lines, false, 0)
    } else if let Some((lines, _)) = record
        .synced_lyrics
        .as_deref()
        .and_then(|value| parse_lrc(value, record.duration))
    {
        (
            lines
                .into_iter()
                .map(|line| LyricLine {
                    text: line.text,
                    start: None,
                })
                .collect(),
            false,
            0,
        )
    } else {
        return Ok(LyricsResponse::absent(LyricsStatus::NotFound));
    };
    Ok(LyricsResponse {
        status: LyricsStatus::Available,
        provider: "LRCLIB".into(),
        source_url,
        lyrics: Some(LyricsDocument {
            metadata: LyricsMetadata {
                is_synced,
                offset,
                length: (record.duration * TICKS) as i64,
            },
            lyrics: lines,
        }),
    })
}
fn valid_text(value: &str) -> bool {
    value.len() <= TEXT_LIMIT
        && !value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}
fn parse_plain(value: &str) -> Option<Vec<LyricLine>> {
    if !valid_text(value) {
        return None;
    }
    let lines: Vec<_> = value
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|text| LyricLine {
            text: text.to_string(),
            start: None,
        })
        .collect();
    (!lines.is_empty() && lines.len() <= LINE_LIMIT).then_some(lines)
}
fn timestamp(value: &str) -> Option<i64> {
    let (minutes, seconds) = value.split_once(':')?;
    if minutes.is_empty() || minutes.len() > 3 || !minutes.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    if whole.len() != 2
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 3
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let minutes: i64 = minutes.parse().ok()?;
    let seconds: i64 = whole.parse().ok()?;
    if seconds >= 60 || minutes > 60 {
        return None;
    }
    let fraction: i64 = if fraction.is_empty() {
        0
    } else {
        fraction.parse::<i64>().ok()? * 10_i64.pow(3 - fraction.len() as u32)
    };
    Some((minutes * 60_000 + seconds * 1000 + fraction) * 10_000)
}
fn visible_line(value: &str) -> String {
    // Enhanced LRC may include word tags. Keep readable words but do not invent
    // word-fill intervals from line timing.
    let mut rest = value;
    let mut out = String::new();
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        if let Some(end) = tail.find('>')
            && timestamp(&tail[..end]).is_some()
        {
            rest = &tail[end + 1..];
            continue;
        }
        out.push('<');
        rest = tail;
    }
    out.push_str(rest);
    out.trim().to_string()
}
fn parse_lrc(value: &str, duration: f64) -> Option<(Vec<LyricLine>, i64)> {
    if !valid_text(value) {
        return None;
    }
    let mut lines = Vec::new();
    let mut offset = 0_i64;
    for raw in value.lines() {
        let mut rest = raw.trim();
        if let Some(raw_offset) = rest
            .strip_prefix("[offset:")
            .and_then(|s| s.strip_suffix(']'))
        {
            let milliseconds: i64 = raw_offset.trim().parse().ok()?;
            if milliseconds.unsigned_abs() > 60_000 {
                return None;
            }
            // Positive LRC offsets move display earlier; the playback document's
            // Offset is added to each display timestamp.
            offset = milliseconds.checked_mul(-10_000)?;
            continue;
        }
        let mut starts = Vec::new();
        while let Some(tail) = rest.strip_prefix('[') {
            let end = tail.find(']')?;
            let tag = &tail[..end];
            if let Some(start) = timestamp(tag) {
                starts.push(start);
            } else if starts.is_empty()
                && tag
                    .split_once(':')
                    .is_some_and(|(key, _)| key.bytes().all(|b| b.is_ascii_alphabetic()))
            {
                rest = "";
                break;
            } else {
                return None;
            }
            rest = tail[end + 1..].trim_start();
        }
        if starts.is_empty() {
            if rest.is_empty() {
                continue;
            }
            return None;
        }
        let text = visible_line(rest);
        if text.len() > 4096 {
            return None;
        }
        for start in starts {
            if start as f64 / TICKS > duration + 2.0 {
                return None;
            }
            // Empty timed lines deliberately clear the prior highlighted lyric.
            lines.push(LyricLine {
                text: text.clone(),
                start: Some(start),
            });
            if lines.len() > LINE_LIMIT {
                return None;
            }
        }
    }
    if lines.is_empty() || !lines.iter().any(|line| !line.text.is_empty()) {
        return None;
    }
    lines.sort_by_key(|line| line.start);
    Some((lines, offset))
}
#[cfg(feature = "http")]
pub fn retry_after_delay(value: &str, now_seconds: u64) -> Option<std::time::Duration> {
    crate::music_http::parse_retry_after(value, now_seconds)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn request() -> LyricsRequest {
        LyricsRequest {
            title: "Blue Water".into(),
            artist: "Sample Artist".into(),
            album: Some("Sample Album".into()),
            duration_seconds: Some(120.0),
        }
    }
    fn record() -> serde_json::Value {
        json!({
            "id": 42, "trackName":"Blue Water", "artistName":"Sample Artist", "albumName":"Sample Album",
            "duration":120.0, "instrumental":false,
            "plainLyrics":"An original blue boat.\nIt drifts toward home.",
            "syncedLyrics":"[00:01.00]An original blue boat.\n[00:02.50]It drifts toward home.\n[00:04.00]"
        })
    }
    fn parse(request: &LyricsRequest, record: &serde_json::Value) -> LyricsResponse {
        parse_response(request, &serde_json::to_vec(record).unwrap()).unwrap()
    }
    #[test]
    fn matches_exact_record_and_preserves_line_timing_and_clear_cue() {
        let result = parse(&request(), &record());
        assert_eq!(result.status, LyricsStatus::Available);
        let document = result.lyrics.unwrap();
        assert!(document.metadata.is_synced);
        assert_eq!(document.lyrics[1].start, Some(25_000_000));
        assert_eq!(document.lyrics[2].text, "");
        assert_eq!(
            result.source_url.as_deref(),
            Some("https://lrclib.net/api/get/42")
        );
    }
    #[test]
    fn rejects_other_recording_artist_album_and_duration() {
        for (key, value) in [
            ("trackName", json!("Other")),
            ("artistName", json!("Other")),
            ("albumName", json!("Live Version")),
            ("duration", json!(123.0)),
        ] {
            let mut row = record();
            row[key] = value;
            assert_eq!(parse(&request(), &row).status, LyricsStatus::Mismatch);
        }
    }
    #[test]
    fn no_current_duration_means_readable_text_without_claimed_sync() {
        let mut query = request();
        query.duration_seconds = None;
        let result = parse(&query, &record()).lyrics.unwrap();
        assert!(!result.metadata.is_synced);
        assert!(result.lyrics.iter().all(|line| line.start.is_none()));
    }
    #[test]
    fn malformed_or_out_of_range_timing_falls_back_to_plain() {
        for lrc in [
            "[00:99.0]Wrong",
            "[02:10.00]Beyond recording",
            "[offset:90000]\n[00:01.0]Wrong",
        ] {
            let mut row = record();
            row["syncedLyrics"] = json!(lrc);
            assert!(!parse(&request(), &row).lyrics.unwrap().metadata.is_synced);
        }
    }
    #[test]
    fn instrumental_is_not_a_network_failure_or_empty_lyrics_success() {
        let mut row = record();
        row["instrumental"] = json!(true);
        let result = parse(&request(), &row);
        assert_eq!(result.status, LyricsStatus::Instrumental);
        assert!(result.lyrics.is_none());
    }
    #[test]
    fn bounded_input_and_response_reject_controls_and_oversized_text() {
        let mut query = request();
        query.title = "x\nsecret".into();
        assert!(query.validate().is_err());
        query = request();
        query.duration_seconds = Some(f64::NAN);
        assert!(query.validate().is_err());
        assert!(parse_response(&request(), &alloc::vec![b'x'; RESPONSE_LIMIT + 1]).is_err());
        let mut row = record();
        row["plainLyrics"] = json!("x".repeat(TEXT_LIMIT + 1));
        row["syncedLyrics"] = serde_json::Value::Null;
        assert_eq!(parse(&request(), &row).status, LyricsStatus::NotFound);
    }
    #[test]
    fn repeated_tags_and_enhanced_word_tags_keep_real_lines() {
        let (lines, offset) = parse_lrc(
            "[offset:500]\n[00:01.00][00:05.00]<00:01.00>Blue <00:01.50>water",
            120.0,
        )
        .unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Blue water");
        assert_eq!(lines[1].start, Some(50_000_000));
        assert_eq!(offset, -5_000_000);
    }
}
