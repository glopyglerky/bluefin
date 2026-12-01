//! Exact shared-song offers, imported-file fingerprints and HTTP range semantics.
use crate::{device_link_journal::hex, protocol::Result};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bluefin_contract::owned_library::{AudioFormat, ImportSource, MAX_AUDIO_BYTES, OwnedTrack};
#[cfg(target_arch = "wasm32")]
use mesh_connect::browser::peer_media::Share;
use mesh_connect::device_link::Peer;
#[cfg(not(target_arch = "wasm32"))]
use mesh_connect::native::peer_media::Share;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_CODE: usize = 8192;
pub const HASH_CHUNK: usize = 1024 * 1024;
pub const STREAM_CHUNK: usize = 8192;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub share: Share,
    pub item: OwnedTrack,
}
impl Offer {
    pub fn validate(&self) -> Result<()> {
        self.share
            .validate()
            .map_err(|_| "Invalid shared song grant.")?;
        self.item.validate().map_err(|_| "Invalid imported song.")?;
        Ok(())
    }
    pub fn peer(&self) -> Peer {
        Peer {
            endpoint_id: self.share.address.endpoint_id,
            certificate_sha256: self.share.address.server_certificate_sha256,
        }
    }
    pub fn code(&self) -> Result<String> {
        self.validate()?;
        let bytes =
            serde_json::to_vec(self).map_err(|_| "The shared song could not be encoded.")?;
        let code = format!("BFM1-{}", STANDARD.encode(bytes));
        if code.len() > MAX_CODE {
            return Err("Shared song code size limit.".into());
        }
        Ok(code)
    }
    pub fn decode(code: &str) -> Result<Self> {
        if code.len() > MAX_CODE {
            return Err("Shared song code size limit.".into());
        }
        let bytes = STANDARD
            .decode(
                code.trim()
                    .strip_prefix("BFM1-")
                    .ok_or("Enter a Bluefin shared song code.")?,
            )
            .map_err(|_| "Invalid shared song encoding.")?;
        if bytes.len() > 6144 {
            return Err("Shared song size limit.".into());
        }
        let offer: Self =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid shared song record.")?;
        offer.validate()?;
        Ok(offer)
    }
    pub fn require_linked(&self, peers: &[Peer]) -> Result<()> {
        self.validate()?;
        if !peers.contains(&self.peer()) {
            return Err("Link directly with this song's sender before opening its grant.".into());
        }
        Ok(())
    }
}
pub fn mime(format: AudioFormat) -> &'static str {
    match format {
        AudioFormat::Mp3 => "audio/mpeg",
        AudioFormat::Aac => "audio/aac",
        AudioFormat::M4a => "audio/mp4",
        AudioFormat::Flac => "audio/flac",
        AudioFormat::Wav => "audio/wav",
        AudioFormat::Aiff => "audio/aiff",
    }
}
pub struct AudioHasher {
    hash: Sha256,
    expected: u64,
    read: u64,
    format: AudioFormat,
    title: String,
    imported: u64,
}
impl AudioHasher {
    pub fn new(name: &str, bytes: u64, prefix: &[u8], now: u64) -> Result<Self> {
        if bytes == 0
            || bytes > MAX_AUDIO_BYTES
            || prefix.len() > 64
            || prefix.len() as u64 > bytes
            || name.len() > 4096
        {
            return Err("Choose a local audio file of at most 2 GiB.".into());
        }
        let extension = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
        let format = AudioFormat::detect(prefix, extension).map_err(|e| e.to_string())?;
        let raw = name
            .rsplit_once('.')
            .map(|(base, _)| base)
            .unwrap_or(name)
            .trim();
        let mut title = String::new();
        for ch in raw.chars().filter(|ch| !ch.is_control()) {
            if title.len() + ch.len_utf8() > 512 {
                break;
            }
            title.push(ch);
        }
        if title.trim().is_empty() {
            return Err("The imported song needs a title.".into());
        }
        Ok(Self {
            hash: Sha256::new(),
            expected: bytes,
            read: 0,
            format,
            title,
            imported: now,
        })
    }
    pub fn update(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty()
            || bytes.len() > HASH_CHUNK
            || self
                .read
                .checked_add(bytes.len() as u64)
                .is_none_or(|n| n > self.expected)
        {
            return Err("The selected file changed or exceeded its declared size.".into());
        }
        self.hash.update(bytes);
        self.read += bytes.len() as u64;
        Ok(())
    }
    pub fn finish(self) -> Result<OwnedTrack> {
        if self.read != self.expected {
            return Err("The complete selected file could not be verified.".into());
        }
        let track = OwnedTrack {
            id: hex(&self.hash.finalize()),
            title: self.title,
            format: self.format,
            byte_length: self.expected,
            imported_at_unix_ms: self.imported,
            source: ImportSource::UserFileImport,
        };
        track.validate().map_err(|e| e.to_string())?;
        Ok(track)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub status: u16,
    pub first: u64,
    pub end: u64,
    pub head: bool,
    pub headers: Vec<(String, String)>,
}
pub fn range(method: &str, raw: &str, length: u64, format: AudioFormat) -> Result<Span> {
    if !matches!(method, "GET" | "HEAD")
        || length == 0
        || length > MAX_AUDIO_BYTES
        || raw.len() > 128
    {
        return Err("Invalid shared audio request.".into());
    }
    let mut headers = vec![
        ("Content-Type".into(), mime(format).into()),
        ("Accept-Ranges".into(), "bytes".into()),
    ];
    let selected = if raw.is_empty() {
        Some((0, length, false))
    } else {
        let pair = raw.strip_prefix("bytes=").and_then(|s| s.split_once('-'));
        match pair {
            Some(("", suffix))
                if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) =>
            {
                suffix
                    .parse::<u64>()
                    .ok()
                    .filter(|n| *n > 0)
                    .map(|n| (length.saturating_sub(n), length, true))
            }
            Some((start, end))
                if !start.is_empty()
                    && start.bytes().all(|b| b.is_ascii_digit())
                    && end.bytes().all(|b| b.is_ascii_digit()) =>
            {
                let start = start.parse::<u64>().ok();
                let end = if end.is_empty() {
                    Some(length - 1)
                } else {
                    end.parse::<u64>().ok()
                };
                start
                    .zip(end)
                    .filter(|(a, b)| *a < length && a <= b)
                    .map(|(a, b)| (a, b.min(length - 1) + 1, true))
            }
            _ => None,
        }
    };
    let Some((first, end, partial)) = selected else {
        headers.push(("Content-Range".into(), format!("bytes */{length}")));
        headers.push(("Content-Length".into(), "0".into()));
        return Ok(Span {
            status: 416,
            first: 0,
            end: 0,
            head: true,
            headers,
        });
    };
    headers.push(("Content-Length".into(), (end - first).to_string()));
    if partial {
        headers.push((
            "Content-Range".into(),
            format!("bytes {first}-{}/{length}", end - 1),
        ));
    }
    Ok(Span {
        status: if partial { 206 } else { 200 },
        first,
        end,
        head: method == "HEAD",
        headers,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn peer_ranges_cover_full_open_suffix_head_and_reject_multi_overflow() {
        let all = range("GET", "", 100, AudioFormat::Mp3).unwrap();
        assert_eq!((all.status, all.first, all.end), (200, 0, 100));
        for (raw, first, end) in [
            ("bytes=10-19", 10, 20),
            ("bytes=95-", 95, 100),
            ("bytes=-5", 95, 100),
            ("bytes=-999", 0, 100),
            ("bytes=90-999", 90, 100),
        ] {
            let span = range("GET", raw, 100, AudioFormat::Mp3).unwrap();
            assert_eq!((span.status, span.first, span.end), (206, first, end));
        }
        assert!(
            range("HEAD", "bytes=0-9", 100, AudioFormat::Mp3)
                .unwrap()
                .head
        );
        for raw in [
            "bytes=100-",
            "bytes=10-9",
            "bytes=0-1,5-6",
            "bytes=-0",
            "bytes=+1-9",
            "bytes=18446744073709551616-",
            "items=0-1",
        ] {
            assert_eq!(
                range("GET", raw, 100, AudioFormat::Mp3).unwrap().status,
                416
            );
        }
    }
    #[test]
    fn imported_audio_hashes_all_bytes_and_rejects_truncation_or_wrong_container() {
        let bytes = b"ID3-owned-audio-fixture";
        let mut h = AudioHasher::new("selected.mp3", bytes.len() as u64, bytes, 1).unwrap();
        h.update(&bytes[..3]).unwrap();
        h.update(&bytes[3..]).unwrap();
        let track = h.finish().unwrap();
        assert_eq!(track.id, hex(&Sha256::digest(bytes)));
        let mut short = AudioHasher::new("selected.mp3", bytes.len() as u64, bytes, 1).unwrap();
        short.update(&bytes[..3]).unwrap();
        assert!(short.finish().is_err());
        assert!(AudioHasher::new("stream.m3u8", 8, b"#EXTM3U", 1).is_err());
        assert!(AudioHasher::new("remote.mp3", 8, b"<html>", 1).is_err());
    }
    fn offer() -> Offer {
        serde_json::from_value(serde_json::json!({"share":{"address":{"endpoint_id":vec![2_u8;32],"server_certificate_sha256":vec![3_u8;32],"service":"bluefin/peer-media/1","relay_urls":[],"direct_addresses":["127.0.0.1:12345"]},"grant_id":vec![4_u8;32]},"item":{"id":"a".repeat(64),"title":"Selected song","format":"mp3","byteLength":12,"importedAtUnixMs":1,"source":"user_file_import"}})).unwrap()
    }
    #[test]
    fn peer_offer_binds_the_exact_saved_sender_and_has_no_transitive_authority() {
        let offer = offer();
        let code = offer.code().unwrap();
        assert_eq!(Offer::decode(&code).unwrap().item.title, "Selected song");
        assert!(offer.require_linked(&[]).is_err());
        assert!(offer.require_linked(&[offer.peer()]).is_ok());
        let changed = Peer {
            certificate_sha256: [7; 32],
            ..offer.peer()
        };
        assert!(offer.require_linked(&[changed]).is_err());
    }
    #[test]
    fn peer_offer_refuses_provider_sources_zero_grants_extra_authority_and_oversize() {
        let value = serde_json::to_value(offer()).unwrap();
        for (key, replacement) in [
            ("source", serde_json::json!("peer_cache")),
            ("byteLength", serde_json::json!(0)),
        ] {
            let mut bad = value.clone();
            bad["item"][key] = replacement;
            assert!(Offer::decode(&format!("BFM1-{}", STANDARD.encode(bad.to_string()))).is_err());
        }
        let mut zero = value.clone();
        zero["share"]["grant_id"] = serde_json::json!(vec![0_u8; 32]);
        assert!(Offer::decode(&format!("BFM1-{}", STANDARD.encode(zero.to_string()))).is_err());
        let mut extra = value;
        extra["token"] = serde_json::json!("fixture");
        assert!(Offer::decode(&format!("BFM1-{}", STANDARD.encode(extra.to_string()))).is_err());
        assert!(Offer::decode(&"A".repeat(MAX_CODE + 1)).is_err());
    }
}
