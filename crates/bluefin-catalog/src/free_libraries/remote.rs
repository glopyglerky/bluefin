//! Pure request and response boundary shared by native, browser and TV transports.
use super::{self as catalog, Operation, PAGE_SIZE, Record, Request, Result};
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use serde_json::Value;
use url::Url;
pub fn remote_response(request: &Request, body: &Value) -> Result<Value> {
    let source = request.source()?;
    if source == "incompetech" {
        return catalog::incompetech::response(request, body);
    }
    if source == "dvids" {
        return catalog::dvids::response(request, body);
    }
    let records = match source {
        "ccmixter" => catalog::ccmixter_records(body)?,
        "librivox" => catalog::librivox_records(body)?,
        "gutenberg" => catalog::gutenberg::records(body)?,
        "blender" => catalog::blender::records(body)?,
        "loc" => catalog::loc::records(body)?,
        "commons" => catalog::commons::records(body)?,
        "internet-archive" => catalog::archive::records(body)?,
        "radio-browser" => catalog::radio::records(body)?,
        _ => return Err("This source has no additional catalog pages"),
    };
    // Exact reads must not accept another provider item as a substitute.
    if let Some(expected) = requested_book(request)
        && (body["books"].as_array().is_none_or(|rows| rows.len() != 1)
            || !records
                .iter()
                .any(|row| row.item.id == format!("book-{expected}") && row.item.has_children))
    {
        return Err("The audiobook catalog returned a different or incomplete book");
    }
    let response = match request.operation {
        Operation::Browse if request.parent_item_id.is_some() => {
            serde_json::to_value(catalog::local_page(request, &records)?)
        }
        Operation::Browse => {
            let count = if source == "commons" {
                Some(body["query"]["pages"].as_array().map_or(0, Vec::len))
            } else if source == "internet-archive" {
                body["response"]["docs"].as_array().map(Vec::len)
            } else if source == "blender" {
                body["data"].as_array().map(Vec::len)
            } else if matches!(source, "gutenberg" | "loc") {
                body["results"].as_array().map(Vec::len)
            } else if source == "librivox" {
                body["books"].as_array().map(Vec::len)
            } else {
                body.as_array().map(Vec::len)
            }
            .ok_or("Invalid free library page")?;
            serde_json::to_value(catalog::remote_page(request, &records, count)?)
        }
        Operation::Plan => {
            let id = request
                .item_id
                .as_deref()
                .ok_or("Choose a free library item")?;
            let record = selected_record(&records, source, id)?;
            serde_json::to_value(catalog::playback_plan(request, record)?)
        }
        Operation::Sources => return Err("Invalid remote source operation"),
    };
    response.map_err(|_| "Free library media could not be encoded")
}
pub(crate) fn selected_record<'a>(
    records: &'a [Record],
    source: &str,
    id: &str,
) -> Result<&'a Record> {
    records
        .iter()
        .find(|row| row.item.source_id == source && row.item.id == id)
        .ok_or("The selected free library item is no longer available")
}
fn requested_book(request: &Request) -> Option<u64> {
    request
        .parent_item_id
        .as_deref()
        .and_then(catalog::book_number)
        .or_else(|| {
            request.item_id.as_deref().and_then(|id| {
                catalog::book_number(id)
                    .or_else(|| catalog::chapter_identity(id).map(|(book, _)| book))
            })
        })
}
pub fn provider_url(request: &Request) -> Result<Url> {
    let source = request.source()?;
    if source == "commons" {
        return catalog::commons::url(request);
    }
    if source == "internet-archive" {
        return catalog::archive::url(request);
    }
    if source == "radio-browser" {
        return catalog::radio::url(request);
    }
    if source == "dvids" {
        return catalog::dvids::url(request);
    }
    if source == "gutenberg" {
        return catalog::gutenberg::url(request);
    }
    if source == "blender" {
        return catalog::blender::url(request);
    }
    if source == "loc" {
        return catalog::loc::url(request);
    }
    if source == "incompetech" {
        return Url::parse("https://incompetech.com/music/royalty-free/pieces.json")
            .map_err(|_| "Invalid music catalog provider");
    }
    let mut url = match source {
        "ccmixter" => Url::parse("https://ccmixter.org/api/query"),
        "librivox" => Url::parse("https://librivox.org/api/feed/audiobooks/"),
        _ => return Err("This source has no additional catalog pages"),
    }
    .map_err(|_| "Invalid free library provider")?;
    match source {
        "ccmixter" => {
            // Direct media is currently hotlink-protected. Only catalog reads are
            // issued; users open the source's own page to listen or download.
            if request.operation != Operation::Browse || request.parent_item_id.is_some() {
                return Err("Listen or download on the original ccMixter page");
            }
            url.query_pairs_mut()
                .append_pair("f", "json")
                .append_pair("lic", "by")
                .append_pair("tags", "remix")
                .append_pair("limit", &PAGE_SIZE.to_string())
                .append_pair("offset", &request.offset()?.to_string());
            if let Some(query) = &request.query {
                url.query_pairs_mut().append_pair("search", query);
            }
        }
        "librivox" => {
            url.query_pairs_mut()
                .append_pair("format", "json")
                .append_pair("extended", "1")
                .append_pair("coverart", "1");
            if let Some(book) = requested_book(request) {
                url.query_pairs_mut()
                    .append_pair("id", &book.to_string())
                    .append_pair("limit", "1");
            } else {
                if request.operation != Operation::Browse {
                    return Err("Choose an exact audiobook chapter");
                }
                url.query_pairs_mut()
                    .append_pair("limit", &PAGE_SIZE.to_string())
                    .append_pair("offset", &request.offset()?.to_string());
                if let Some(query) = &request.query {
                    url.query_pairs_mut()
                        .append_pair("title", &literal_search(query));
                }
            }
        }
        _ => unreachable!(),
    }
    Ok(url)
}
fn literal_search(query: &str) -> String {
    let mut value = String::new();
    for ch in query.chars() {
        if matches!(
            ch,
            '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' | '\\' | '|'
        ) {
            value.push('\\');
        }
        value.push(ch);
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn portable_transport_keeps_provider_hosts_and_literal_search_fixed() {
        let request=Request::parse(&json!({"operation":"freeLibraryBrowse","sourceId":"librivox","country":"US","enabled":true,"freeLibrariesEnabled":true,"query":"Pride.* & token=x"})).unwrap();
        let url = provider_url(&request).unwrap();
        assert_eq!(url.host_str(), Some("librivox.org"));
        assert_eq!(
            url.query_pairs().find(|(key, _)| key == "title").unwrap().1,
            "Pride\\.\\* & token=x"
        );
        assert!(!url.query_pairs().any(|(key, _)| key == "token"));
    }
    #[test]
    fn portable_response_rejects_a_book_substituted_for_the_requested_identity() {
        let request=Request::parse(&json!({"operation":"freeLibraryPlan","sourceId":"librivox","country":"US","enabled":true,"freeLibrariesEnabled":true,"itemId":"book-999-section-124135"})).unwrap();
        let body: Value = serde_json::from_str(include_str!("data/librivox.json")).unwrap();
        assert!(remote_response(&request, &body).is_err());
    }
}
