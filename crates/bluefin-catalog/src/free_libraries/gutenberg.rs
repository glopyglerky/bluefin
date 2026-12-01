//! Project Gutenberg metadata through Gutendex; text from the sanctioned PG mirror.
use super::*;

pub(super) const PAGE_SIZE: usize = 32;

pub(super) fn records(body: &Value) -> Result<Vec<Record>> {
    let rows: Vec<&Value> = match body.get("results") {
        Some(rows) => rows
            .as_array()
            .filter(|rows| rows.len() <= PAGE_SIZE)
            .ok_or("The book catalog returned an invalid page")?
            .iter()
            .collect(),
        None if body.get("id").is_some() => vec![body],
        _ => return Err("The book catalog returned an invalid response"),
    };
    let mut ids = BTreeSet::new();
    Ok(rows
        .into_iter()
        .filter_map(record)
        .filter(|record| ids.insert(record.item.id.clone()))
        .collect())
}

fn record(row: &Value) -> Option<Record> {
    // Gutendex defines false as public domain in the USA; null is unknown.
    if row["copyright"] != false || row["media_type"] != "Text" {
        return None;
    }
    let id = scalar_id(&row["id"])?;
    let title = required_text(&row["title"], 1024)?;
    let authors = row["authors"]
        .as_array()
        .filter(|authors| authors.len() <= 100)?;
    let creator = authors
        .iter()
        .filter_map(|author| required_text(&author["name"], 256))
        .collect::<Vec<_>>()
        .join("; ");
    let creator = if creator.is_empty() {
        "Unknown author".into()
    } else {
        creator
    };
    let formats = row["formats"].as_object()?;
    let stream = [
        "text/plain; charset=utf-8",
        "text/plain; charset=us-ascii",
        "text/plain",
    ]
    .into_iter()
    .find_map(|mime| {
        formats
            .get(mime)
            .and_then(Value::as_str)
            .and_then(|url| mirror_text(url, &id))
    })?;
    let source = format!("https://www.gutenberg.org/ebooks/{id}");
    let subjects = row["subjects"]
        .as_array()
        .map(|subjects| {
            subjects
                .iter()
                .take(8)
                .filter_map(|value| required_text(value, 160))
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .unwrap_or_default();
    Some(Record {
        item: Item {
            source_id: "gutenberg".into(),
            id: format!("ebook-{id}"),
            title: title.clone(),
            kind: "book".into(),
            creator: creator.clone(),
            description: subjects,
            duration_seconds: None,
            // Covers may incorporate separately restricted material. The text metadata
            // and a generic book tile do not imply an independent artwork license.
            artwork: None,
            source_url: source.clone(),
            license: License {
                name: "Public domain in the United States".into(),
                url: "https://www.gutenberg.org/policy/permission.html".into(),
                label: "United States public domain".into(),
            },
            attribution: format!(
                "{title} — {creator}. Project Gutenberg eBook {id}. Catalog metadata supplied by Gutendex. The complete text retains its Project Gutenberg license and credits. {source}"
            ),
            allowed_countries: vec!["US".into()],
            permitted_actions: vec!["read".into(), "download".into(), "openSource".into()],
            has_children: false,
        },
        stream_url: Some(stream),
        mime_type: Some("text/plain".into()),
        parent_id: None,
    })
}

fn mirror_text(value: &str, id: &str) -> Option<String> {
    let canonical = https_url(value, &["www.gutenberg.org", "gutenberg.org"], "/")?;
    let url = Url::parse(&canonical).ok()?;
    let path = url.path();
    let generated = format!("/cache/epub/{id}/pg{id}.txt");
    if path == format!("/ebooks/{id}.txt.utf-8") || path == generated {
        return Some(format!("https://gutenberg.pglaf.org{generated}"));
    }
    let filename = path.strip_prefix(&format!("/files/{id}/"))?;
    if filename.is_empty()
        || !filename.ends_with(".txt")
        || !filename
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || !filename.starts_with(id)
        || filename.contains("..")
    {
        return None;
    }
    let directories = id
        .chars()
        .take(id.len().saturating_sub(1))
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join("/");
    let prefix = if directories.is_empty() {
        "0".into()
    } else {
        directories
    };
    Some(format!(
        "https://gutenberg.pglaf.org/{prefix}/{id}/{filename}"
    ))
}

pub(super) fn url(request: &Request) -> Result<Url> {
    let mut url = if request.operation == Operation::Plan {
        let id = request
            .item_id
            .as_deref()
            .and_then(|id| id.strip_prefix("ebook-"))
            .and_then(number)
            .ok_or("Choose an exact Project Gutenberg book")?;
        Url::parse(&format!("https://gutendex.com/books/{id}/"))
    } else {
        Url::parse("https://gutendex.com/books/")
    }
    .map_err(|_| "Invalid book catalog provider")?;
    if request.operation == Operation::Browse {
        url.query_pairs_mut()
            .append_pair("copyright", "false")
            .append_pair("mime_type", "text/plain");
        let page = request.offset()? / PAGE_SIZE + 1;
        if page > 1 {
            url.query_pairs_mut().append_pair("page", &page.to_string());
        }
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

    fn input(operation: &str) -> Value {
        json!({"operation":operation,"sourceId":"gutenberg","country":"US","enabled":true,"freeLibrariesEnabled":true})
    }
    fn book() -> Value {
        serde_json::from_str::<Value>(include_str!("data/gutenberg.json")).unwrap()["results"][0]
            .clone()
    }

    #[test]
    fn real_metadata_has_native_text_and_retained_credits() {
        let fixture: Value = serde_json::from_str(include_str!("data/gutenberg.json")).unwrap();
        let records = records(&fixture).unwrap();
        assert!(records.len() >= 20);
        let record = records.iter().find(|r| r.item.id == "ebook-1342").unwrap();
        assert_eq!(record.item.kind, "book");
        assert_eq!(record.mime_type.as_deref(), Some("text/plain"));
        assert_eq!(
            record.stream_url.as_deref(),
            Some("https://gutenberg.pglaf.org/cache/epub/1342/pg1342.txt")
        );
        assert_eq!(record.item.allowed_countries, vec!["US"]);
        assert!(record.item.permitted_actions.contains(&"read".into()));
        assert!(record.item.artwork.is_none());
    }

    #[test]
    fn unknown_copyright_wrong_type_and_cross_book_formats_are_excluded() {
        for copyright in [json!(true), Value::Null, json!("false")] {
            let mut row = book();
            row["copyright"] = copyright;
            assert!(records(&row).unwrap().is_empty());
        }
        let mut row = book();
        row["media_type"] = json!("Sound");
        assert!(records(&row).unwrap().is_empty());
        for url in [
            "https://www.gutenberg.org/ebooks/99.txt.utf-8",
            "https://example.invalid/cache/epub/1342/pg1342.txt",
            "https://www.gutenberg.org/ebooks/1342.txt.utf-8?token=x",
            "https://www.gutenberg.org/files/1342/1342/../../private.txt",
        ] {
            let mut row = book();
            row["formats"] = json!({"text/plain; charset=utf-8":url});
            assert!(records(&row).unwrap().is_empty(), "{url}");
        }
    }

    #[test]
    fn catalog_pages_use_the_provider_page_size_and_literal_search() {
        let mut value = input("freeLibraryBrowse");
        value["cursor"] = json!("remote:32");
        value["query"] = json!("Austen & copyright=true");
        let request = Request::parse(&value).unwrap();
        let url = url(&request).unwrap();
        assert_eq!(url.host_str(), Some("gutendex.com"));
        assert!(url.query_pairs().any(|(k, v)| k == "page" && v == "2"));
        assert!(
            url.query_pairs()
                .any(|(k, v)| k == "copyright" && v == "false")
        );
        assert!(
            url.query_pairs()
                .any(|(k, v)| k == "search" && v == "Austen & copyright=true")
        );
        value["cursor"] = json!("remote:20");
        assert!(Request::parse(&value).is_err());
    }

    #[test]
    fn read_resolves_exact_identity_and_honors_switches_and_country() {
        let mut value = input("freeLibraryPlan");
        value["itemId"] = json!("ebook-1342");
        value["action"] = json!("read");
        let request = Request::parse(&value).unwrap();
        let plan = local_response(&request).unwrap().unwrap();
        assert_eq!(plan["itemId"], "ebook-1342");
        assert_eq!(plan["mimeType"], "text/plain");
        assert_eq!(
            url(&request).unwrap().as_str(),
            "https://gutendex.com/books/1342/"
        );
        let mut other = book();
        other["id"] = json!(84);
        assert!(remote_response(&request, &other).is_err());
        for country in ["unselected", "GB"] {
            value["country"] = json!(country);
            assert!(Request::parse(&value).is_err());
        }
        value["country"] = json!("US");
        value["enabled"] = json!(false);
        assert!(Request::parse(&value).is_err());
    }

    #[test]
    fn full_catalog_continues_after_reviewed_first_page() {
        let request = Request::parse(&input("freeLibraryBrowse")).unwrap();
        let first = local_response(&request).unwrap().unwrap();
        assert_eq!(first["nextCursor"], "remote:0");
        assert!(first["items"].as_array().unwrap().len() >= 20);
        let mut value = input("freeLibraryBrowse");
        value["cursor"] = json!("remote:32");
        let request = Request::parse(&value).unwrap();
        assert!(local_response(&request).unwrap().is_none());
        let fixture: Value = serde_json::from_str(include_str!("data/gutenberg.json")).unwrap();
        let next = remote_response(&request, &fixture).unwrap();
        assert_eq!(next["nextCursor"], "remote:64");
    }
}
