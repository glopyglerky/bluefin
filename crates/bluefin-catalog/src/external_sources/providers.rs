use super::*;
fn text(row: &Value, key: &str, limit: usize) -> String {
    clean(row[key].as_str().unwrap_or(""), limit)
}
fn address(row: &Value, key: &str) -> Option<String> {
    public_url(row[key].as_str()?).ok().map(|u| u.to_string())
}
fn artwork(_request: &Request, row: &Value, page: &str) -> Option<Artwork> {
    let data = &row["artwork"];
    let url = address(data, "url")?;
    Some(Artwork {
        url,
        creator: text(data, "creator", 1024),
        license_name: text(data, "licenseName", 256),
        license_url: address(data, "licenseUrl")?,
        attribution: text(data, "attribution", 2048),
        source_url: address(data, "sourceUrl").unwrap_or_else(|| page.into()),
    })
}
pub(super) fn catalog(request: &Request, body: &str) -> Result<Document> {
    let data: Value =
        serde_json::from_str(body).map_err(|_| "The public catalog is not valid JSON")?;
    if data["schema"] != 1 && data["schemaVersion"] != 1 {
        return Err("Use a public catalog with schema 1");
    }
    let rows = data["items"]
        .as_array()
        .ok_or("This public catalog has no items")?;
    if rows.len() > 500 {
        return Err("Use a catalog with at most 500 entries per page");
    }
    let mut records = Vec::new();
    for row in rows {
        let title = text(row, "title", 1024);
        let identity = text(row, "id", 256);
        if title.is_empty() || identity.is_empty() {
            continue;
        }
        let Some(page) = address(row, "sourceUrl") else {
            continue;
        };
        let kind = row["kind"]
            .as_str()
            .or_else(|| row["mediaType"].as_str())
            .unwrap_or("episode");
        let kind = match kind {
            "movie" | "series" | "episode" | "musicVideo" | "audio" | "audiobook" | "book" => kind,
            "video" => "episode",
            _ => continue,
        };
        let mut record = base_record(request, &identity, &title, &page, kind);
        record.item.creator = text(row, "creator", 2048);
        if record.item.creator.is_empty() {
            record.item.creator = request.source.title.clone();
        }
        record.item.description = text(row, "description", 4096);
        record.item.attribution = text(row, "attribution", 4096);
        if record.item.attribution.is_empty() {
            record.item.attribution = format!("{} · {}", record.item.creator, request.source.title);
        }
        let license = &row["license"];
        let license_url = address(license, "url").or_else(|| address(row, "licenseUrl"));
        let license_name = license["name"]
            .as_str()
            .or_else(|| license.as_str())
            .map(|s| clean(s, 256))
            .unwrap_or_default();
        if let Some(url) = license_url.filter(|_| !license_name.is_empty()) {
            record.item.license = License {
                name: license_name.clone(),
                url,
                label: license_name,
            };
        }
        record.item.artwork = artwork(request, row, &page);
        record.item.duration_seconds = row["durationSeconds"]
            .as_f64()
            .filter(|v| v.is_finite() && *v > 0.0 && *v < 7.0 * 24.0 * 3600.0);
        // An unknown territory restriction cannot disappear while normalizing a custom catalog.
        for field in ["allowedCountries", "countries"] {
            if row
                .get(field)
                .is_some_and(|value| !value.is_null() && !value.is_array())
            {
                return Err("Invalid item country restriction");
            }
        }
        if row["allowedCountries"].is_array()
            && row["countries"].is_array()
            && row["allowedCountries"] != row["countries"]
        {
            return Err("Conflicting item country restrictions");
        }
        let allowed = &row["allowedCountries"];
        if let Some(countries) = allowed.as_array().or_else(|| row["countries"].as_array())
            && !countries.is_empty()
        {
            // The caller's region was validated in Request; retain this restriction and filter below.
            let mut parsed = Vec::new();
            for country in countries {
                let Some(country) = country
                    .as_str()
                    .and_then(|s| crate::CountryCode::parse(s).ok())
                else {
                    return Err("Invalid item country restriction");
                };
                parsed.push(country.as_str().to_string());
            }
            record.item.allowed_countries = parsed;
        }
        let actions = row["permittedActions"].as_array();
        let Some(stream) = address(row, "streamUrl") else {
            records.push(record);
            continue;
        };
        let mime = row["mimeType"].as_str().unwrap_or("");
        if let Some(media_kind) = mime_kind(mime) {
            let required = if media_kind == "book" { "read" } else { "play" };
            let render = actions.is_some_and(|a| a.iter().any(|v| v == required));
            let download = actions.is_some_and(|a| a.iter().any(|v| v == "download"));
            let matching_kind = match media_kind {
                "book" => kind == "book",
                "audio" => matches!(kind, "audio" | "audiobook"),
                _ => matches!(kind, "movie" | "episode" | "musicVideo"),
            };
            if matching_kind && (render || download) {
                asset(&mut record, stream, mime, download);
                record.item.kind = kind.into();
                if !render {
                    record
                        .item
                        .permitted_actions
                        .retain(|action| !matches!(action.as_str(), "play" | "read"));
                }
            }
        }
        records.push(record);
    }
    let next_url = data["next"]
        .as_str()
        .and_then(|s| resolved(&request.page_url, s));
    Ok(Document {
        records,
        next_url,
        raw_count: rows.len(),
        total: None,
    })
}
fn number_id(row: &Value, key: &str) -> Option<u64> {
    row[key]["id"].as_u64().or_else(|| row[key].as_u64())
}
pub(super) fn peertube(request: &Request, body: &str) -> Result<Document> {
    let data: Value =
        serde_json::from_str(body).map_err(|_| "The public video source returned invalid JSON")?;
    let is_plan = request.operation == "externalSourcePlan";
    let rows: Vec<&Value> = if is_plan {
        vec![&data]
    } else {
        data["data"]
            .as_array()
            .ok_or("This is not a PeerTube video catalog")?
            .iter()
            .collect()
    };
    if rows.len() > PAGE_SIZE {
        return Err("The video source returned too many entries");
    }
    let raw_count = rows.len();
    let mut records = Vec::new();
    for entry in rows {
        let row = if entry["video"].is_object() {
            &entry["video"]
        } else {
            entry
        };
        let Some(uuid) = row["uuid"].as_str().filter(|s| valid_uuid(s)) else {
            continue;
        };
        if row["nsfw"] == true
            || row["blacklisted"] == true
            || number_id(row, "privacy").is_some_and(|v| v != 1)
            || number_id(row, "state").is_some_and(|v| v != 1)
        {
            continue;
        }
        if is_plan && (number_id(row, "privacy") != Some(1) || number_id(row, "state") != Some(1)) {
            return Err("This video is not publicly playable");
        }
        let Some(page) = address(row, "url") else {
            continue;
        };
        let title = text(row, "name", 1024);
        if title.is_empty() {
            continue;
        }
        let mut record = base_record(request, uuid, &title, &page, "episode");
        record.item.id = format!("video-{uuid}");
        record.item.creator = text(&row["channel"], "displayName", 1024);
        if record.item.creator.is_empty() {
            record.item.creator = text(&row["account"], "displayName", 1024);
        }
        if record.item.creator.is_empty() {
            record.item.creator = request.source.title.clone();
        }
        record.item.description = text(row, "description", 4096);
        record.item.attribution = format!("{} · {}", record.item.creator, request.source.title);
        record.item.duration_seconds = row["duration"]
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0);
        let label = text(&row["licence"], "label", 256);
        if !label.is_empty() {
            record.item.license.name = label.clone();
            record.item.license.label = label;
        }
        if let Some(url) = row["thumbnailPath"]
            .as_str()
            .and_then(|s| resolved(&request.page_url, s))
        {
            record.item.artwork = Some(Artwork {
                url,
                creator: record.item.creator.clone(),
                license_name: "Publisher-provided video artwork".into(),
                license_url: page.clone(),
                attribution: record.item.attribution.clone(),
                source_url: page.clone(),
            });
        }
        // Public list metadata is sufficient to offer a Play action; the exact detail request must
        // separately confirm publication, privacy and a provider-returned asset before playback.
        if !is_plan {
            record.item.permitted_actions.push("play".into());
        }
        let file = row["files"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|f| address(f, "fileUrl").map(|url| (url, "video/mp4")));
        let playlist = row["streamingPlaylists"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|f| {
                address(f, "playlistUrl").map(|url| (url, "application/vnd.apple.mpegurl"))
            });
        if let Some((url, mime)) = file.or(playlist) {
            asset(&mut record, url, mime, row["downloadEnabled"] == true);
        }
        records.push(record);
    }
    Ok(Document {
        records,
        next_url: None,
        raw_count,
        total: data["total"].as_u64().and_then(|n| usize::try_from(n).ok()),
    })
}
