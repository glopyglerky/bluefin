//! Wikimedia Commons files with per-item rights and publisher media derivatives.
use super::catalog_media as media;
use super::*;
pub(super) const PAGE_SIZE: usize = 5;
fn value(info: &Value, key: &str) -> String {
    media::text(&info["extmetadata"][key]["value"], 4096)
}
pub(super) fn records(body: &Value) -> Result<Vec<Record>> {
    let Some(rows) = body["query"]["pages"].as_array() else {
        if body["batchcomplete"] == true {
            return Ok(vec![]);
        }
        return Err("Commons returned an invalid file page");
    };
    if rows.len() > PAGE_SIZE {
        return Err("Commons returned an oversized file page");
    }
    Ok(rows.iter().filter_map(record).collect())
}
fn record(row: &Value) -> Option<Record> {
    let id = scalar_id(&row["pageid"])?;
    if row["ns"] != 6 || row.get("missing").is_some() {
        return None;
    }
    let info = row["videoinfo"]
        .as_array()
        .or_else(|| row["imageinfo"].as_array())?
        .first()?;
    let source = media::hosted_url(
        info["descriptionurl"].as_str()?,
        &["commons.wikimedia.org"],
        "/wiki/",
    )?;
    let original = media::hosted_url(
        info["url"].as_str()?,
        &["upload.wikimedia.org"],
        "/wikipedia/commons/",
    )?;
    let mime = info["mime"].as_str()?;
    let kind = if mime.starts_with("video/") || original.to_lowercase().ends_with(".ogv") {
        "movie"
    } else if mime.starts_with("audio/") || mime == "application/ogg" {
        "audio"
    } else if mime == "application/pdf" || mime.starts_with("text/") {
        "book"
    } else if mime.starts_with("image/") {
        "image"
    } else {
        return None;
    };
    let title = value(info, "ObjectName");
    let title = if title.is_empty() {
        row["title"].as_str()?.trim_start_matches("File:").into()
    } else {
        title
    };
    let creator = value(info, "Artist");
    let mut grant = media::license(&value(info, "LicenseUrl"));
    if grant.is_none()
        && value(info, "License") == "pd"
        && value(info, "Copyrighted").eq_ignore_ascii_case("false")
    {
        grant = Some((
            License {
                name: "Public domain in the United States".into(),
                label: "United States public domain".into(),
                url: source.clone(),
            },
            vec!["US".into()],
        ));
    }
    if !value(info, "Restrictions").is_empty()
        || (creator.is_empty()
            && grant
                .as_ref()
                .is_some_and(|(l, _)| l.name.starts_with("CC BY")))
    {
        grant = None;
    }
    let cleared = grant.is_some();
    let (license, countries) = grant.unwrap_or_else(|| {
        (
            License {
                name: "Consult the file's license and restrictions".into(),
                label: "Original publisher access".into(),
                url: source.clone(),
            },
            vec![],
        )
    });
    let creator = if creator.is_empty() {
        "Wikimedia Commons contributor".into()
    } else {
        creator
    };
    let attribution = format!(
        "{title} — {creator}. {}. Credit: {}. Original file and rights: {source}",
        license.name,
        value(info, "Credit")
    );
    let artwork = if cleared {
        info["thumburl"]
            .as_str()
            .and_then(|v| {
                media::hosted_url(
                    v,
                    &["thumb.wikimedia.org", "upload.wikimedia.org"],
                    "/wikipedia/commons/",
                )
            })
            .map(|url| Artwork {
                url,
                creator: creator.clone(),
                license_name: license.name.clone(),
                license_url: license.url.clone(),
                attribution: format!("Publisher-generated preview of {title}. {attribution}"),
                source_url: source.clone(),
            })
    } else {
        None
    };
    let mut record = Record {
        item: Item {
            source_id: "commons".into(),
            id: format!("commons-{id}"),
            title,
            kind: kind.into(),
            creator,
            description: value(info, "ImageDescription"),
            duration_seconds: None,
            artwork,
            source_url: source,
            license,
            attribution,
            allowed_countries: countries,
            permitted_actions: vec!["openSource".into()],
            has_children: false,
        },
        stream_url: None,
        mime_type: None,
        parent_id: None,
    };
    if cleared {
        let derivative = info["derivatives"]
            .as_array()
            .filter(|r| r.len() <= 40)
            .and_then(|rows| {
                rows.iter().find_map(|r| {
                    let t = r["type"].as_str()?.split(';').next()?.trim();
                    if !matches!(
                        t,
                        "video/mp4" | "video/quicktime" | "audio/mpeg" | "audio/mp4"
                    ) {
                        return None;
                    }
                    Some((
                        media::hosted_url(
                            r["src"].as_str()?,
                            &["upload.wikimedia.org"],
                            "/wikipedia/commons/",
                        )?,
                        t.to_string(),
                    ))
                })
            });
        let (url, mime) = derivative.unwrap_or((original, mime.into()));
        if matches!(
            mime.as_str(),
            "video/mp4" | "video/quicktime" | "audio/mpeg" | "audio/mp4"
        ) {
            record.item.permitted_actions.push("play".into());
        }
        if matches!(mime.as_str(), "text/plain" | "application/pdf") {
            record.item.permitted_actions.push("read".into());
        }
        record.item.permitted_actions.push("download".into());
        record.stream_url = Some(url);
        record.mime_type = Some(mime);
    }
    Some(record)
}
pub(super) fn url(request: &Request) -> Result<Url> {
    let mut url = Url::parse("https://commons.wikimedia.org/w/api.php")
        .map_err(|_| "Invalid Commons source")?;
    url.query_pairs_mut().append_pair("action","query").append_pair("format","json").append_pair("formatversion","2")
  .append_pair("prop","videoinfo").append_pair("viprop","url|mime|extmetadata|derivatives").append_pair("viurlwidth","480")
  .append_pair("viextmetadatafilter","ObjectName|Artist|Credit|ImageDescription|License|LicenseUrl|LicenseShortName|Copyrighted|Restrictions");
    if request.operation == Operation::Plan {
        let id = request
            .item_id
            .as_deref()
            .and_then(|s| s.strip_prefix("commons-"))
            .and_then(number)
            .ok_or("Choose an exact Commons file")?;
        url.query_pairs_mut()
            .append_pair("pageids", &id.to_string());
    } else {
        let search = request
            .query
            .as_deref()
            .unwrap_or("filetype:video|audio|bitmap|drawing|office");
        url.query_pairs_mut()
            .append_pair("generator", "search")
            .append_pair("gsrnamespace", "6")
            .append_pair("gsrlimit", &PAGE_SIZE.to_string())
            .append_pair("gsroffset", &request.offset()?.to_string())
            .append_pair("gsrsearch", search);
    }
    Ok(url)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn unknown_rights_are_handoffs_and_cc_images_remain_images() {
        let mut body = json!({"query":{"pages":[{"pageid":42,"ns":6,"title":"File:Example.jpg","videoinfo":[{"descriptionurl":"https://commons.wikimedia.org/wiki/File:Example.jpg","url":"https://upload.wikimedia.org/wikipedia/commons/a/ab/Example.jpg","mime":"image/jpeg","extmetadata":{"Artist":{"value":"Creator"},"LicenseUrl":{"value":"https://creativecommons.org/licenses/by/4.0/"}}}]}]}});
        let r = records(&body).unwrap();
        assert_eq!(r[0].item.kind, "image");
        assert!(r[0].item.permitted_actions.contains(&"download".into()));
        assert!(!r[0].item.permitted_actions.contains(&"play".into()));
        body["query"]["pages"][0]["videoinfo"][0]["extmetadata"]["LicenseUrl"]["value"] =
            json!("https://example.invalid/license");
        let r = records(&body).unwrap();
        assert_eq!(r[0].item.permitted_actions, vec!["openSource"]);
        assert!(r[0].stream_url.is_none());
    }
}
