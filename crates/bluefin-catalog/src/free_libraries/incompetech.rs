//! The publisher's complete music catalog and documented CC BY 4.0 grant.
use super::*;
pub(super) fn identity(value: &str) -> bool {
    value.len() == 12
        && value
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}
pub(super) fn records(body: &Value) -> Result<Vec<Record>> {
    let rows = body
        .as_array()
        .filter(|rows| rows.len() <= 5000)
        .ok_or("The music catalog is invalid or too large")?;
    let mut seen = BTreeSet::new();
    Ok(rows.iter().filter_map(|row|{
  let id=row["isrc"].as_str().filter(|v|identity(v))?;
  let title=required_text(&row["title"],512)?;
  let filename=row["filename"].as_str().filter(|v|v.len()<=512 && v.ends_with(".mp3") && !v.contains("..") && !v.chars().any(|c|c.is_control() || matches!(c,'/'|'\\'|'?'|'#')))?;
  let mut media=Url::parse("https://incompetech.com/music/royalty-free/mp3-royaltyfree/").ok()?;
  media.path_segments_mut().ok()?.pop_if_empty().push(filename);
  let source=format!("https://incompetech.com/music/royalty-free/index.html?isrc={id}");
  let duration=row["length"].as_str().and_then(|s|{
    let parts=s.split(':').map(str::parse::<u64>).collect::<core::result::Result<Vec<_>,_>>().ok()?;
    if parts.len()!=3 || parts[0]>168 || parts[1]>=60 || parts[2]>=60{return None;}
    let seconds=parts[0]*3600+parts[1]*60+parts[2];(seconds<=604_800).then_some(seconds as f64)
  });
  Some(Record{item:Item{
   source_id:"incompetech".into(),id:format!("isrc-{id}"),title:title.clone(),kind:"audio".into(),creator:"Kevin MacLeod".into(),
   description:row["description"].as_str().map(|v|clean(v,2000)).unwrap_or_default(),duration_seconds:duration,artwork:None,source_url:source,
   license:License{name:"CC BY 4.0".into(),label:"Creative Commons Attribution".into(),url:"https://creativecommons.org/licenses/by/4.0/".into()},
   attribution:format!("{title} Kevin MacLeod (incompetech.com). Licensed under Creative Commons: By Attribution 4.0. https://creativecommons.org/licenses/by/4.0/"),
   allowed_countries:vec![],permitted_actions:actions(true),has_children:false
  },stream_url:Some(media.to_string()),mime_type:Some("audio/mpeg".into()),parent_id:None})
 }).filter(|r|seen.insert(r.item.id.clone())).collect())
}
pub(super) fn response(request: &Request, body: &Value) -> Result<Value> {
    let records = records(body)?;
    if request.operation == Operation::Plan {
        let record = super::remote::selected_record(
            &records,
            "incompetech",
            request.item_id.as_deref().ok_or("Choose a music track")?,
        )?;
        return serde_json::to_value(playback_plan(request, record)?)
            .map_err(|_| "The music plan could not be encoded");
    }
    let q = request.query.as_ref().map(|s| s.to_lowercase());
    let filtered: Vec<_> = records
        .iter()
        .filter(|r| {
            q.as_ref().is_none_or(|q| {
                format!("{} {}", r.item.title, r.item.description)
                    .to_lowercase()
                    .contains(q)
            })
        })
        .collect();
    let offset = request.offset()?;
    let page = BrowsePage {
        schema: 1,
        source_id: "incompetech".into(),
        items: filtered
            .iter()
            .skip(offset)
            .take(PAGE_SIZE)
            .map(|r| r.item.clone())
            .collect(),
        next_cursor: (offset + PAGE_SIZE < filtered.len())
            .then(|| format!("remote:{}", offset + PAGE_SIZE)),
    };
    serde_json::to_value(page).map_err(|_| "The music catalog could not be encoded")
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn publisher_filenames_are_encoded_with_composer_credit() {
        let rows=records(&json!([{"isrc":"USUAN2600004","title":"The Britons","filename":"The Britons.mp3","length":"00:05:07"}])).unwrap();
        assert_eq!(
            rows[0].stream_url.as_deref(),
            Some("https://incompetech.com/music/royalty-free/mp3-royaltyfree/The%20Britons.mp3")
        );
        assert_eq!(rows[0].item.duration_seconds, Some(307.0));
        assert!(rows[0].item.attribution.contains("Kevin MacLeod"));
    }
    #[test]
    fn catalog_traversal_and_malformed_identifiers_are_omitted() {
        for filename in [
            "../../private.mp3",
            "https://evil.test/a.mp3",
            "bad.mp3?token=x",
        ] {
            assert!(
                records(&json!([{"isrc":"USUAN2600004","title":"x","filename":filename}]))
                    .unwrap()
                    .is_empty()
            );
        }
    }
}
