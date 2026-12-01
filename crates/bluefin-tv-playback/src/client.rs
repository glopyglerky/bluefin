//! Portable policy used by the web-runtime TV clients through the raw WASM ABI.
use crate::{LeaseRequest, MediaKind, PlaybackOptions, VERSION};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClientState {
    pub queue: Vec<String>,
    pub cursor: usize,
    pub position_ticks: u64,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    PublicResource {
        request: Value,
        body: Option<Value>,
    },
    PublicLiveDirectory {
        request: Value,
    },
    FreeBook {
        request: Value,
        body: Option<Value>,
    },
    ExternalSource {
        request: Value,
        body: Option<String>,
    },
    PublicSports {
        request: Value,
        body: Option<String>,
        now: Option<u64>,
    },
    FreeLibrary {
        request: Value,
        body: Option<Value>,
    },
    PublicLive {
        id: Option<String>,
    },
    Lease {
        item: String,
        kind: MediaKind,
        #[serde(rename = "startTicks")]
        start_ticks: u64,
    },
    Queue {
        state: ClientState,
        action: QueueAction,
        item: Option<String>,
    },
    Guide {
        now: i64,
        programs: Vec<Program>,
    },
    Handoff {
        url: String,
    },
    Seek {
        position: u64,
        delta: i64,
        duration: u64,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueueAction {
    Add,
    Next,
    Previous,
    Clear,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Program {
    pub id: String,
    pub channel: String,
    pub name: String,
    pub start: i64,
    pub end: i64,
}
pub fn apply(input: &[u8]) -> Result<Value, &'static str> {
    // JSON escaping may use six bytes for one decoded document byte.
    if input.len() > 6 * 8 * 1024 * 1024 + 65536 {
        return Err("input limit");
    }
    let command: Command = serde_json::from_slice(input).map_err(|_| "invalid command")?;
    let envelope_limit = match &command {
        Command::ExternalSource { request, .. } => {
            let bound = if request["source"]["kind"] == "m3u" {
                8
            } else {
                2
            };
            6 * bound * 1024 * 1024 + 65536
        }
        Command::PublicSports { .. } | Command::FreeLibrary { .. } => 6 * 2 * 1024 * 1024 + 65536,
        Command::PublicResource { .. } => 12 * 1024 * 1024 + 65536,
        Command::FreeBook { .. } => 2 * 1024 * 1024 + 65536,
        _ => 256 * 1024,
    };
    if input.len() > envelope_limit {
        return Err("input limit");
    }
    match command {
        Command::PublicResource { request, body } => {
            if request.to_string().len() > 16384 {
                return Err("Public resource request limit");
            }
            if let Some(body) = body {
                bluefin_catalog::public_resources::complete_response(&request, &body)
            } else {
                bluefin_catalog::public_resources::prepare(&request)
            }
        }
        Command::PublicLiveDirectory { request } => {
            if request.to_string().len() > 4096 {
                return Err("Public directory request limit");
            }
            bluefin_catalog::public_live_directory::Request::parse(&request)?;
            Ok(
                json!({"schema":1,"providerId":bluefin_catalog::public_live_directory::PROVIDER_ID,
                "maxResponseBytes":2*1024*1024}),
            )
        }
        Command::FreeBook { request, body } => {
            if request.to_string().len() > 4096 {
                return Err("Book request limit");
            }
            if let Some(body) = body {
                if body.to_string().len() > 2 * 1024 * 1024 {
                    return Err("Book response limit");
                }
                bluefin_catalog::free_books::complete_response(&request, &body)
            } else {
                Ok(bluefin_catalog::free_books::prepare(&request)?.descriptor())
            }
        }
        Command::ExternalSource { request, body } => {
            if request.to_string().len() > 16384 {
                return Err("Public source request limit");
            }
            if let Some(body) = body {
                let limit = if request["source"]["kind"] == "m3u" {
                    8 * 1024 * 1024
                } else {
                    bluefin_catalog::free_libraries::MAX_BODY_BYTES
                };
                if body.len() > limit {
                    return Err("Public source response limit");
                }
                bluefin_catalog::external_sources::complete(&request, &body)
            } else {
                bluefin_catalog::external_sources::prepare(&request)
            }
        }
        Command::PublicSports { request, body, now } => {
            if request.to_string().len() > 16384 {
                return Err("Public sports request limit");
            }
            if let Some(body) = body {
                if body.len() as u64 > bluefin_catalog::sports::MAX_RESPONSE_BYTES {
                    return Err("Public sports response limit");
                }
                bluefin_catalog::sports::complete(
                    &request,
                    body.as_bytes(),
                    now.ok_or("Public sports clock required")?,
                )
                .map_err(|_| "Invalid public sports response")
            } else {
                bluefin_catalog::sports::prepare(&request)
                    .map_err(|_| "Invalid public sports request")
            }
        }
        Command::FreeLibrary { request, body } => {
            if request.to_string().len() > 16384 {
                return Err("Free library request limit");
            }
            let request = bluefin_catalog::free_libraries::Request::parse(&request)?;
            if let Some(body) = body {
                if body
                    .as_str()
                    .map_or_else(|| body.to_string().len(), str::len)
                    > bluefin_catalog::free_libraries::MAX_BODY_BYTES
                {
                    return Err("Free library response limit");
                }
                return bluefin_catalog::free_libraries::remote_response(&request, &body);
            }
            if let Some(response) = bluefin_catalog::free_libraries::local_response(&request)? {
                return Ok(json!({"response":response}));
            }
            let url = bluefin_catalog::free_libraries::provider_url(&request)?;
            Ok(
                json!({"url":url.as_str(),"maxBytes":bluefin_catalog::free_libraries::MAX_BODY_BYTES,
                "sourceId":request.source_id}),
            )
        }
        Command::PublicLive { id } => {
            let request = match id {
                Some(id) => json!({"operation": "publicLiveChannel", "channelId": id}),
                None => json!({"operation": "publicLiveChannels"}),
            };
            bluefin_catalog::public_live::dispatch(&request)
        }
        Command::Lease {
            item,
            kind,
            start_ticks,
        } => {
            let request = LeaseRequest {
                version: VERSION,
                item_id: item.replace('-', "").to_ascii_lowercase(),
                playback: PlaybackOptions {
                    kind,
                    max_bitrate: if kind == MediaKind::Audio {
                        320_000
                    } else {
                        8_000_000
                    },
                    start_ticks,
                    audio_stream_index: None,
                    subtitle_stream_index: None,
                },
            };
            if !request.valid() {
                return Err("invalid playback");
            }
            serde_json::to_value(request).map_err(|_| "encoding")
        }
        Command::Queue {
            mut state,
            action,
            item,
        } => {
            if state.queue.len() > 200
                || (state.queue.is_empty() && state.cursor != 0)
                || (!state.queue.is_empty() && state.cursor >= state.queue.len())
                || state.queue.iter().any(|i| !valid_id(i))
            {
                return Err("invalid queue");
            }
            match action {
                QueueAction::Add => {
                    let item = item.ok_or("missing item")?;
                    if !valid_id(&item) || state.queue.len() == 200 {
                        return Err("queue limit");
                    }
                    state.queue.push(item);
                }
                QueueAction::Next => {
                    if !state.queue.is_empty() {
                        state.cursor = (state.cursor + 1).min(state.queue.len() - 1);
                    }
                    state.position_ticks = 0;
                }
                QueueAction::Previous => {
                    state.cursor = state.cursor.saturating_sub(1);
                    state.position_ticks = 0;
                }
                QueueAction::Clear => state = ClientState::default(),
            }
            serde_json::to_value(state).map_err(|_| "encoding")
        }
        Command::Guide { now, programs } => {
            if programs.len() > 1000 {
                return Err("guide limit");
            }
            let mut current: Vec<_> = programs
                .into_iter()
                .filter(|p| {
                    p.start <= now
                        && now < p.end
                        && p.end > p.start
                        && p.name.len() <= 512
                        && p.channel.len() <= 128
                })
                .collect();
            current.sort_by(|a, b| a.channel.cmp(&b.channel).then(a.start.cmp(&b.start)));
            Ok(json!(current))
        }
        Command::Handoff { url } => {
            let (provider, kind) = direct_destination(&url).ok_or("unsupported provider link")?;
            Ok(json!({"url":url,"provider":provider,"kind":kind}))
        }
        Command::Seek {
            position,
            delta,
            duration,
        } => Ok(json!(position.saturating_add_signed(delta).min(duration))),
    }
}

type DirectRoute<'a> = (
    &'static str,
    &'static str,
    &'static str,
    &'a dyn Fn(&str) -> bool,
);

fn direct_destination(url: &str) -> Option<(&'static str, &'static str)> {
    let alphanumeric = |id: &str| id.bytes().all(|ch| ch.is_ascii_alphanumeric());
    let number = |id: &str| (6..=8).contains(&id.len()) && id.bytes().all(|ch| ch.is_ascii_digit());
    let slug = |id: &str| {
        (1..=200).contains(&id.len())
            && id.split('-').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
            })
    };
    let uuid = |id: &str| {
        id.len() == 36
            && id.bytes().enumerate().all(|(i, ch)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    ch == b'-'
                } else {
                    ch.is_ascii_hexdigit()
                }
            })
    };
    let opaque = |id: &str| {
        id.bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'-'))
    };
    let routes: [DirectRoute<'_>; 17] = [
        (
            "https://www.youtube.com/watch?v=",
            "YouTube",
            "player",
            &|id| id.len() == 11 && opaque(id),
        ),
        (
            "https://www.netflix.com/watch/",
            "Netflix",
            "player",
            &number,
        ),
        (
            "https://www.netflix.com/title/",
            "Netflix",
            "title",
            &number,
        ),
        (
            "https://www.disneyplus.com/browse/entity-",
            "Disney+",
            "title",
            &uuid,
        ),
        (
            "https://www.disneyplus.com/browse/page-",
            "Disney+",
            "title",
            &uuid,
        ),
        (
            "https://www.disneyplus.com/movies/wd/",
            "Disney+",
            "title",
            &|id| id.len() == 12 && alphanumeric(id),
        ),
        (
            "https://www.disneyplus.com/series/wp/",
            "Disney+",
            "title",
            &|id| id.len() == 12 && alphanumeric(id),
        ),
        ("https://www.hulu.com/movie/", "Hulu", "title", &uuid),
        ("https://www.hulu.com/series/", "Hulu", "title", &uuid),
        (
            "https://www.paramountplus.com/shows/video/",
            "Paramount+",
            "player",
            &|id| {
                id.strip_suffix('/')
                    .is_some_and(|id| (8..=80).contains(&id.len()) && opaque(id))
            },
        ),
        (
            "https://www.peacocktv.com/stream-tv/",
            "Peacock",
            "title",
            &slug,
        ),
        (
            "https://www.peacocktv.com/stream-movies/",
            "Peacock",
            "title",
            &slug,
        ),
        (
            "https://www.amazon.com/gp/video/detail/",
            "Prime Video",
            "title",
            &|id| {
                id.len() == 10
                    && id.starts_with('B')
                    && id
                        .bytes()
                        .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
            },
        ),
        ("https://www.hbomax.com/movie/", "HBO Max", "title", &uuid),
        ("https://www.hbomax.com/show/", "HBO Max", "title", &uuid),
        ("https://tubitv.com/movies/", "Tubi", "title", &|id| {
            (1..=12).contains(&id.len())
                && !id.starts_with('0')
                && id.bytes().all(|ch| ch.is_ascii_digit())
        }),
        ("https://tubitv.com/series/", "Tubi", "title", &|id| {
            (1..=12).contains(&id.len())
                && !id.starts_with('0')
                && id.bytes().all(|ch| ch.is_ascii_digit())
        }),
    ];
    routes
        .into_iter()
        .find_map(|(prefix, provider, kind, valid)| {
            url.strip_prefix(prefix)
                .filter(|id| valid(id))
                .map(|_| (provider, kind))
        })
}
fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lease_rejects_unknown_and_urls() {
        assert!(
            apply(br#"{"op":"lease","item":"https://bad","kind":"video","startTicks":0}"#).is_err()
        );
        assert!(apply(br#"{"op":"lease","item":"00000000000000000000000000000001","kind":"video","startTicks":0,"userId":"admin"}"#).is_err());
    }
    #[test]
    fn guide_boundary_and_seek_are_deterministic() {
        assert_eq!(
            apply(br#"{"op":"seek","position":5,"delta":-10,"duration":100}"#).unwrap(),
            json!(0)
        );
        let p = br#"{"op":"guide","now":20,"programs":[{"id":"a","channel":"One","name":"Original fixture","start":10,"end":20},{"id":"b","channel":"One","name":"Current fixture","start":20,"end":30}]}"#;
        assert_eq!(apply(p).unwrap()[0]["id"], "b");
    }
    #[test]
    fn handoffs_cannot_carry_server_credentials() {
        assert!(apply(br#"{"op":"handoff","url":"https://www.youtube.com/watch?v=abcdefghijk&token=secret"}"#).is_err());
        assert!(
            apply(br#"{"op":"handoff","url":"https://www.youtube.com/watch?v=abcdefghijk"}"#)
                .is_ok()
        );
        assert_eq!(
            apply(br#"{"op":"handoff","url":"https://www.netflix.com/watch/80234304"}"#).unwrap()["kind"],
            "player"
        );
        assert_eq!(
            apply(br#"{"op":"handoff","url":"https://www.peacocktv.com/stream-movies/psych-3-this-is-gus"}"#).unwrap()["provider"],
            "Peacock"
        );
        for invalid in [
            "https://www.netflix.com/watch/80234304?token=secret",
            "https://www.netflix.com@unrelated.test/watch/80234304",
            "https://www.paramountplus.com/shows/video/abc12345/extra/",
            "https://tv.apple.com/movie/umc.cmc.intermediary",
        ] {
            assert_eq!(direct_destination(invalid), None);
        }
    }
}

#[cfg(test)]
mod public_live_tests {
    use super::apply;
    #[test]
    fn public_channels_use_the_shared_catalog_without_a_lease() {
        let channels = apply(br#"{"op":"publicLive"}"#).unwrap();
        assert_eq!(
            channels,
            serde_json::to_value(bluefin_catalog::public_live::CHANNELS).unwrap()
        );
        let selected = apply(br#"{"op":"publicLive","id":"public-live-ebs"}"#).unwrap();
        assert_eq!(selected["streamUrl"], channels[0]["streamUrl"]);
        assert!(selected.get("token").is_none());
        assert!(selected.get("mediaUrl").is_none());
    }
    #[test]
    fn public_selection_rejects_credentials_urls_and_unknown_channels() {
        for request in [
            br#"{"op":"publicLive","token":"private"}"#.as_slice(),
            br#"{"op":"publicLive","id":"https://example.invalid/live.m3u8"}"#.as_slice(),
            br#"{"op":"publicLive","id":"public-live-ebs","url":"https://example.invalid"}"#
                .as_slice(),
        ] {
            assert!(apply(request).is_err());
        }
    }
}

#[cfg(test)]
mod free_library_tests {
    use super::*;
    #[test]
    fn guest_library_requests_share_catalog_policy_and_reject_credentials_or_disabled_sources() {
        let input = json!({"op":"freeLibrary","request":{"operation":"freeLibrarySources","country":"unselected"}});
        let value = apply(&serde_json::to_vec(&input).unwrap()).unwrap();
        assert_eq!(value["response"]["schema"], 1);
        assert!(
            value["response"]["sources"]
                .as_array()
                .unwrap()
                .iter()
                .any(|source| source["id"] == "blender")
        );
        for field in ["token", "server", "streamUrl"] {
            let mut invalid = input.clone();
            invalid["request"][field] = json!("private");
            assert!(apply(&serde_json::to_vec(&invalid).unwrap()).is_err());
        }
        let disabled = json!({"op":"freeLibrary","request":{"operation":"freeLibraryBrowse","country":"US","sourceId":"blender","enabled":false,"freeLibrariesEnabled":true}});
        assert!(apply(&serde_json::to_vec(&disabled).unwrap()).is_err());
    }
    #[test]
    fn reviewed_book_dispatch_preserves_current_choices_and_fixed_identity() {
        let request = json!({"operation":"freeLibraryReadText","sourceId":"gutenberg",
            "itemId":"book-11","country":"US","enabled":true,"freeLibrariesEnabled":true});
        let descriptor =
            apply(&serde_json::to_vec(&json!({"op":"freeBook","request":request})).unwrap())
                .unwrap();
        assert_eq!(descriptor["itemId"], "book-11");
        assert_eq!(descriptor["byteCount"], 151191);
        assert!(descriptor.get("url").is_none());
        for field in ["enabled", "freeLibrariesEnabled"] {
            let mut disabled = request.clone();
            disabled[field] = json!(false);
            assert!(
                apply(&serde_json::to_vec(&json!({"op":"freeBook","request":disabled})).unwrap())
                    .is_err()
            );
        }
        let mut country = request.clone();
        country["country"] = json!("unselected");
        assert!(
            apply(&serde_json::to_vec(&json!({"op":"freeBook","request":country})).unwrap())
                .is_err()
        );
        assert!(apply(&serde_json::to_vec(&json!({"op":"freeBook","request":request,
            "body":{"schema":1,"sourceId":"gutenberg","itemId":"book-11","mimeType":"text/plain","text":"partial"}})).unwrap()).is_err());
    }
}

#[cfg(test)]
mod public_resource_directory_tests {
    use super::*;
    #[test]
    fn complete_resource_command_keeps_exact_shared_selection_and_switches() {
        let request = json!({"operation":"freeLibraryResource","sourceId":"gutenberg",
            "itemId":"ebook-84","country":"US","enabled":true,
            "freeLibrariesEnabled":true,"action":"read"});
        let value =
            apply(&serde_json::to_vec(&json!({"op":"publicResource","request":request})).unwrap())
                .unwrap();
        assert_eq!(value["itemId"], "ebook-84");
        assert_eq!(value["maxTextBytes"], 4 * 1024 * 1024);
        assert_eq!(value["maxResponseBytes"], 12 * 1024 * 1024);
        assert!(value.get("url").is_none());
        for field in ["enabled", "freeLibrariesEnabled"] {
            let mut disabled = request.clone();
            disabled[field] = false.into();
            assert!(
                apply(
                    &serde_json::to_vec(&json!({"op":"publicResource","request":disabled}))
                        .unwrap()
                )
                .is_err()
            );
        }
        for field in ["token", "streamUrl", "server"] {
            let mut decorated = request.clone();
            decorated[field] = "private".into();
            assert!(
                apply(
                    &serde_json::to_vec(&json!({"op":"publicResource","request":decorated}))
                        .unwrap()
                )
                .is_err()
            );
        }
        assert!(apply(&serde_json::to_vec(&json!({"op":"publicResource","request":request,
            "body":{"schema":1,"sourceId":"gutenberg","itemId":"ebook-84","mimeType":"text/plain","text":"partial"}})).unwrap()).is_err());
    }
    #[test]
    fn public_directory_command_validates_country_exact_identity_and_off_before_transport() {
        let request = json!({"operation":"publicLiveDirectoryPlan","providerId":"iptv-org",
            "country":"US","enabled":true,"freeTVEnabled":true,
            "channelId":"public-live-iptv-0123456789abcdef01234567"});
        let value = apply(
            &serde_json::to_vec(&json!({"op":"publicLiveDirectory","request":request})).unwrap(),
        )
        .unwrap();
        assert_eq!(value["providerId"], "iptv-org");
        assert_eq!(value["maxResponseBytes"], 2 * 1024 * 1024);
        for field in ["enabled", "freeTVEnabled"] {
            let mut disabled = request.clone();
            disabled[field] = false.into();
            assert!(
                apply(
                    &serde_json::to_vec(&json!({"op":"publicLiveDirectory","request":disabled}))
                        .unwrap()
                )
                .is_err()
            );
        }
        for (field, replacement) in [
            ("country", "not-a-country"),
            ("channelId", "https://publisher.example/live.m3u8"),
            ("token", "private"),
        ] {
            let mut invalid = request.clone();
            invalid[field] = replacement.into();
            assert!(
                apply(
                    &serde_json::to_vec(&json!({"op":"publicLiveDirectory","request":invalid}))
                        .unwrap()
                )
                .is_err()
            );
        }
    }
}
