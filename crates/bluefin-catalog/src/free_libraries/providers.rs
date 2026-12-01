use super::*;

pub fn ccmixter_records(body: &Value) -> Result<Vec<Record>> {
    let rows = body
        .as_array()
        .ok_or("ccMixter returned an invalid catalog")?;
    if rows.len() > PAGE_SIZE {
        return Err("ccMixter returned too many tracks");
    }
    let mut ids = BTreeSet::new();
    Ok(rows
        .iter()
        .filter_map(ccmixter_record)
        .filter(|row| ids.insert(row.item.id.clone()))
        .collect())
}
fn ccmixter_record(row: &Value) -> Option<Record> {
    let id = scalar_id(&row["upload_id"])?;
    let username = row["user_name"].as_str()?;
    if username.is_empty()
        || username.len() > 80
        || !username
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    let title = required_text(&row["upload_name"], 256)?;
    let creator = required_text(&row["user_real_name"], 256)
        .or_else(|| required_text(&row["user_name"], 80))?;
    let license = cc_by_license(row["license_url"].as_str()?)?;
    let source = format!("https://ccmixter.org/files/{username}/{id}");
    if https_url(row["file_page_url"].as_str()?, &["ccmixter.org"], "/files/")? != source {
        return None;
    }
    let files = row["files"].as_array().filter(|rows| rows.len() <= 32)?;
    let selected = files.iter().find_map(|file| {
        if scalar_id(&file["file_upload"]).as_deref() != Some(id.as_str())
            || file["file_format_info"]["media-type"].as_str() != Some("audio")
            || file["file_format_info"]["mime_type"].as_str() != Some("audio/mpeg")
            || file["file_is_remote"].as_u64() != Some(0)
        {
            return None;
        }
        let stream = https_url(
            file["download_url"].as_str()?,
            &["ccmixter.org"],
            &format!("/content/{username}/"),
        )?;
        if !Url::parse(&stream)
            .ok()?
            .path()
            .to_ascii_lowercase()
            .ends_with(".mp3")
        {
            return None;
        }
        Some((file, stream))
    })?;
    let description = row["upload_description_plain"]
        .as_str()
        .map(|v| clean(v, 1_000))
        .unwrap_or_default();
    let attribution = format!(
        "{} — {}. {}. Original artist page: {}. Retain the artist's credits and source link.",
        title, creator, license.name, source
    );
    Some(Record {
        item: Item {
            source_id: "ccmixter".into(),
            id: format!("track-{id}"),
            title,
            kind: "audio".into(),
            creator,
            description,
            duration_seconds: selected.0["file_format_info"]["ps"]
                .as_str()
                .and_then(duration_clock),
            // Artist avatars and album images do not inherit the recording license.
            artwork: None,
            source_url: source,
            license,
            attribution,
            allowed_countries: vec![],
            permitted_actions: vec!["openSource".into()],
            has_children: false,
        },
        stream_url: Some(selected.1),
        mime_type: Some("audio/mpeg".into()),
        parent_id: None,
    })
}
fn cc_by_license(value: &str) -> Option<License> {
    let parsed = Url::parse(value).ok()?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str() != Some("creativecommons.org")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || value.contains('%')
        || value.contains('\\')
    {
        return None;
    }
    let path = parsed.path().trim_end_matches('/');
    let version = path.strip_prefix("/licenses/by/")?;
    if !matches!(version, "1.0" | "2.0" | "2.5" | "3.0" | "4.0") {
        return None;
    }
    Some(License {
        name: format!("CC BY {version}"),
        url: format!("https://creativecommons.org/licenses/by/{version}/"),
        label: "Creative Commons Attribution".into(),
    })
}
fn duration_clock(value: &str) -> Option<f64> {
    let parts = value.split(':').collect::<Vec<_>>();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut seconds = 0_u64;
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let number = part.parse::<u64>().ok()?;
        if index > 0 && number >= 60 {
            return None;
        }
        seconds = seconds.checked_mul(60)?.checked_add(number)?;
    }
    (seconds > 0 && seconds <= 86_400).then_some(seconds as f64)
}

pub fn librivox_records(body: &Value) -> Result<Vec<Record>> {
    let books = body["books"]
        .as_array()
        .ok_or("LibriVox returned an invalid catalog")?;
    if books.len() > PAGE_SIZE {
        return Err("LibriVox returned too many books");
    }
    let mut seen = BTreeSet::new();
    let mut output = Vec::new();
    for book in books {
        if let Some(rows) = librivox_book(book) {
            let identity = rows
                .first()
                .map(|row| row.item.id.clone())
                .unwrap_or_default();
            if seen.insert(identity) {
                output.extend(rows);
            }
        }
    }
    Ok(output)
}
fn librivox_book(book: &Value) -> Option<Vec<Record>> {
    let id = scalar_id(&book["id"])?;
    let book_id = format!("book-{id}");
    let title = required_text(&book["title"], 256)?;
    let source_url = https_url(book["url_librivox"].as_str()?, &["librivox.org"], "/")?;
    let archive = https_url(
        book["url_iarchive"].as_str()?,
        &["archive.org", "www.archive.org"],
        "/details/",
    )?;
    let archive_url = Url::parse(&archive).ok()?;
    let identifier = archive_url
        .path()
        .strip_prefix("/details/")?
        .trim_end_matches('/');
    if identifier.is_empty()
        || identifier.len() > 160
        || !identifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return None;
    }
    let sections = book["sections"]
        .as_array()
        .filter(|sections| !sections.is_empty() && sections.len() <= MAX_SECTIONS)?;
    let count = numeric(&book["num_sections"])? as usize;
    // A first track or a partial API response must never stand in for a whole book.
    if count != sections.len() {
        return None;
    }
    let authors = book["authors"]
        .as_array()
        .filter(|rows| !rows.is_empty() && rows.len() <= 32)?;
    let creator = authors
        .iter()
        .filter_map(|author| {
            let first = author["first_name"].as_str().unwrap_or("");
            let last = author["last_name"].as_str().unwrap_or("");
            let name = clean(&format!("{first} {last}"), 256);
            (!name.is_empty()).then_some(name)
        })
        .collect::<Vec<_>>()
        .join(", ");
    if creator.is_empty() {
        return None;
    }
    let license = License {
        name: "Public domain in the United States".into(),
        url: "https://librivox.org/pages/public-domain/".into(),
        label: "United States public domain".into(),
    };
    let artwork = book["coverart_thumbnail"]
        .as_str()
        .or_else(|| book["coverart_jpg"].as_str())
        .and_then(|value| {
            https_url(
                value,
                &["archive.org", "www.archive.org"],
                &format!("/download/{identifier}/"),
            )
        })
        .filter(|url| {
            [".jpg", ".jpeg", ".png"]
                .iter()
                .any(|suffix| url.to_ascii_lowercase().ends_with(suffix))
        })
        .map(|url| Artwork {
            url,
            creator: "LibriVox volunteers".into(),
            license_name: license.name.clone(),
            license_url: license.url.clone(),
            attribution: "LibriVox catalog cover; public domain in the United States.".into(),
            source_url: source_url.clone(),
        });
    let attribution = format!(
        "{title} by {creator}. Recording by LibriVox volunteers. Public domain in the United States. {source_url}"
    );
    let total_duration = numeric(&book["totaltimesecs"])
        .filter(|value| *value > 0 && *value <= 2_000_000)
        .map(|value| value as f64);
    let base = Item {
        source_id: "librivox".into(),
        id: book_id.clone(),
        title: title.clone(),
        kind: "audiobook".into(),
        creator: creator.clone(),
        description: format!(
            "{count} complete chapters supplied by LibriVox. Choose a chapter to listen. Availability is based on the United States public-domain collection."
        ),
        duration_seconds: total_duration,
        artwork,
        source_url: source_url.clone(),
        license,
        attribution,
        allowed_countries: vec!["US".into()],
        permitted_actions: vec!["openSource".into()],
        has_children: true,
    };
    let mut indexed = Vec::with_capacity(count);
    let mut section_ids = BTreeSet::new();
    let mut section_numbers = BTreeSet::new();
    for section in sections {
        let section_id = scalar_id(&section["id"])?;
        let position = numeric(&section["section_number"])?;
        if position == 0
            || position as usize > MAX_SECTIONS
            || !section_ids.insert(section_id.clone())
            || !section_numbers.insert(position)
        {
            return None;
        }
        let stream = https_url(
            section["listen_url"].as_str()?,
            &["archive.org", "www.archive.org"],
            &format!("/download/{identifier}/"),
        )?;
        if !stream.to_ascii_lowercase().ends_with(".mp3") {
            return None;
        }
        let readers = section["readers"]
            .as_array()
            .filter(|rows| rows.len() <= 32)?
            .iter()
            .filter_map(|reader| required_text(&reader["display_name"], 120))
            .collect::<Vec<_>>()
            .join(", ");
        let mut item = base.clone();
        item.id = format!("{book_id}-section-{section_id}");
        item.title =
            required_text(&section["title"], 256).unwrap_or_else(|| format!("Chapter {position}"));
        item.description = format!(
            "{} — {}. Chapter {} of {}. Read by {}.",
            title,
            creator,
            position,
            count,
            if readers.is_empty() {
                "LibriVox volunteers"
            } else {
                &readers
            }
        );
        item.duration_seconds = numeric(&section["playtime"])
            .filter(|value| *value > 0 && *value <= 86_400)
            .map(|value| value as f64);
        item.attribution = format!(
            "{} Read by {}.",
            base.attribution,
            if readers.is_empty() {
                "LibriVox volunteers"
            } else {
                &readers
            }
        );
        item.permitted_actions = actions(true);
        item.has_children = false;
        indexed.push((
            position,
            Record {
                item,
                stream_url: Some(stream),
                mime_type: Some("audio/mpeg".into()),
                parent_id: Some(book_id.clone()),
            },
        ));
    }
    indexed.sort_by_key(|(position, _)| *position);
    let mut output = vec![Record {
        item: base,
        stream_url: None,
        mime_type: None,
        parent_id: None,
    }];
    output.extend(indexed.into_iter().map(|(_, row)| row));
    Some(output)
}
fn numeric(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|v| v.parse::<u64>().ok()))
}
