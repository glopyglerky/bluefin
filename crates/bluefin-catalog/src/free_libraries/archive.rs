//! Internet Archive discovery and exact, complete multi-file work resolution.
use super::catalog_media as media;
use super::*;
use sha2_010::{Digest, Sha256};
pub(super) fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && !value.contains("..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}
pub(super) fn identity(value: &str) -> Option<(&str, Option<&str>)> {
    let value = value.strip_prefix("archive-")?;
    let (id, file) = value
        .split_once(':')
        .map_or((value, None), |(id, file)| (id, Some(file)));
    if !identifier(id)
        || file.is_some_and(|v| {
            v.len() != 64
                || !v
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
    {
        return None;
    }
    Some((id, file))
}
fn hash(value: &str) -> String {
    Sha256::digest(value.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn metadata_record(row: &Value) -> Option<Record> {
    let id = row["identifier"].as_str().filter(|id| identifier(id))?;
    if row["access-restricted-item"] == true
        || row["access-restricted-item"] == "true"
        || row["is_dark"] == true
    {
        return None;
    }
    let title = media::text(&row["title"], 1024);
    if title.is_empty() {
        return None;
    }
    let kind = match row["mediatype"].as_str()? {
        "movies" => "movie",
        "audio" => "audiobook",
        "texts" => "book",
        _ => return None,
    };
    let source = format!("https://archive.org/details/{id}");
    let license_url = row["licenseurl"].as_str().or_else(|| {
        row["licenseurl"]
            .as_array()
            .and_then(|a| a.iter().find_map(Value::as_str))
    })?;
    let grant = media::license(license_url);
    let has_grant = grant.is_some();
    let (license, countries) = grant.unwrap_or_else(|| {
        (
            License {
                name: "Publisher license; consult the original work".into(),
                label: "Original publisher access".into(),
                url: source.clone(),
            },
            vec![],
        )
    });
    let creator = media::text(&row["creator"], 2048);
    Some(Record {
        item: Item {
            source_id: "internet-archive".into(),
            id: format!("archive-{id}"),
            title,
            kind: kind.into(),
            creator: if creator.is_empty() {
                "Internet Archive contributor".into()
            } else {
                creator
            },
            description: media::text(&row["description"], 4096),
            duration_seconds: None,
            artwork: None,
            source_url: source.clone(),
            license,
            attribution: format!(
                "Internet Archive item {id}. Publisher-supplied item license; retain creator credits and the original source. {source}"
            ),
            allowed_countries: countries,
            permitted_actions: if has_grant {
                vec!["browse".into(), "openSource".into()]
            } else {
                vec!["openSource".into()]
            },
            has_children: has_grant,
        },
        stream_url: None,
        mime_type: None,
        parent_id: None,
    })
}
pub(super) fn records(body: &Value) -> Result<Vec<Record>> {
    if let Some(rows) = body["response"]["docs"].as_array() {
        if rows.len() > PAGE_SIZE {
            return Err("The Archive returned an oversized catalog page");
        }
        return Ok(rows.iter().filter_map(metadata_record).collect());
    }
    let row = &body["metadata"];
    let parent = metadata_record(row).ok_or("This Archive work has no supported public license")?;
    if !parent.item.has_children {
        return Ok(vec![parent]);
    }
    let id = row["identifier"]
        .as_str()
        .ok_or("The Archive item identity is missing")?;
    let server = body["server"]
        .as_str()
        .filter(|h| {
            h.ends_with(".archive.org")
                && h.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        })
        .ok_or("The Archive file server is unavailable")?;
    let dir = body["dir"]
        .as_str()
        .filter(|v| {
            v.starts_with('/')
                && v.ends_with(&format!("/items/{id}"))
                && !v.contains("..")
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'))
        })
        .ok_or("The Archive file directory changed")?;
    let rows = body["files"]
        .as_array()
        .filter(|a| a.len() <= 2000)
        .ok_or("The Archive work has too many files")?;
    let mut records = vec![parent.clone()];
    let mut seen = BTreeSet::new();
    for file in rows {
        if file["private"] == true || file["private"] == "true" {
            continue;
        }
        let Some(name) = file["name"].as_str().filter(|s| {
            !s.is_empty()
                && s.len() <= 512
                && !s.contains("..")
                && !s.chars().any(|c| c.is_control() || matches!(c, '/' | '\\'))
        }) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let (kind, mime) = if lower.ends_with(".mp3") {
            ("audio", "audio/mpeg")
        } else if lower.ends_with(".mp4") {
            ("movie", "video/mp4")
        } else if lower.ends_with(".pdf") {
            ("book", "application/pdf")
        } else if lower.ends_with(".txt") && !lower.ends_with("_files.txt") {
            ("book", "text/plain")
        } else {
            continue;
        };
        if (parent.item.kind == "movie" && kind != "movie")
            || (parent.item.kind == "audiobook" && kind != "audio")
            || (parent.item.kind == "book" && kind != "book")
        {
            continue;
        }
        let mut url = Url::parse(&format!("https://{server}{dir}/"))
            .map_err(|_| "Invalid Archive file origin")?;
        url.path_segments_mut()
            .map_err(|_| "Invalid Archive file directory")?
            .pop_if_empty()
            .push(name);
        media::public_url(url.as_str()).ok_or("The Archive file URL is not public")?;
        let original = file["original"].as_str().unwrap_or(name);
        if !seen.insert(format!("{original}|{mime}")) {
            continue;
        }
        let asset_id = format!("archive-{id}:{}", hash(name));
        let mut item = parent.item.clone();
        item.id = asset_id;
        item.kind = kind.into();
        item.has_children = false;
        item.title = required_text(&file["title"], 1024).unwrap_or_else(|| name.into());
        item.permitted_actions = vec![
            if kind == "book" {
                "read".into()
            } else {
                "play".into()
            },
            "download".into(),
            "openSource".into(),
        ];
        item.attribution = format!(
            "{} — {}. {}. File: {name}. {}",
            parent.item.title,
            parent.item.creator,
            parent.item.license.name,
            parent.item.source_url
        );
        records.push(Record {
            item,
            stream_url: Some(url.to_string()),
            mime_type: Some(mime.into()),
            parent_id: Some(parent.item.id.clone()),
        });
    }
    Ok(records)
}
pub(super) fn url(request: &Request) -> Result<Url> {
    if let Some(value) = request
        .parent_item_id
        .as_deref()
        .or(request.item_id.as_deref())
    {
        let (id, _) = identity(value).ok_or("Choose an exact Archive work or file")?;
        return Url::parse(&format!("https://archive.org/metadata/{id}"))
            .map_err(|_| "Invalid Archive item");
    }
    let mut url = Url::parse("https://archive.org/advancedsearch.php")
        .map_err(|_| "Invalid Archive provider")?;
    let mut query="mediatype:(movies OR audio OR texts) AND licenseurl:(http*creativecommons.org*) AND NOT access-restricted-item:true".to_string();
    if let Some(q) = &request.query {
        let q = media::literal(q);
        query.push_str(&format!(" AND (title:\"{q}\" OR creator:\"{q}\")"));
    }
    url.query_pairs_mut()
        .append_pair("q", &query)
        .append_pair("rows", &PAGE_SIZE.to_string())
        .append_pair("page", &(request.offset()? / PAGE_SIZE + 1).to_string())
        .append_pair("output", "json");
    for field in [
        "identifier",
        "title",
        "creator",
        "description",
        "licenseurl",
        "mediatype",
        "access-restricted-item",
    ] {
        url.query_pairs_mut().append_pair("fl[]", field);
    }
    Ok(url)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn complete_work_preserves_every_file_and_excludes_private_assets() {
        let body = json!({"metadata":{"identifier":"test-book","title":"Book","creator":"Writer","mediatype":"audio","licenseurl":"https://creativecommons.org/licenses/by/4.0/"},"server":"ia800001.us.archive.org","dir":"/1/items/test-book","files":[{"name":"01.mp3"},{"name":"02.mp3"},{"name":"private.mp3","private":"true"}]});
        let r = records(&body).unwrap();
        assert_eq!(r.len(), 3);
        assert!(r[0].item.has_children);
        assert_eq!(r[1].parent_id.as_deref(), Some("archive-test-book"));
        assert_ne!(r[1].item.id, r[2].item.id);
        assert!(identity(&r[1].item.id).is_some());
        let mut other = body;
        other["metadata"]["access-restricted-item"] = json!(true);
        assert!(records(&other).is_err());
    }
}
