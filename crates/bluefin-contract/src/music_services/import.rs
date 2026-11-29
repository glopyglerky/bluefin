//! Bounded, local playlist exports. No provider request or file path is accepted.
use super::{MAX_TITLE_BYTES, Track, valid_name, validate};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_IMPORT_BYTES: usize = 1024 * 1024;
pub const MAX_IMPORT_ITEMS: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportFormat {
    Csv,
    Json,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRequest {
    pub format: ImportFormat,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportResult {
    pub name: String,
    pub tracks: Vec<Track>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct JsonTrack {
    #[serde(default)]
    id: Option<String>,
    title: String,
    artists: Vec<String>,
    #[serde(default)]
    isrc: Option<String>,
    #[serde(default)]
    duration_ms: Option<u64>,
    #[serde(default)]
    explicit: Option<bool>,
    #[serde(default)]
    playable: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonPlaylist {
    #[serde(default)]
    name: Option<String>,
    tracks: Vec<JsonTrack>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CsvState {
    Start,
    Unquoted,
    Quoted,
    Closed,
}

fn records(text: &str) -> Result<Vec<Vec<String>>, &'static str> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut state = CsvState::Start;
    let mut ended_record = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_control() && !matches!(ch, '\r' | '\n' | '\t') {
            return Err("The CSV contains a control character.");
        }
        if state == CsvState::Quoted {
            match ch {
                '"' => state = CsvState::Closed,
                '\r' => {
                    if chars.next() != Some('\n') {
                        return Err("Invalid CSV line ending.");
                    }
                    field.push('\n');
                }
                _ => field.push(ch),
            }
            ended_record = false;
            continue;
        }
        match ch {
            '"' if state == CsvState::Start => state = CsvState::Quoted,
            '"' if state == CsvState::Closed => {
                field.push('"');
                state = CsvState::Quoted;
            }
            '"' => return Err("Unexpected quote in an unquoted CSV field."),
            ',' => {
                row.push(std::mem::take(&mut field));
                if row.len() >= 6 {
                    return Err("Too many CSV columns.");
                }
                state = CsvState::Start;
            }
            '\r' | '\n' => {
                if ch == '\r' && chars.next() != Some('\n') {
                    return Err("Invalid CSV line ending.");
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                if rows.len() > MAX_IMPORT_ITEMS + 1 {
                    return Err("The playlist export exceeds 5000 items.");
                }
                state = CsvState::Start;
                ended_record = true;
                continue;
            }
            _ if state == CsvState::Closed => {
                return Err("Unexpected text after a quoted CSV field.");
            }
            _ => {
                field.push(ch);
                state = CsvState::Unquoted;
            }
        }
        ended_record = false;
    }
    if state == CsvState::Quoted {
        return Err("The CSV ends inside a quoted field.");
    }
    if !ended_record {
        row.push(field);
        rows.push(row);
    }
    if rows.len() > MAX_IMPORT_ITEMS + 1 {
        return Err("The playlist export exceeds 5000 items.");
    }
    Ok(rows)
}

fn header(value: &str) -> Option<&'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "title" | "track name" => Some("title"),
        "artist" | "artist name" => Some("artist"),
        "album" => Some("album"),
        "isrc" => Some("isrc"),
        "durationms" => Some("duration"),
        _ => None,
    }
}

fn csv(text: &str) -> Result<ImportResult, &'static str> {
    let rows = records(text)?;
    let first = rows.first().ok_or("The playlist CSV needs a header.")?;
    let mut names = HashSet::new();
    let mut columns = Vec::new();
    for field in first {
        let column =
            header(field).ok_or("Use Title, Artist, Album, ISRC or DurationMs CSV headers.")?;
        if !names.insert(column) {
            return Err("The playlist CSV has duplicate headers.");
        }
        columns.push(column);
    }
    let title = columns
        .iter()
        .position(|column| *column == "title")
        .ok_or("The playlist CSV needs a Title column.")?;
    let artist = columns
        .iter()
        .position(|column| *column == "artist")
        .ok_or("The playlist CSV needs an Artist column.")?;
    let isrc = columns.iter().position(|column| *column == "isrc");
    let duration = columns.iter().position(|column| *column == "duration");
    let album = columns.iter().position(|column| *column == "album");
    let mut tracks = Vec::new();
    for (index, row) in rows.iter().skip(1).enumerate() {
        if row.len() != columns.len() {
            return Err("A CSV row has a different number of fields.");
        }
        if album.is_some_and(|i| !row[i].is_empty() && !valid_name(&row[i], MAX_TITLE_BYTES)) {
            return Err("Invalid album in the playlist CSV.");
        }
        let duration_ms = duration
            .and_then(|i| (!row[i].trim().is_empty()).then_some(row[i].trim()))
            .map(|value| {
                value
                    .parse::<u64>()
                    .map_err(|_| "DurationMs must be an integer number of milliseconds.")
            })
            .transpose()?;
        tracks.push(Track {
            id: format!("import-{index}"),
            title: row[title].clone(),
            artists: vec![row[artist].clone()],
            isrc: isrc.and_then(|i| (!row[i].trim().is_empty()).then(|| row[i].trim().to_owned())),
            duration_ms,
            explicit: None,
            playable: None,
        });
    }
    Ok(ImportResult {
        name: "Imported playlist".into(),
        tracks,
    })
}

/// Decode supplied UTF-8 content only. The caller owns consent, account binding,
/// destination writes and the occurrence history used for future additions.
pub fn import_playlist(request: &ImportRequest) -> Result<ImportResult, &'static str> {
    if request.text.is_empty() || request.text.len() > MAX_IMPORT_BYTES {
        return Err("Choose a playlist export no larger than 1 MiB.");
    }
    let text = request
        .text
        .strip_prefix('\u{feff}')
        .unwrap_or(&request.text);
    let result = match request.format {
        ImportFormat::Csv => csv(text)?,
        ImportFormat::Json => {
            let value: JsonPlaylist =
                serde_json::from_str(text).map_err(|_| "Invalid playlist JSON.")?;
            if value.tracks.len() > MAX_IMPORT_ITEMS {
                return Err("The playlist export exceeds 5000 items.");
            }
            ImportResult {
                name: value.name.unwrap_or_else(|| "Imported playlist".into()),
                tracks: value
                    .tracks
                    .into_iter()
                    .enumerate()
                    .map(|(index, track)| Track {
                        id: track.id.unwrap_or_else(|| format!("import-{index}")),
                        title: track.title,
                        artists: track.artists,
                        isrc: track.isrc,
                        duration_ms: track.duration_ms,
                        explicit: track.explicit,
                        playable: track.playable,
                    })
                    .collect(),
            }
        }
    };
    if !valid_name(&result.name, 256) {
        return Err("Invalid imported playlist name.");
    }
    if result.tracks.len() > MAX_IMPORT_ITEMS {
        return Err("The playlist export exceeds 5000 items.");
    }
    for track in &result.tracks {
        validate(track)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(format: ImportFormat, text: &str) -> Result<ImportResult, &'static str> {
        import_playlist(&ImportRequest {
            format,
            text: text.into(),
        })
    }

    #[test]
    fn csv_preserves_unicode_order_duplicates_and_rfc_quotes() {
        let result = parse(ImportFormat::Csv,
            "\u{feff}Track name,Artist name,Album\r\n\"東京, \"\"夜\"\"\",Björk,First\r\n\"東京, \"\"夜\"\"\",Björk,First\r\n").unwrap();
        assert_eq!(result.tracks.len(), 2);
        assert_eq!(result.tracks[0].title, "東京, \"夜\"");
        assert_eq!(result.tracks[0].artists, ["Björk"]);
        assert_eq!(result.tracks[1].title, result.tracks[0].title);
        assert_eq!(result.tracks[0].id, "import-0");
        assert_eq!(result.tracks[1].id, "import-1");
    }

    #[test]
    fn quoted_newlines_are_data_and_do_not_split_tracks() {
        let result = parse(
            ImportFormat::Csv,
            "Title,Artist\n\"First\nSecond\",Singer\n",
        )
        .unwrap();
        assert_eq!(result.tracks.len(), 1);
        assert_eq!(result.tracks[0].title, "First\nSecond");
    }

    #[test]
    fn json_accepts_optional_ids_but_rejects_unknown_input() {
        let result = parse(ImportFormat::Json,
            r#"{"name":"Favorites","tracks":[{"title":"夜","artists":["Björk"]},{"id":"catalog-2","title":"Day","artists":["Singer"]}]}"#).unwrap();
        assert_eq!(result.name, "Favorites");
        assert_eq!(result.tracks[0].id, "import-0");
        assert_eq!(result.tracks[1].id, "catalog-2");
        assert!(parse(ImportFormat::Json, r#"{"tracks":[],"token":"not-input"}"#).is_err());
        assert!(
            parse(
                ImportFormat::Json,
                r#"{"tracks":[{"title":"Song","artists":["Singer"],"url":"file:/song"}]}"#
            )
            .is_err()
        );
    }

    #[test]
    fn missing_duplicate_unknown_headers_and_truncated_quotes_fail() {
        for text in [
            "Title\nSong",
            "Title,Track name,Artist\nA,A,B",
            "Title,Artist,Token\nA,B,C",
            "Title,Artist\n\"truncated,Singer",
            "Title,Artist\nSong\"quoted,Singer",
            "Title,Artist\n\"Song\"x,Singer",
            "Title,Artist\nSong,Singer,extra",
            "Title,Artist\nSong\n",
        ] {
            assert!(parse(ImportFormat::Csv, text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn invalid_durations_and_control_characters_never_drop_rows() {
        for text in [
            "Title,Artist,DurationMs\nSong,Singer,3:02",
            "Title,Artist,DurationMs\nSong,Singer,0",
            "Title,Artist\nSong,\0Singer",
            "Title,Artist\n,Someone",
        ] {
            assert!(parse(ImportFormat::Csv, text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn import_limits_reject_whole_content_without_partial_results() {
        assert!(parse(ImportFormat::Csv, &"x".repeat(MAX_IMPORT_BYTES + 1)).is_err());
        let large = format!(
            "Title,Artist\n{}",
            "Song,Singer\n".repeat(MAX_IMPORT_ITEMS + 1)
        );
        assert!(parse(ImportFormat::Csv, &large).is_err());
        assert!(parse(ImportFormat::Json, r#"{"tracks":["#).is_err());
    }
}
