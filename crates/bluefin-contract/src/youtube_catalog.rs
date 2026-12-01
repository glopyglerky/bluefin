//! Local source identities and a bounded, checked page from YouTube's catalog.
use super::{
    PublicAvailability, PublicEligibility, PublicKind, PublicSelection, parse_public_selection,
};
use serde::{Deserialize, Serialize};

pub const PUBLIC_SOURCE_PAGE_SIZE: usize = 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PublicSourceKind {
    Channel,
    Handle,
    Playlist,
}

impl PublicSourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Channel => "channel",
            Self::Handle => "handle",
            Self::Playlist => "playlist",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublicSource {
    pub schema_version: u32,
    pub kind: PublicSourceKind,
    pub id: String,
    pub watch_url: String,
}

fn valid_channel_id(id: &str) -> bool {
    id.len() == 24
        && id.starts_with("UC")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

impl PublicSource {
    pub fn from_identity(kind: PublicSourceKind, id: &str) -> Option<Self> {
        let watch_url = match kind {
            PublicSourceKind::Channel if valid_channel_id(id) => {
                format!("https://www.youtube.com/channel/{id}")
            }
            PublicSourceKind::Playlist if PublicKind::Playlist.valid_id(id) => {
                format!("https://www.youtube.com/playlist?list={id}")
            }
            PublicSourceKind::Handle
                if (1..=30).contains(&id.chars().count())
                    && id.starts_with(char::is_alphanumeric)
                    && id.ends_with(char::is_alphanumeric)
                    && id
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-')) =>
            {
                let mut url = "https://www.youtube.com/@".to_owned();
                for b in id.bytes() {
                    if b.is_ascii() {
                        url.push(char::from(b));
                    } else {
                        use std::fmt::Write;
                        write!(url, "%{b:02X}").ok()?;
                    }
                }
                url
            }
            _ => return None,
        };
        Some(Self {
            schema_version: 1,
            kind,
            id: id.to_owned(),
            watch_url,
        })
    }
}

fn decode_handle(raw: &str) -> Option<String> {
    let mut bytes = raw.as_bytes().iter().copied();
    let mut decoded = Vec::with_capacity(raw.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            decoded.push((high * 16 + low) as u8);
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).ok()
}

pub fn parse_public_source(input: &str) -> Option<PublicSource> {
    if input.len() > 2048 {
        return None;
    }
    if let Some(selection) =
        parse_public_selection(input).filter(|item| item.kind == PublicKind::Playlist)
    {
        return PublicSource::from_identity(PublicSourceKind::Playlist, &selection.id);
    }
    if valid_channel_id(input) {
        return PublicSource::from_identity(PublicSourceKind::Channel, input);
    }
    if let Some(handle) = input.strip_prefix('@') {
        return PublicSource::from_identity(PublicSourceKind::Handle, handle);
    }
    let (host, rest) = input.strip_prefix("https://")?.split_once('/')?;
    if !matches!(host, "youtube.com" | "www.youtube.com" | "m.youtube.com") {
        return None;
    }
    let path = if let Some((path, query)) = rest.split_once('?') {
        let share = query.strip_prefix("si=")?;
        if share.is_empty()
            || share.len() > 128
            || !share
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return None;
        }
        path
    } else {
        rest
    };
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path
        .strip_suffix("/videos")
        .or_else(|| path.strip_suffix("/featured"))
        .unwrap_or(path);
    if let Some(id) = path.strip_prefix("channel/") {
        return PublicSource::from_identity(PublicSourceKind::Channel, id);
    }
    let handle = decode_handle(path.strip_prefix('@')?)?;
    PublicSource::from_identity(PublicSourceKind::Handle, &handle)
}

pub fn public_source_prepare(input: &serde_json::Value) -> Result<PublicSource, &'static str> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request<'a> {
        operation: &'a str,
        input: &'a str,
    }
    let Request { operation, input } =
        Request::deserialize(input).map_err(|_| "Invalid public YouTube source request")?;
    if operation != "youtubePublicSourcePrepare" {
        return Err("Invalid public YouTube source operation");
    }
    parse_public_source(input).ok_or("Enter a public YouTube channel, handle, or playlist")
}

pub fn valid_public_source_cursor(cursor: &str) -> bool {
    cursor.len() == 32
        && cursor
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PublicBrowseAvailability {
    Ready,
    NotConfigured,
    NotFound,
    Unavailable,
    CursorExpired,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublicSourceItem {
    pub title: String,
    pub selection: PublicSelection,
    pub eligibility: PublicEligibility,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublicSourcePage {
    pub schema_version: u32,
    pub source: PublicSource,
    pub availability: PublicBrowseAvailability,
    pub items: Vec<PublicSourceItem>,
    pub next_cursor: Option<String>,
}

impl PublicSourcePage {
    pub fn unavailable(source: PublicSource, availability: PublicBrowseAvailability) -> Self {
        Self {
            schema_version: 1,
            source,
            availability,
            items: Vec::new(),
            next_cursor: None,
        }
    }

    pub fn matches(&self, source: &PublicSource, now: u64) -> bool {
        if self.schema_version != 1 || &self.source != source {
            return false;
        }
        if self.availability != PublicBrowseAvailability::Ready {
            return self.items.is_empty() && self.next_cursor.is_none();
        }
        self.next_cursor
            .as_deref()
            .is_none_or(valid_public_source_cursor)
            && self.items.len() <= PUBLIC_SOURCE_PAGE_SIZE
            && self.items.iter().all(|row| {
                !row.title.trim().is_empty()
                    && row.title.len() <= 640
                    && !row.title.chars().any(char::is_control)
                    && PublicSelection::new(PublicKind::Video, &row.selection.id, 0).as_ref()
                        == Some(&row.selection)
                    && row.eligibility.schema_version == 1
                    && row.eligibility.kind == PublicKind::Video
                    && row.eligibility.id == row.selection.id
                    && if row.eligibility.availability == PublicAvailability::Ready {
                        row.eligibility.allows_player(&row.selection, now)
                    } else {
                        row.eligibility.videos.is_empty()
                            && row.eligibility.checked_at.is_none()
                            && row.eligibility.expires_at.is_none()
                    }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_sources_are_canonical_and_keep_provider_parameters_out() {
        let channel = "UCK8sQmJBp8GCxrOtXWBpyEA";
        let source = parse_public_source(&format!(
            "https://www.youtube.com/channel/{channel}/videos?si=share"
        ))
        .unwrap();
        assert_eq!(source.kind, PublicSourceKind::Channel);
        assert_eq!(source.id, channel);
        let handle = parse_public_source("https://www.youtube.com/@caf%C3%A9").unwrap();
        assert_eq!(handle.id, "café");
        assert_eq!(handle.watch_url, "https://www.youtube.com/@caf%C3%A9");
        assert_eq!(
            parse_public_source("PLC77007E23FF423C6").unwrap().kind,
            PublicSourceKind::Playlist
        );
        for raw in [
            "https://youtube.com/@x%2fy",
            "https://youtube.com/@name?key=bad",
            "https://evil.invalid/@name",
            "https://youtube.com/@name#fragment",
            "WL",
            "M7lc1UVf-VE",
        ] {
            assert!(parse_public_source(raw).is_none(), "{raw}");
        }
    }
}
