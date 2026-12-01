//! Official YouTube player admission. These values never authorize media extraction.
use serde::{Deserialize, Serialize};

/// Maximum lifetime of an eligibility result; clients must not use stale admission.
pub const MAX_AGE_SECONDS: u64 = 300;
/// A single metadata page, with every member explicitly checked.
pub const MAX_PUBLIC_PLAYLIST_ITEMS: usize = 50;

#[path = "youtube_catalog.rs"]
mod catalog;
pub use catalog::*;

/// A narrowly parsed public YouTube video destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    /// The exact, case-sensitive YouTube video identifier.
    pub video_id: String,
    /// Optional playback start, in whole seconds.
    pub start_seconds: u32,
    /// The original validated provider URL for external handoff.
    pub watch_url: String,
}

/// Validate a video URL without accepting alternate hosts, credentials, ports,
/// encoded delimiters, fragments, playlists, search pages or ambiguous identity.
#[must_use]
pub fn parse_destination(raw: &str) -> Option<Destination> {
    if raw.len() > 2048
        || !raw.bytes().all(|b| b.is_ascii_graphic())
        || raw.contains(['\\', '%', '#'])
    {
        return None;
    }
    let (host, tail) = raw.strip_prefix("https://")?.split_once('/')?;
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    let mut video = None;
    let mut timestamp = None;
    let mut seen = std::collections::BTreeSet::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if !seen.insert(key) {
            return None;
        }
        if key == "v" {
            video = Some(value);
        }
        if key == "t" || key == "start" {
            if timestamp.is_some() {
                return None;
            }
            timestamp = Some(parse_start(value)?);
        }
    }
    let id = match host {
        "youtube.com" | "www.youtube.com" | "m.youtube.com" => {
            if path == "watch" {
                video?
            } else {
                if video.is_some() {
                    return None;
                }
                let path = path.strip_suffix('/').unwrap_or(path);
                let (kind, id) = path.split_once('/')?;
                if !matches!(kind, "shorts" | "live" | "embed") {
                    return None;
                }
                id
            }
        }
        "youtu.be" if video.is_none() => path.strip_suffix('/').unwrap_or(path),
        _ => return None,
    };
    if !valid_video_id(id) {
        return None;
    }
    Some(Destination {
        video_id: id.to_owned(),
        start_seconds: timestamp.unwrap_or(0),
        watch_url: raw.to_owned(),
    })
}

fn parse_start(raw: &str) -> Option<u32> {
    if raw.is_empty() || raw.len() > 32 {
        return None;
    }
    if raw.bytes().all(|b| b.is_ascii_digit()) {
        return raw.parse::<u32>().ok().filter(|n| *n <= i32::MAX as u32);
    }
    let mut digits = String::new();
    let mut total = 0_u32;
    let mut previous = 3601;
    for byte in raw.bytes() {
        if byte.is_ascii_digit() {
            digits.push(char::from(byte));
            continue;
        }
        let unit = match byte {
            b'h' => 3600,
            b'm' => 60,
            b's' => 1,
            _ => return None,
        };
        if unit >= previous || digits.is_empty() {
            return None;
        }
        total = total.checked_add(digits.parse::<u32>().ok()?.checked_mul(unit)?)?;
        digits.clear();
        previous = unit;
    }
    if !digits.is_empty() || previous == 3601 || total > i32::MAX as u32 {
        return None;
    }
    Some(total)
}

/// Video identifiers are not URLs, paths or arbitrary upstream query text.
#[must_use]
pub fn valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Identity selected by a public link or by a bare identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PublicKind {
    Video,
    Playlist,
}

impl PublicKind {
    /// Exact path component of the anonymous eligibility route.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Playlist => "playlist",
        }
    }

    /// Reject generated radio and personal-library aliases such as LL and WL.
    pub fn valid_id(self, id: &str) -> bool {
        match self {
            Self::Video => valid_video_id(id),
            Self::Playlist => {
                (12..=80).contains(&id.len())
                    && ["PL", "UU", "OLAK5uy_"]
                        .iter()
                        .any(|prefix| id.starts_with(prefix))
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            }
        }
    }
}

/// Local selection only. A syntactically valid link is not playback eligibility.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublicSelection {
    pub schema_version: u32,
    pub kind: PublicKind,
    pub id: String,
    pub start_seconds: u32,
    pub watch_url: String,
}

impl PublicSelection {
    fn new(kind: PublicKind, id: &str, start_seconds: u32) -> Option<Self> {
        if !kind.valid_id(id) {
            return None;
        }
        let mut watch_url = match kind {
            PublicKind::Video => format!("https://www.youtube.com/watch?v={id}"),
            PublicKind::Playlist => format!("https://www.youtube.com/playlist?list={id}"),
        };
        if start_seconds != 0 {
            watch_url.push_str(&format!("&t={start_seconds}s"));
        }
        Some(Self {
            schema_version: 1,
            kind,
            id: id.to_owned(),
            start_seconds,
            watch_url,
        })
    }
}

/// The local cross-client JSON operation accepts only the user selection.
pub fn public_prepare(input: &serde_json::Value) -> Result<PublicSelection, &'static str> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request<'a> {
        operation: &'a str,
        input: &'a str,
    }
    let request: Request<'_> =
        Request::deserialize(input).map_err(|_| "Invalid public YouTube request")?;
    if request.operation != "youtubePublicPrepare" {
        return Err("Invalid public YouTube operation");
    }
    parse_public_selection(request.input)
        .ok_or("Enter a public YouTube video or playlist link or ID")
}

/// Reject unrecognized query fields, credentials, and links selecting both a
/// video and a playlist. Known share markers do not enter the canonical URL.
pub fn parse_public_selection(raw: &str) -> Option<PublicSelection> {
    if PublicKind::Video.valid_id(raw) {
        return PublicSelection::new(PublicKind::Video, raw, 0);
    }
    if PublicKind::Playlist.valid_id(raw) {
        return PublicSelection::new(PublicKind::Playlist, raw, 0);
    }
    if raw.len() > 2048
        || !raw.bytes().all(|b| b.is_ascii_graphic())
        || raw.contains(['\\', '%', '#'])
    {
        return None;
    }
    let (host, tail) = raw.strip_prefix("https://")?.split_once('/')?;
    if !matches!(
        host,
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "youtu.be"
    ) {
        return None;
    }
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    let mut fields = std::collections::BTreeMap::new();
    if !query.is_empty() {
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=')?;
            let admitted = match key {
                "v" | "list" | "listType" | "t" | "start" => true,
                "si" | "feature" | "app" => {
                    value.len() <= 128
                        && value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                }
                _ => false,
            };
            if !admitted || value.is_empty() || fields.insert(key, value).is_some() {
                return None;
            }
        }
    }
    if let Some(id) = fields.get("list") {
        if host == "youtu.be"
            || !matches!(path, "playlist" | "embed" | "embed/videoseries")
            || fields.contains_key("v")
            || fields.contains_key("t")
            || fields.contains_key("start")
            || fields
                .get("listType")
                .is_some_and(|kind| *kind != "playlist")
        {
            return None;
        }
        return PublicSelection::new(PublicKind::Playlist, id, 0);
    }
    if fields.contains_key("listType") {
        return None;
    }
    let video = parse_destination(raw)?;
    PublicSelection::new(PublicKind::Video, &video.video_id, video.start_seconds)
}

/// Readiness of the official player for a public selection. YouTube still
/// controls availability when the viewer presses Play.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PublicAvailability {
    Ready,
    NotConfigured,
    NotFound,
    NotEmbeddable,
    Unavailable,
    PlaylistTooLarge,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublicVideo {
    pub video_id: String,
    pub made_for_kids: bool,
}

/// Anonymous eligibility for just the selection. Playlist order is the
/// checked order of an explicit list of video IDs, never a mutable playlist.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublicEligibility {
    pub schema_version: u32,
    pub kind: PublicKind,
    pub id: String,
    pub availability: PublicAvailability,
    pub videos: Vec<PublicVideo>,
    pub checked_at: Option<u64>,
    pub expires_at: Option<u64>,
}

impl PublicEligibility {
    /// Fallback without any positive playback authorization.
    pub fn unavailable(kind: PublicKind, id: &str, availability: PublicAvailability) -> Self {
        Self {
            schema_version: 1,
            kind,
            id: id.to_owned(),
            availability,
            videos: Vec::new(),
            checked_at: None,
            expires_at: None,
        }
    }

    /// Recheck the exact target, every video ID and provider metadata freshness.
    pub fn allows_player(&self, selection: &PublicSelection, now: u64) -> bool {
        self.schema_version == 1
            && selection.schema_version == 1
            && self.id == selection.id
            && self.kind == selection.kind
            && self.kind.valid_id(&self.id)
            && self.availability == PublicAvailability::Ready
            && match self.kind {
                PublicKind::Video => self.videos.len() == 1 && self.videos[0].video_id == self.id,
                PublicKind::Playlist => {
                    (1..=MAX_PUBLIC_PLAYLIST_ITEMS).contains(&self.videos.len())
                        && self
                            .videos
                            .iter()
                            .all(|video| valid_video_id(&video.video_id))
                }
            }
            && fresh(self.checked_at, self.expires_at, now)
    }
}

fn fresh(checked: Option<u64>, expires: Option<u64>, now: u64) -> bool {
    checked.zip(expires).is_some_and(|(checked, expires)| {
        checked <= now.saturating_add(30)
            && expires > now
            && expires > checked
            && expires.saturating_sub(checked) <= MAX_AGE_SECONDS
    })
}

/// Minimal request accepted by the authenticated server endpoint.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrepareRequest {
    /// Video identity already parsed by the client, checked again by the server.
    pub video_id: String,
}

/// Eligibility only: YouTube still decides availability, sign-in, region and ads.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Availability {
    Ready,
    NotConfigured,
    NotFound,
    NotEmbeddable,
    Unavailable,
}

/// The only provider metadata exposed to a client. No token or media URL exists.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preparation {
    /// Version of this admission contract.
    pub schema_version: u32,
    /// Exact requested identity; clients must reject mismatches.
    pub video_id: String,
    /// Whether this client may initialize the official visible player.
    pub availability: Availability,
    /// Provider's current embedding flag, absent if lookup did not succeed.
    pub embeddable: Option<bool>,
    /// Provider's current MadeForKids flag; absence is not equivalent to false.
    pub made_for_kids: Option<bool>,
    /// Unix seconds when metadata was checked.
    pub checked_at: Option<u64>,
    /// Unix seconds beyond which metadata must be refreshed.
    pub expires_at: Option<u64>,
}

impl Preparation {
    /// A truthful fallback result with no positive playback permission.
    #[must_use]
    pub fn unavailable(id: &str, availability: Availability) -> Self {
        Self {
            schema_version: 1,
            video_id: id.to_owned(),
            availability,
            embeddable: None,
            made_for_kids: None,
            checked_at: None,
            expires_at: None,
        }
    }

    /// Fail closed on unknown/MFK-absent, wrong-identity or stale responses.
    #[must_use]
    pub fn allows_player(&self, id: &str, now: u64) -> bool {
        self.schema_version == 1
            && valid_video_id(id)
            && self.video_id == id
            && self.availability == Availability::Ready
            && self.embeddable == Some(true)
            && self.made_for_kids.is_some()
            && fresh(self.checked_at, self.expires_at, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn anonymous_selection_canonicalizes_exact_video_and_playlist_ids() {
        let video = public_prepare(&json!({
            "operation": "youtubePublicPrepare",
            "input": "https://youtu.be/dQw4w9WgXcQ?si=share_marker&t=1m2s"
        }))
        .unwrap();
        assert_eq!(
            serde_json::to_value(&video).unwrap(),
            json!({
                "schemaVersion":1,"kind":"video","id":"dQw4w9WgXcQ","startSeconds":62,
                "watchUrl":"https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=62s"
            })
        );
        assert_eq!(parse_public_selection(&video.watch_url), Some(video));
        let id = "PLC77007E23FF423C6";
        let playlist = parse_public_selection(id).unwrap();
        assert_eq!(playlist.kind, PublicKind::Playlist);
        assert_eq!(
            parse_public_selection(&playlist.watch_url),
            Some(playlist.clone())
        );
        assert_eq!(
            parse_public_selection(&format!(
                "https://www.youtube.com/embed?listType=playlist&list={id}"
            )),
            Some(playlist)
        );
    }

    #[test]
    fn anonymous_selection_never_adopts_a_channel_or_account_input() {
        for input in [
            "https://www.youtube.com/@example",
            "https://www.youtube.com/results?search_query=episode",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PLC77007E23FF423C6",
            "https://www.youtube.com/playlist?list=WL",
            "https://www.youtube.com/playlist?list=RDdQw4w9WgXcQ",
            "https://www.youtube.com/playlist?list=PLC77007E23FF423C6&list=PLC77007E23FF423C7",
            "https://www.youtube.com/embed?listType=user_uploads&list=PLC77007E23FF423C6",
            "https://youtu.be/dQw4w9WgXcQ?token=secret",
            "https://youtu.be/dQw4w9WgXcQ?t=1&start=2",
            "https://youtu.be./dQw4w9WgXcQ",
            "https://youtube.com:443/watch?v=dQw4w9WgXcQ",
        ] {
            assert!(parse_public_selection(input).is_none(), "{input}");
        }
        assert!(
            public_prepare(&json!({
                "operation":"youtubePublicPrepare", "input":"dQw4w9WgXcQ", "token":"fixture"
            }))
            .is_err()
        );
    }

    #[test]
    fn anonymous_eligibility_rejects_wrong_targets_and_stale_or_incomplete_queues() {
        let selection = parse_public_selection("PLC77007E23FF423C6").unwrap();
        let mut checked = PublicEligibility {
            schema_version: 1,
            kind: selection.kind,
            id: selection.id.clone(),
            availability: PublicAvailability::Ready,
            videos: vec![PublicVideo {
                video_id: "dQw4w9WgXcQ".into(),
                made_for_kids: true,
            }],
            checked_at: Some(900),
            expires_at: Some(1200),
        };
        assert!(checked.allows_player(&selection, 1000));
        assert!(!checked.allows_player(&selection, 1200));
        assert!(
            !checked.allows_player(&parse_public_selection("PLC77007E23FF423C7").unwrap(), 1000)
        );
        checked.videos[0].video_id = "another URL".into();
        assert!(!checked.allows_player(&selection, 1000));
        checked.videos.clear();
        assert!(!checked.allows_player(&selection, 1000));
    }
    #[test]
    fn public_video_urls_keep_exact_identity_and_only_one_timestamp() {
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&feature=share&t=1m2s",
            "https://youtu.be/dQw4w9WgXcQ?t=62",
            "https://m.youtube.com/shorts/dQw4w9WgXcQ?start=62",
            "https://www.youtube.com/live/dQw4w9WgXcQ?start=62",
            "https://www.youtube.com/embed/dQw4w9WgXcQ/?start=62",
        ] {
            let parsed = parse_destination(url).unwrap();
            assert_eq!(parsed.video_id, "dQw4w9WgXcQ");
            assert_eq!(parsed.start_seconds, 62);
            assert_eq!(parsed.watch_url, url);
        }
    }
    #[test]
    fn hostile_and_ambiguous_destinations_are_not_provider_playback() {
        for url in [
            "http://youtu.be/dQw4w9WgXcQ",
            "https://youtu.be:443/dQw4w9WgXcQ",
            "https://youtube.com.evil.test/watch?v=dQw4w9WgXcQ",
            "https://user@youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&v=aaaaaaaaaaa",
            "https://youtu.be/dQw4w9WgXcQ?v=aaaaaaaaaaa",
            "https://youtu.be/dQw4w9WgXcQ#t=1",
            "https://youtu.be/dQw4w9WgXcQ?t=1&start=2",
            "https://youtu.be/dQw4w9WgXcQ?t=-1",
            "https://youtu.be/dQw4w9WgXcQ?t=999999999999",
            "https://youtu.be/dQw4w9WgXcQ?t=1s1m",
            "https://youtu.be/%64Qw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ/extra",
            "https://www.youtube.com/playlist?list=dQw4w9WgXcQ",
        ] {
            assert!(parse_destination(url).is_none(), "{url}");
        }
    }
    #[test]
    fn admission_requires_identity_freshness_and_explicit_kids_status() {
        let mut value = Preparation {
            schema_version: 1,
            video_id: "dQw4w9WgXcQ".into(),
            availability: Availability::Ready,
            embeddable: Some(true),
            made_for_kids: Some(true),
            checked_at: Some(1000),
            expires_at: Some(1300),
        };
        assert!(value.allows_player("dQw4w9WgXcQ", 1000));
        assert!(!value.allows_player("aaaaaaaaaaa", 1000));
        assert!(!value.allows_player("dQw4w9WgXcQ", 1300));
        value.made_for_kids = None;
        assert!(!value.allows_player("dQw4w9WgXcQ", 1000));
        value.made_for_kids = Some(false);
        value.expires_at = Some(1301);
        assert!(!value.allows_player("dQw4w9WgXcQ", 1000));
    }
}
