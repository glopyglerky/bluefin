//! Library of Congress discovery. Per-item rights remain at the original source.
use super::*;
pub(super) fn slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && !value.contains("..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}
pub(super) fn records(body: &Value) -> Result<Vec<Record>> {
    let rows = body["results"]
        .as_array()
        .filter(|rows| rows.len() <= PAGE_SIZE)
        .ok_or("The Library of Congress catalog returned an invalid page")?;
    Ok(rows.iter().filter_map(|row|{
  if row["access_restricted"]!=false || row["digitized"]!=true {return None;}
  let source=https_url(row["url"].as_str()?,&["www.loc.gov"],"/item/")?;
  let parsed=Url::parse(&source).ok()?;let id=parsed.path().strip_prefix("/item/")?.trim_end_matches('/');
  if !slug(id){return None;}
  let title=required_text(&row["title"],1024)?;
  let text=|v:&Value|v.as_array().map(|a|a.iter().take(12).filter_map(|s|required_text(s,512)).collect::<Vec<_>>().join("; ")).unwrap_or_default();
  let creator=text(&row["contributor"]);
  Some(Record{item:Item{
   source_id:"loc".into(),id:format!("loc-{id}"),title,kind:"movie".into(),creator:if creator.is_empty(){"Library of Congress".into()}else{creator},
   description:text(&row["description"]),duration_seconds:None,artwork:None,source_url:source.clone(),
   license:License{name:"Rights and access vary by work".into(),url:source.clone(),label:"Original publisher access".into()},
   attribution:format!("Library of Congress catalog. Consult the item's Rights & Access statement before reuse. {source}"),
   allowed_countries:vec!["US".into()],permitted_actions:vec!["openSource".into()],has_children:false,
  },stream_url:None,mime_type:None,parent_id:None})
 }).collect())
}
pub(super) fn url(request: &Request) -> Result<Url> {
    if request.operation != Operation::Browse {
        return Err("Open this work at the Library of Congress for its available formats");
    }
    let mut url = Url::parse("https://www.loc.gov/film-and-videos/")
        .map_err(|_| "Invalid Library of Congress source")?;
    url.query_pairs_mut()
        .append_pair("fo", "json")
        .append_pair("c", &PAGE_SIZE.to_string())
        .append_pair("sp", &(request.offset()? / PAGE_SIZE + 1).to_string())
        .append_pair("at", "results,pagination")
        .append_pair("fa", "access-restricted:false|digitized:true");
    if let Some(q) = &request.query {
        url.query_pairs_mut().append_pair("q", q);
    }
    Ok(url)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn broader_catalog_never_infers_playback_from_public_access() {
        let r=records(&json!({"results":[{"title":"Women Who Dare","url":"https://www.loc.gov/item/2021687794/","access_restricted":false,"digitized":true,"resources":[{"video":"https://tile.loc.gov/movie.mp4"}]}]})).unwrap();
        assert_eq!(r[0].item.id, "loc-2021687794");
        assert_eq!(r[0].item.permitted_actions, vec!["openSource"]);
        assert!(r[0].stream_url.is_none());
    }
}
