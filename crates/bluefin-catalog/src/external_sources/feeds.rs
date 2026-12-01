//! Bounded RSS, Atom and OPDS parsing. External entities and DTDs are never accepted.
use super::*;
use alloc::collections::BTreeMap;
fn error(value: &'static str) -> &'static str {
    value
}
use quick_xml::{Reader, XmlVersion, events::Event};

#[derive(Default)]
struct Node {
    name: String,
    attributes: BTreeMap<String, String>,
    text: String,
    children: Vec<Node>,
}
impl Node {
    fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|n| n.name == name)
    }
    fn value(&self, name: &str) -> String {
        self.child(name)
            .map(|n| clean(&n.text, 4096))
            .unwrap_or_default()
    }
    fn attr(&self, name: &str) -> &str {
        self.attributes.get(name).map(String::as_str).unwrap_or("")
    }
}
fn local_name(name: &str) -> String {
    name.rsplit(':').next().unwrap_or("").to_ascii_lowercase()
}
fn document(body: &str) -> Result<Node> {
    // Entity references split text events. Trimming each event would turn
    // "Science &amp; space" into "Science&space"; trim the assembled value instead.
    let mut reader = Reader::from_str(body);
    let mut xml_version = XmlVersion::Implicit1_0;
    let mut stack = vec![Node::default()];
    let mut count = 0usize;
    loop {
        let event = reader
            .read_event()
            .map_err(|_| error("Invalid RSS or OPDS document"))?;
        let empty = matches!(&event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                count += 1;
                if count > 100_000 || stack.len() > 32 {
                    return Err(error("Feed structure is too large"));
                }
                let mut node = Node {
                    name: local_name(e.name().as_ref()),
                    ..Node::default()
                };
                for attr in e.attributes() {
                    let attr = attr.map_err(|_| error("Invalid feed attribute"))?;
                    let value = attr
                        .normalized_value(xml_version)
                        .map_err(|_| error("Invalid feed text"))?;
                    if value.len() > 8192 {
                        return Err(error("Feed attribute is too large"));
                    }
                    node.attributes
                        .insert(local_name(attr.key.as_ref()), value.into_owned());
                }
                if empty {
                    stack
                        .last_mut()
                        .ok_or_else(|| error("Invalid feed"))?
                        .children
                        .push(node);
                } else {
                    stack.push(node);
                }
            }
            Event::End(_) => {
                if stack.len() < 2 {
                    return Err(error("Unbalanced feed"));
                }
                let node = stack.pop().ok_or_else(|| error("Invalid feed"))?;
                stack
                    .last_mut()
                    .ok_or_else(|| error("Invalid feed"))?
                    .children
                    .push(node);
            }
            Event::Text(text) => {
                let decoded = text.xml_content(xml_version);
                let decoded = quick_xml::escape::unescape(&decoded)
                    .map_err(|_| error("Invalid feed entity"))?;
                let node = stack.last_mut().ok_or_else(|| error("Invalid feed"))?;
                if node.text.len() + decoded.len() > 16384 {
                    return Err(error("Feed text is too large"));
                }
                node.text.push_str(&decoded);
            }
            Event::CData(text) => {
                let decoded = text.xml_content(xml_version);
                let node = stack.last_mut().ok_or_else(|| error("Invalid feed"))?;
                if node.text.len() + decoded.len() > 16384 {
                    return Err(error("Feed text is too large"));
                }
                node.text.push_str(&decoded);
            }
            Event::GeneralRef(reference) => {
                let name: &str = reference.as_ref();
                let character = match name {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    value if value.starts_with("#x") => u32::from_str_radix(&value[2..], 16)
                        .ok()
                        .and_then(char::from_u32),
                    value if value.starts_with('#') => {
                        value[1..].parse::<u32>().ok().and_then(char::from_u32)
                    }
                    _ => None,
                }
                .ok_or_else(|| error("Unsupported feed entity"))?;
                let node = stack.last_mut().ok_or_else(|| error("Invalid feed"))?;
                if node.text.len() + character.len_utf8() > 16384 {
                    return Err(error("Feed text is too large"));
                }
                node.text.push(character);
            }
            Event::Decl(declaration) => {
                if count != 0 || xml_version != XmlVersion::Implicit1_0 {
                    return Err(error("Invalid feed XML declaration"));
                }
                xml_version = match declaration
                    .version()
                    .map_err(|_| error("Invalid feed XML declaration"))?
                    .as_ref()
                {
                    "1.0" => XmlVersion::Explicit1_0,
                    "1.1" => XmlVersion::Explicit1_1,
                    _ => return Err(error("Unsupported feed XML version")),
                };
            }
            Event::DocType(_) => {
                return Err(error(
                    "Feed document types and external entities are not supported",
                ));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err(error("Incomplete feed"));
    }
    stack.pop().ok_or_else(|| error("Empty feed"))
}

fn link_url(base: &Url, node: &Node) -> Option<String> {
    let raw = if !node.attr("href").is_empty() {
        node.attr("href")
    } else if !node.attr("url").is_empty() {
        node.attr("url")
    } else {
        &node.text
    };
    resolved(base, raw)
}
fn open_access(rel: &str) -> bool {
    matches!(
        rel,
        "http://opds-spec.org/acquisition/open-access"
            | "https://opds-spec.org/acquisition/open-access"
    )
}
fn catalog_mime(mime: &str) -> bool {
    mime.contains("opds") || mime.starts_with("application/atom+xml")
}
fn art(request: &Request, url: String, page: &str) -> Artwork {
    Artwork {
        url,
        creator: request.source.title.clone(),
        license_name: "Publisher-provided artwork".into(),
        license_url: page.into(),
        attribution: format!("Artwork supplied by {}", request.source.title),
        source_url: page.into(),
    }
}
pub(super) fn parse(request: &Request, body: &str) -> Result<Document> {
    if body.trim_start().starts_with('{') {
        return json_feed(request, body);
    }
    let doc = document(body)?;
    let root = doc.children.first().ok_or("The feed is empty")?;
    let channel = if root.name == "rss" {
        root.child("channel").ok_or("The RSS channel is missing")?
    } else if root.name == "feed" {
        root
    } else {
        return Err("Use an RSS, Atom or OPDS feed");
    };
    let base = &request.page_url;
    let next_url = channel
        .children
        .iter()
        .find(|n| n.name == "link" && n.attr("rel") == "next")
        .and_then(|n| link_url(base, n));
    let channel_art = channel.child("image").and_then(|n| {
        if n.attr("href").is_empty() {
            resolved(base, &n.value("url"))
        } else {
            resolved(base, n.attr("href"))
        }
    });
    let entries: Vec<_> = channel
        .children
        .iter()
        .filter(|n| n.name == "item" || n.name == "entry")
        .collect();
    if entries.len() > 500 {
        return Err("Use a feed with at most 500 entries per page");
    }
    let mut records = Vec::new();
    for entry in &entries {
        let title = entry.value("title");
        if title.is_empty() {
            continue;
        }
        let page = entry
            .children
            .iter()
            .find(|n| {
                n.name == "link" && (n.attr("rel").is_empty() || n.attr("rel") == "alternate")
            })
            .and_then(|n| link_url(base, n))
            .unwrap_or_else(|| request.descriptor.url.clone());
        let identity = entry.value("guid");
        let identity = if identity.is_empty() {
            entry.value("id")
        } else {
            identity
        };
        let identity = if identity.is_empty() {
            format!("{page}\n{title}")
        } else {
            identity
        };
        let mut record = base_record(
            request,
            &identity,
            &title,
            &page,
            if request.descriptor.kind == "opds" {
                "book"
            } else {
                "audio"
            },
        );
        let author = entry
            .child("author")
            .map(|n| {
                let v = n.value("name");
                if v.is_empty() {
                    clean(&n.text, 1024)
                } else {
                    v
                }
            })
            .unwrap_or_default();
        let creator = entry.value("creator");
        if !creator.is_empty() {
            record.item.creator = creator;
        } else if !author.is_empty() {
            record.item.creator = author;
        }
        record.item.description = entry.value("description");
        if record.item.description.is_empty() {
            record.item.description = entry.value("summary");
        }
        if record.item.description.is_empty() {
            record.item.description = entry.value("content");
        }
        record.item.attribution = format!("{} · {}", record.item.creator, request.source.title);
        if let Some(image) = entry
            .children
            .iter()
            .find_map(|n| {
                if n.name == "image"
                    || n.name == "link"
                        && matches!(
                            n.attr("rel"),
                            "http://opds-spec.org/image"
                                | "http://opds-spec.org/image/thumbnail"
                                | "https://opds-spec.org/image"
                                | "https://opds-spec.org/image/thumbnail"
                        )
                {
                    link_url(base, n)
                } else {
                    None
                }
            })
            .or_else(|| channel_art.clone())
        {
            record.item.artwork = Some(art(request, image, &page));
        }
        let acquisition = entry.children.iter().find_map(|n| {
            let offered = (request.descriptor.kind == "rss" && n.name == "enclosure")
                || (n.name == "link"
                    && (open_access(n.attr("rel"))
                        || (request.descriptor.kind == "rss" && n.attr("rel") == "enclosure")));
            if !offered {
                return None;
            }
            let mime = n.attr("type");
            mime_kind(mime)?;
            Some((link_url(base, n)?, mime))
        });
        if let Some((url, mime)) = acquisition {
            asset(&mut record, url, mime, true);
        } else if request.descriptor.kind == "opds"
            && let Some(url) = entry
                .children
                .iter()
                .find(|n| {
                    n.name == "link"
                        && catalog_mime(n.attr("type"))
                        && (n.attr("rel").is_empty() || n.attr("rel") == "subsection")
                })
                .and_then(|n| link_url(base, n))
                .filter(|u| public_url(u).is_ok_and(|v| v.origin() == base.origin()))
        {
            record.item.id = digest("nav-", &format!("{}\n{url}", request.source.id), 16);
            record.item.source_url = url;
            record.item.has_children = true;
            record.item.permitted_actions.push("browse".into());
        }
        records.push(record);
    }
    Ok(Document {
        records,
        next_url,
        raw_count: entries.len(),
        total: None,
    })
}
fn names(value: &Value) -> String {
    let values: Vec<&Value> = match value {
        Value::Array(v) => v.iter().collect(),
        v => vec![v],
    };
    values
        .into_iter()
        .filter_map(|v| v.as_str().or_else(|| v["name"].as_str()))
        .map(|v| clean(v, 512))
        .collect::<Vec<_>>()
        .join(", ")
}
fn has_rel(value: &Value, expected: fn(&str) -> bool) -> bool {
    value.as_str().is_some_and(expected)
        || value
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v.as_str().is_some_and(expected)))
}
fn json_feed(request: &Request, body: &str) -> Result<Document> {
    let document: Value = serde_json::from_str(body).map_err(|_| "Invalid JSON feed")?;
    let opds = request.descriptor.kind == "opds";
    let entries = document[if opds { "publications" } else { "items" }].as_array();
    let navigation = if opds {
        document["navigation"].as_array()
    } else {
        None
    };
    if entries.is_none() && navigation.is_none() {
        return Err("This document has no feed entries");
    }
    if entries.map_or(0, Vec::len) + navigation.map_or(0, Vec::len) > 500 {
        return Err("Use a feed with at most 500 entries per page");
    }
    let base = &request.page_url;
    let next_url = document["links"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|n| has_rel(&n["rel"], |s| s == "next"))
        .and_then(|n| resolved(base, n["href"].as_str()?))
        .or_else(|| {
            document["next_url"]
                .as_str()
                .and_then(|s| resolved(base, s))
        });
    let mut records = Vec::new();
    for row in entries.into_iter().flatten() {
        let metadata = if opds { &row["metadata"] } else { row };
        let title = metadata["title"]
            .as_str()
            .map(|s| clean(s, 1024))
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let page = row["url"]
            .as_str()
            .and_then(|s| resolved(base, s))
            .or_else(|| {
                row["links"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|v| has_rel(&v["rel"], |s| s == "alternate"))
                    .and_then(|n| resolved(base, n["href"].as_str()?))
            })
            .unwrap_or_else(|| request.descriptor.url.clone());
        let raw_id = row["id"]
            .as_str()
            .or_else(|| metadata["identifier"].as_str())
            .unwrap_or(&page);
        let mut record = base_record(
            request,
            raw_id,
            &title,
            &page,
            if opds { "book" } else { "audio" },
        );
        let authors = if metadata["authors"].is_null() {
            &metadata["author"]
        } else {
            &metadata["authors"]
        };
        let creator = names(authors);
        if !creator.is_empty() {
            record.item.creator = creator;
        }
        record.item.description = clean(
            row["content_text"]
                .as_str()
                .or_else(|| metadata["description"].as_str())
                .unwrap_or(""),
            4096,
        );
        record.item.attribution = format!("{} · {}", record.item.creator, request.source.title);
        let artwork = row["image"]
            .as_str()
            .and_then(|s| resolved(base, s))
            .or_else(|| {
                row["images"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find_map(|n| resolved(base, n["href"].as_str()?))
            });
        if let Some(url) = artwork {
            record.item.artwork = Some(art(request, url, &page));
        }
        let selected = if opds {
            row["links"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|n| has_rel(&n["rel"], open_access))
                .find_map(|n| {
                    let mime = n["type"].as_str()?;
                    mime_kind(mime)?;
                    Some((resolved(base, n["href"].as_str()?)?, mime))
                })
        } else {
            row["attachments"]
                .as_array()
                .into_iter()
                .flatten()
                .find_map(|n| {
                    let mime = n["mime_type"].as_str()?;
                    mime_kind(mime)?;
                    Some((resolved(base, n["url"].as_str()?)?, mime))
                })
        };
        if let Some((url, mime)) = selected {
            asset(&mut record, url, mime, true);
        }
        records.push(record);
    }
    for row in navigation.into_iter().flatten() {
        let Some(url) = row["href"]
            .as_str()
            .and_then(|s| resolved(base, s))
            .filter(|s| public_url(s).is_ok_and(|u| u.origin() == base.origin()))
        else {
            continue;
        };
        let title = row["title"]
            .as_str()
            .map(|s| clean(s, 1024))
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let mut record = base_record(request, &url, &title, &url, "book");
        record.item.id = digest("nav-", &format!("{}\n{url}", request.source.id), 16);
        record.item.has_children = true;
        record.item.permitted_actions.push("browse".into());
        records.push(record);
    }
    let raw_count = records.len();
    Ok(Document {
        records,
        next_url,
        raw_count,
        total: None,
    })
}
