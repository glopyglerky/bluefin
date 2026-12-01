//! Public, user-added extended M3U playlists. No credentials or player-context overrides.
use super::*;

const MAX_ENTRIES: usize = 25_000;

fn metadata(raw: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    for (index, character) in raw.char_indices() {
        if character == '"' {
            quoted = !quoted;
        }
        if character == ',' && !quoted {
            return Some((&raw[..index], &raw[index + 1..]));
        }
    }
    None
}
fn attribute(raw: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    for (start, _) in raw.match_indices(&needle) {
        if start != 0 && !raw[..start].ends_with(char::is_whitespace) {
            continue;
        }
        let rest = &raw[start + needle.len()..];
        let end = rest.find('"')?;
        return Some(clean(&rest[..end], 256));
    }
    None
}
fn stream_url(raw: &str) -> Option<Url> {
    let url = public_url(raw).ok()?;
    if url.query_pairs().any(|(key, _)| {
        matches!(
            key.to_ascii_lowercase().as_str(),
            "token"
                | "access_token"
                | "auth"
                | "authorization"
                | "api_key"
                | "apikey"
                | "password"
                | "passwd"
                | "secret"
                | "key"
                | "hdnea"
                | "hdnts"
                | "signature"
                | "sig"
        )
    }) {
        return None;
    }
    Some(url)
}
/// Parse a whole bounded playlist; the normal source adapter supplies exact paging and plans.
pub(super) fn parse(request: &Request, body: &str) -> Result<Document> {
    let mut lines = body.trim_start_matches('\u{feff}').lines();
    if !lines
        .next()
        .is_some_and(|line| line.trim().starts_with("#EXTM3U"))
    {
        return Err("Use an extended M3U channel playlist");
    }
    let mut pending: Option<(&str, &str)> = None;
    let mut blocked = false;
    let mut records = Vec::new();
    let mut entries = 0usize;
    for line in lines {
        let line = line.trim();
        if line.len() > 8192 {
            return Err("A channel playlist line is too long");
        }
        if line.starts_with("#EXT-X-") {
            return Err("Add a channel playlist, not an HLS media manifest");
        }
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            pending = metadata(info);
            blocked = false;
            entries += 1;
            if entries > MAX_ENTRIES {
                return Err("Use a playlist with at most 25000 channels");
            }
            continue;
        }
        if line.starts_with("#EXTVLCOPT:")
            || line.starts_with("#EXTHTTP:")
            || line.starts_with("#KODIPROP:")
        {
            blocked = true;
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((info, title)) = pending.take() else {
            continue;
        };
        if blocked {
            continue;
        }
        let Some(url) = stream_url(line) else {
            continue;
        };
        let title = attribute(info, "tvg-name")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| clean(title, 1024));
        if title.is_empty() {
            continue;
        }
        let identity = attribute(info, "tvg-id")
            .filter(|s| !s.is_empty())
            .map(|id| format!("{id}\n{title}"))
            .unwrap_or_else(|| url.to_string());
        let mut record = base_record(
            request,
            &identity,
            &title,
            &request.descriptor.url,
            "tvChannel",
        );
        let group = attribute(info, "group-title").unwrap_or_default();
        record.item.description = if group.is_empty() {
            "Live stream from your playlist. Availability and broadcast rights follow the publisher.".into()
        } else {
            format!("{group}. Availability and broadcast rights follow the publisher.")
        };
        record.item.license.name = "Broadcaster terms".into();
        record.item.license.label =
            "Public stream supplied by your playlist; broadcast rights remain with the broadcaster"
                .into();
        let path = url.path().to_ascii_lowercase();
        let mime = if path.ends_with(".m3u8") {
            Some("application/vnd.apple.mpegurl")
        } else if path.ends_with(".mp4") {
            Some("video/mp4")
        } else if path.ends_with(".mp3") {
            Some("audio/mpeg")
        } else if path.ends_with(".aac") {
            Some("audio/aac")
        } else {
            None
        };
        if let Some(mime) = mime {
            asset(&mut record, url.to_string(), mime, false);
            if !mime.starts_with("audio/") {
                record.item.kind = "tvChannel".into();
            }
        }
        records.push(record);
    }
    Ok(Document {
        records,
        next_url: None,
        raw_count: entries,
        total: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn request() -> Value {
        let descriptor = json!({"kind":"m3u","url":"https://playlist.example.org/channels.m3u"});
        let inspected =
            inspect(&json!({"operation":"externalSourceInspect","source":descriptor})).unwrap();
        json!({"operation":"externalSourceBrowse","source":inspected["descriptor"],
            "sourceId":inspected["source"]["id"],"enabled":true,"freeLibrariesEnabled":true})
    }
    #[test]
    fn playlist_pages_and_exact_plan_preserve_live_source_identity() {
        let mut body = String::from("#EXTM3U\n");
        for i in 0..43 {
            body.push_str(&format!("#EXTINF:-1 tvg-id=\"news{i}\" group-title=\"News, public\",Channel {i}\nhttps://media.example.org/live{i}.m3u8\n"));
        }
        let mut input = request();
        let first = complete(&input, &body).unwrap();
        assert_eq!(first["items"].as_array().unwrap().len(), 20);
        assert_eq!(first["items"][0]["kind"], "tvChannel");
        assert_eq!(
            first["items"][0]["permittedActions"],
            json!(["openSource", "play"])
        );
        input["cursor"] = first["nextCursor"].clone();
        let second = complete(&input, &body).unwrap();
        assert_eq!(second["items"][0]["title"], "Channel 20");
        input["operation"] = json!("externalSourcePlan");
        input["itemId"] = second["items"][0]["id"].clone();
        input["cursor"] = second["items"][0]["catalogCursor"].clone();
        assert_eq!(
            complete(&input, &body).unwrap()["streamUrl"],
            "https://media.example.org/live20.m3u8"
        );
        input["action"] = json!("download");
        assert!(complete(&input, &body).is_err());
    }
    #[test]
    fn playlist_never_adds_credentials_headers_or_private_streams() {
        let body = "#EXTM3U\n#EXTINF:-1,Good\nhttps://media.example.org/live.m3u8\n#EXTINF:-1,Private\nhttps://192.168.1.1/live.m3u8\n#EXTINF:-1,Header\n#EXTVLCOPT:http-referrer=https://secret.example.org\nhttps://media.example.org/header.m3u8\n#EXTINF:-1,Token\nhttps://media.example.org/live.m3u8?token=private\n";
        let page = complete(&request(), body).unwrap();
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        assert_eq!(page["items"][0]["title"], "Good");
        assert!(complete(&request(), "#EXTM3U\n#EXT-X-VERSION:3\nsegment.ts").is_err());
    }
    #[test]
    fn playlist_search_and_disabled_source_use_existing_preference_boundary() {
        let mut input = request();
        let body = "#EXTM3U\n#EXTINF:-1,Science\nhttps://media.example.org/science.m3u8\n#EXTINF:-1,History\nhttps://media.example.org/history.m3u8\n";
        input["query"] = json!("history");
        assert_eq!(
            complete(&input, body).unwrap()["items"][0]["title"],
            "History"
        );
        input["enabled"] = json!(false);
        assert!(prepare(&input).is_err());
        assert!(complete(&input, body).is_err());
    }
}
