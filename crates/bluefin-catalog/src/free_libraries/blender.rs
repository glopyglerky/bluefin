//! Official Blender Open Movies channel, with exact PeerTube identity resolution.
use super::*;
const CHANNEL: &str = "blender_open_movies";
pub(super) fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit() && !b.is_ascii_uppercase()
            }
        })
}
pub(super) fn records(body: &Value) -> Result<Vec<Record>> {
    let detail = body.get("uuid").is_some();
    let rows: Vec<&Value> = if detail {
        vec![body]
    } else {
        body["data"]
            .as_array()
            .filter(|rows| rows.len() <= PAGE_SIZE)
            .ok_or("The Blender channel returned an invalid page")?
            .iter()
            .collect()
    };
    Ok(rows
        .into_iter()
        .filter_map(|row| record(row, detail))
        .collect())
}
fn record(row: &Value, detail: bool) -> Option<Record> {
    let id = row["uuid"].as_str().filter(|id| uuid(id))?;
    if row["channel"]["name"] != CHANNEL
        || row["channel"]["host"] != "video.blender.org"
        || row["privacy"]["id"] != 1
        || row["nsfw"] != false
        || row["blacklisted"] == true
        || (detail && row["state"]["id"] != 1)
    {
        return None;
    }
    let source = format!("https://video.blender.org/videos/watch/{id}");
    if row["url"].as_str()? != source {
        return None;
    }
    let title = required_text(&row["name"], 1024)?;
    let label = required_text(&row["licence"]["label"], 256)
        .filter(|v| v != "Unknown")
        .map(|v| format!("Publisher license: {v}"))
        .unwrap_or_else(|| "Publisher's public video terms".into());
    let mut record = Record {
        item: Item {
            source_id: "blender".into(),
            id: format!("video-{id}"),
            title: title.clone(),
            kind: "movie".into(),
            creator: "Blender Studio".into(),
            description: row["description"]
                .as_str()
                .map(|s| clean(s, 4096))
                .unwrap_or_default(),
            duration_seconds: row["duration"]
                .as_f64()
                .filter(|v| v.is_finite() && *v > 0.0),
            artwork: None,
            source_url: source.clone(),
            license: License {
                name: label.clone(),
                label,
                url: source.clone(),
            },
            attribution: format!(
                "{title} — Blender Studio. Official Blender Open Movies channel. Original credits and publisher license retained. {source}"
            ),
            allowed_countries: vec![],
            permitted_actions: vec!["openSource".into()],
            has_children: false,
        },
        stream_url: None,
        mime_type: None,
        parent_id: None,
    };
    // The public listing offers Play; its exact detail must still return a
    // published asset on the official instance before a plan can be issued.
    record.item.permitted_actions.push("play".into());
    if let Some(files) = row["files"].as_array().filter(|rows| rows.len() <= 32) {
        let chosen = files
            .iter()
            .filter_map(|file| {
                let url = https_url(
                    file["fileUrl"].as_str()?,
                    &["video.blender.org"],
                    "/object-storage/web_videos/",
                )?;
                let path = Url::parse(&url).ok()?;
                if !path
                    .path()
                    .rsplit('/')
                    .next()?
                    .starts_with(&format!("{id}-"))
                    || !path.path().ends_with(".mp4")
                {
                    return None;
                }
                let resolution = file["resolution"]["id"].as_u64().unwrap_or(1080);
                Some((resolution.abs_diff(720), url))
            })
            .min_by_key(|(distance, _)| *distance);
        if let Some((_, url)) = chosen {
            record.stream_url = Some(url);
            record.mime_type = Some("video/mp4".into());
        }
    }
    if record.stream_url.is_none()
        && let Some(rows) = row["streamingPlaylists"]
            .as_array()
            .filter(|rows| rows.len() <= 8)
    {
        record.stream_url = rows.iter().find_map(|row| {
            https_url(
                row["playlistUrl"].as_str()?,
                &["video.blender.org"],
                "/static/streaming-playlists/",
            )
        });
        if record.stream_url.is_some() {
            record.mime_type = Some("application/vnd.apple.mpegurl".into());
        }
    }
    if row["downloadEnabled"] == true && record.stream_url.is_some() {
        record.item.permitted_actions.push("download".into());
    }
    Some(record)
}
pub(super) fn url(request: &Request) -> Result<Url> {
    let mut url = if request.operation == Operation::Plan {
        let id = request
            .item_id
            .as_deref()
            .and_then(|s| s.strip_prefix("video-"))
            .filter(|s| uuid(s))
            .ok_or("Choose an exact Blender video")?;
        Url::parse(&format!("https://video.blender.org/api/v1/videos/{id}"))
    } else {
        Url::parse("https://video.blender.org/api/v1/video-channels/blender_open_movies/videos")
    }
    .map_err(|_| "Invalid Blender provider")?;
    if request.operation == Operation::Browse {
        url.query_pairs_mut()
            .append_pair("count", &PAGE_SIZE.to_string())
            .append_pair("start", &request.offset()?.to_string());
        if let Some(query) = &request.query {
            url.query_pairs_mut().append_pair("search", query);
        }
    }
    Ok(url)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn detail() -> Value {
        json!({"uuid":"3d95fb3d-c866-42c8-9db1-fe82f48ccb95","url":"https://video.blender.org/videos/watch/3d95fb3d-c866-42c8-9db1-fe82f48ccb95","name":"Spring","channel":{"name":"blender_open_movies","host":"video.blender.org"},"privacy":{"id":1},"state":{"id":1},"nsfw":false,"downloadEnabled":true,"files":[{"resolution":{"id":720},"fileUrl":"https://video.blender.org/object-storage/web_videos/3d95fb3d-c866-42c8-9db1-fe82f48ccb95-720.mp4"}]})
    }
    #[test]
    fn exact_official_published_video_has_a_native_plan() {
        let d = detail();
        let r = records(&d).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].mime_type.as_deref(), Some("video/mp4"));
        assert!(r[0].item.permitted_actions.contains(&"download".into()));
        for field in ["privacy", "state"] {
            let mut d = detail();
            d[field] = json!({"id":2});
            assert!(records(&d).unwrap().is_empty());
        }
        let mut d = detail();
        d["channel"]["host"] = json!("example.invalid");
        assert!(records(&d).unwrap().is_empty());
    }
    #[test]
    fn provider_asset_cannot_be_replaced_by_another_movie() {
        let mut d = detail();
        d["files"][0]["fileUrl"] =
            json!("https://video.blender.org/object-storage/web_videos/other.mp4");
        assert!(records(&d).unwrap()[0].stream_url.is_none());
    }
}
