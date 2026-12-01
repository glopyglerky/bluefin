//! Public lyric lookup uses only the currently selected track's metadata.
use super::{err, Result};
use bluefin_catalog::lyrics::{
    parse_response, LyricsRequest, LyricsResponse, LyricsStatus, RESPONSE_LIMIT,
};
use reqwest::blocking::Client;
use serde_json::Value;
use std::{
    io::Read,
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use url::Url;

static CLIENT: OnceLock<Result<Client>> = OnceLock::new();
static NEXT_REQUEST: Mutex<u64> = Mutex::new(0);
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(super) fn lookup(input: &Value) -> Result<Value> {
    let track: LyricsRequest =
        serde_json::from_value(input["track"].clone()).map_err(|_| err("Invalid lyric track"))?;
    track.validate().map_err(err)?;
    // This origin is fixed. Account URLs, tokens, paths and media never enter it.
    let mut url =
        Url::parse("https://lrclib.net/api/get").map_err(|_| err("Lyrics service unavailable"))?;
    url.query_pairs_mut()
        .append_pair("track_name", &track.title)
        .append_pair("artist_name", &track.artist);
    if let Some(album) = &track.album {
        url.query_pairs_mut().append_pair("album_name", album);
    }
    if let Some(duration) = track.duration_seconds {
        url.query_pairs_mut()
            .append_pair("duration", &duration.to_string());
    }
    let client = CLIENT
        .get_or_init(|| {
            Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(12))
                .user_agent("Bluefin/0.1.0 (https://github.com/glopyglerky/bluefin)")
                .build()
                .map_err(|_| err("Lyrics service unavailable"))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let mut next = NEXT_REQUEST
        .try_lock()
        .map_err(|_| err("Lyrics lookup is busy. Try again shortly."))?;
    if now() < *next {
        return Err(err("Lyrics provider asked to wait before another lookup."));
    }
    *next = now().saturating_add(1);
    let response = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .map_err(|_| err("Lyrics could not load. Try again shortly."))?;
    let status = response.status();
    if status.as_u16() == 429 || status.as_u16() == 503 {
        let wait = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| bluefin_catalog::lyrics::retry_after_delay(value, now()))
            .map(|delay| delay.as_secs())
            .unwrap_or(60);
        let mut random = [0_u8; 2];
        let _ = getrandom::fill(&mut random);
        let spread = wait / 4 + 1;
        let jitter = u64::from(u16::from_le_bytes(random)) % spread;
        *next = now()
            .saturating_add(wait)
            .saturating_add(jitter)
            .saturating_add(1);
        return Err(err("Lyrics provider is busy. Try again later."));
    }
    let result = if status.as_u16() == 404 {
        LyricsResponse::absent(LyricsStatus::NotFound)
    } else {
        if !status.is_success() {
            return Err(err("Lyrics could not load. Try again later."));
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        if !content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case("application/json")
            || response
                .content_length()
                .is_some_and(|length| length > RESPONSE_LIMIT as u64)
        {
            return Err(err("Invalid lyrics response"));
        }
        let mut bytes = Vec::new();
        response
            .take(RESPONSE_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| err("Lyrics response could not be read"))?;
        parse_response(&track, &bytes).map_err(err)?
    };
    serde_json::to_value(result).map_err(|_| err("Lyrics could not be decoded"))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn public_lyrics_rejects_arbitrary_routes_and_invalid_metadata_before_network() {
        for track in [
            json!({"url":"http://127.0.0.1/private"}),
            json!({"title":"", "artist":"Example"}),
            json!({"title":"Song","artist":"Example","durationSeconds":3601}),
            json!({"title":"Song","artist":"Example","token":"private"}),
        ] {
            assert!(lookup(&json!({"track":track})).is_err());
        }
    }
}
