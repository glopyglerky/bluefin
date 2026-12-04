//! Public guide identity, time windows and programme normalization.
use crate::{external_sources::clean, free_libraries::Result, public_live, public_live_directory};
use alloc::{borrow::ToOwned, format, string::String, vec::Vec};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use flate2::read::GzDecoder;
use quick_xml::{Reader, XmlVersion, events::Event};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufReader, Read},
};

pub(crate) type Schedule = BTreeMap<String, Vec<Programme>>;

#[derive(Clone, Serialize)]
pub(crate) struct Programme {
    pub title: String,
    pub start: String,
    pub end: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
}

pub fn validate(input: &Value) -> Result<Vec<String>> {
    let fields = input.as_object().ok_or("Invalid public guide request")?;
    if fields.keys().any(|k| {
        !matches!(
            k.as_str(),
            "operation" | "channelIds" | "clientPlatform" | "relayAllowlist"
        )
    }) || input["operation"] != "publicLiveGuide"
        || input
            .get("relayAllowlist")
            .is_some_and(|v| v.as_array().is_none_or(|a| !a.is_empty()))
    {
        return Err("Public guide does not take account or source fields");
    }
    let ids = input["channelIds"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 40)
        .ok_or("Choose one to forty public channels")?;
    ids.iter()
        .map(|v| {
            v.as_str()
                .filter(|s| public_live::channel(s).is_some() || public_live_directory::valid_id(s))
                .map(str::to_owned)
                .ok_or("Invalid public guide channel")
        })
        .collect::<Result<BTreeSet<_>>>()
        .map(|set| set.into_iter().collect())
}

fn relevant(start: DateTime<Utc>, end: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    end > start && end > now - Duration::minutes(30) && start < now + Duration::hours(12)
}
fn timestamp(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn english(field: &Value, limit: usize) -> String {
    field
        .as_array()
        .and_then(|a| a.iter().find(|v| v["language"] == "EN"))
        .and_then(|v| v["content"].as_str())
        .map(|v| clean(v, limit))
        .unwrap_or_default()
}

pub(crate) fn broadcaster(
    data: &Value,
    channel: &str,
    now: DateTime<Utc>,
) -> Result<Vec<Programme>> {
    let days = data
        .as_array()
        .filter(|a| a.len() <= 8)
        .ok_or("Invalid broadcaster guide")?;
    let mut programs = Vec::new();
    for day in days.iter().filter(|day| day["channel"]["name"] == channel) {
        let rows = day["programs"]
            .as_array()
            .filter(|a| a.len() <= 2000)
            .ok_or("Invalid broadcaster programmes")?;
        for row in rows {
            if row["status"] != "PUBLISHED" {
                continue;
            }
            let Some(start) = row["startDatetime"]
                .as_str()
                .and_then(|s| s.parse::<DateTime<Utc>>().ok())
            else {
                continue;
            };
            let Some(duration) = row["duration"]
                .as_f64()
                .filter(|s| s.is_finite() && *s > 0. && *s <= 86400.)
            else {
                continue;
            };
            let Some(end) =
                start.checked_add_signed(Duration::milliseconds((duration * 1000.).round() as i64))
            else {
                continue;
            };
            if !relevant(start, end, now) {
                continue;
            }
            let title = english(&row["titles"], 220);
            if !title.is_empty() {
                programs.push(Programme {
                    title,
                    start: timestamp(start),
                    end: timestamp(end),
                    description: english(&row["comments"], 650),
                });
            }
        }
    }
    sort_unique(&mut programs);
    Ok(programs)
}

fn xml_date(raw: &str) -> Option<DateTime<Utc>> {
    let (timestamp, offset) = raw.trim().split_once(' ').unwrap_or((raw.trim(), "+0000"));
    DateTime::parse_from_str(&format!("{timestamp} {}", offset.trim()), "%Y%m%d%H%M%S %z")
        .ok()
        .map(|t| t.to_utc())
}

fn sort_unique(programs: &mut Vec<Programme>) {
    programs.sort_by(|a, b| (&a.start, &a.end, &a.title).cmp(&(&b.start, &b.end, &b.title)));
    programs.dedup_by(|a, b| a.start == b.start && a.end == b.end && a.title == b.title);
}

/// Consume the compressed feed once, retaining only the rolling guide window.
pub(crate) fn xmltv(compressed: &[u8], now: DateTime<Utc>) -> Result<Schedule> {
    const LIMIT: u64 = 160 * 1024 * 1024;
    let mut reader =
        Reader::from_reader(BufReader::new(GzDecoder::new(compressed).take(LIMIT + 1)));
    let mut buffer = Vec::new();
    let mut rows = Schedule::new();
    let mut pending: Option<(String, Programme)> = None;
    let mut field = None;
    let mut english_fields = [false; 2];
    let mut depth = 0usize;
    let mut root_seen = false;
    let mut retained = 0usize;
    loop {
        let event = reader
            .read_event_into(&mut buffer)
            .map_err(|_| "Invalid XMLTV schedule")?;
        if reader.buffer_position() > LIMIT {
            return Err("Public guide exceeds its size limit");
        }
        match event {
            Event::Start(tag) => {
                depth += 1;
                if depth > 32 {
                    return Err("Invalid XMLTV nesting");
                }
                if depth == 1 {
                    if root_seen || tag.name().as_ref() != "tv" {
                        return Err("Invalid XMLTV document");
                    }
                    root_seen = true;
                }
                if depth == 2 && tag.name().as_ref() == "programme" {
                    english_fields = [false; 2];
                    let mut key = None;
                    let mut start = None;
                    let mut end = None;
                    for a in tag.attributes() {
                        let a = a.map_err(|_| "Invalid guide attribute")?;
                        let v = a
                            .normalized_value(XmlVersion::Implicit1_0)
                            .map_err(|_| "Invalid guide attributes")?;
                        match a.key.as_ref() {
                            "channel" if !v.is_empty() && v.len() <= 512 => {
                                key = Some(v.into_owned())
                            }
                            "start" => start = xml_date(&v),
                            "stop" => end = xml_date(&v),
                            _ => (),
                        }
                    }
                    if let (Some(k), Some(s), Some(e)) = (key, start, end) {
                        if relevant(s, e, now) {
                            pending = Some((
                                k,
                                Programme {
                                    start: timestamp(s),
                                    end: timestamp(e),
                                    title: String::new(),
                                    description: String::new(),
                                },
                            ));
                        }
                    }
                } else if depth == 3 {
                    if let Some((_, p)) = pending.as_mut() {
                        field = match tag.name().as_ref() {
                            "title" => Some(true),
                            "desc" => Some(false),
                            _ => None,
                        };
                        if let Some(title) = field {
                            let english = tag.attributes().flatten().any(|attr| {
                                attr.key.as_ref() == "lang"
                                    && attr.normalized_value(XmlVersion::Implicit1_0).is_ok_and(
                                        |lang| {
                                            lang.split('-')
                                                .next()
                                                .is_some_and(|s| s.eq_ignore_ascii_case("en"))
                                        },
                                    )
                            });
                            let selected = &mut english_fields[usize::from(!title)];
                            let value = if title {
                                &mut p.title
                            } else {
                                &mut p.description
                            };
                            if value.is_empty() || english && !*selected {
                                value.clear();
                                *selected = english;
                            } else {
                                field = None;
                            }
                        }
                    }
                }
            }
            Event::Text(t) => append(&mut pending, field, &t.xml_content(XmlVersion::Implicit1_0)),
            Event::CData(t) => append(&mut pending, field, &t.xml_content(XmlVersion::Implicit1_0)),
            Event::GeneralRef(r) if field.is_some() => {
                let e = quick_xml::escape::unescape(&format!("&{};", r.as_ref() as &str))
                    .map_err(|_| "Invalid XMLTV entity")?
                    .into_owned();
                append(&mut pending, field, &e);
            }
            Event::End(tag) => {
                if depth == 3 {
                    field = None;
                }
                if depth == 2 && tag.name().as_ref() == "programme" {
                    if let Some((k, mut p)) = pending.take() {
                        p.title = clean(&p.title, 220);
                        p.description = clean(&p.description, 650);
                        if !p.title.is_empty() {
                            retained += 1;
                            if retained > 100_000 {
                                return Err("Public guide has too many programmes");
                            }
                            rows.entry(k).or_default().push(p);
                        }
                    }
                }
                depth = depth.checked_sub(1).ok_or("Invalid XMLTV document")?;
            }
            Event::DocType(_) => return Err("Unsupported XMLTV document type"),
            Event::Eof => break,
            _ => (),
        }
        buffer.clear();
    }
    if depth != 0 || !root_seen {
        return Err("Incomplete XMLTV guide");
    }
    for programs in rows.values_mut() {
        sort_unique(programs)
    }
    Ok(rows)
}

fn append(p: &mut Option<(String, Programme)>, field: Option<bool>, text: &str) {
    if let (Some((_, p)), Some(title)) = (p, field) {
        let s = if title {
            &mut p.title
        } else {
            &mut p.description
        };
        if s.len() < 4000 {
            s.extend(text.chars().take(1000));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use serde_json::json;
    #[test]
    fn guide_rejects_untrusted_channels_and_fields() {
        let request = json!({"operation":"publicLiveGuide","channelIds":["public-live-ebs","public-live-ebs"]});
        assert_eq!(validate(&request).unwrap(), vec!["public-live-ebs"]);
        for id in ["", "https://example.org/feed", "local-antenna"] {
            let mut v = request.clone();
            v["channelIds"] = json!([id]);
            assert!(validate(&v).is_err());
        }
        let mut v = request;
        v["token"] = json!("other");
        assert!(validate(&v).is_err());
    }
    #[test]
    fn timezones_and_broadcaster_endpoints() {
        let now = "2026-12-04T12:00:00Z".parse::<DateTime<Utc>>().unwrap();
        assert_eq!(xml_date("20261204050000 -0700"), Some(now));
        let data = json!([{"channel":{"name":"EBS"},"programs":[{"status":"PUBLISHED","startDatetime":"2026-12-04T12:00:00Z","duration":120.75,"titles":[{"language":"EN","content":"<p>Press briefing</p>"}]}]}]);
        let p = broadcaster(&data, "EBS", now).unwrap();
        assert_eq!(p[0].title, "Press briefing");
        assert_eq!(p[0].end, "2026-12-04T12:02:00.750Z");
        assert!(broadcaster(&data, "EBS+", now).unwrap().is_empty());
    }
    #[test]
    fn xmltv_uses_exact_station_and_real_boundaries() {
        use std::io::Write;
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(br#"<tv><programme channel="Station.us@SD" start="20261204050000 -0700" stop="20261204053000 -0700"><title lang="fr">Culture</title><title lang="en">Arts &amp; Culture</title><title lang="es">Cultura</title><desc>At the museum</desc></programme><programme channel="Station.us@SD" start="20261204050100 -0700"><title>No end</title></programme></tv>"#).unwrap();
        let r = xmltv(
            &z.finish().unwrap(),
            "2026-12-04T12:03:00Z".parse().unwrap(),
        )
        .unwrap();
        let p = &r["Station.us@SD"];
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].title, "Arts & Culture");
        assert_eq!(p[0].end, "2026-12-04T12:30:00.000Z");
    }
}
