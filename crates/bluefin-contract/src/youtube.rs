//! Official YouTube player admission. These values never authorize media extraction.
use serde::{Deserialize, Serialize};

/// Maximum lifetime of an eligibility result; clients must not use stale admission.
pub const MAX_AGE_SECONDS: u64 = 300;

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
            && self
                .checked_at
                .zip(self.expires_at)
                .is_some_and(|(checked, expires)| {
                    checked <= now.saturating_add(30)
                        && expires > now
                        && expires > checked
                        && expires.saturating_sub(checked) <= MAX_AGE_SECONDS
                })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
