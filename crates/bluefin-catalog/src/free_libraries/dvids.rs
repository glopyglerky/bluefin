//! DVIDS's public recent-video feed plus an explicit publisher-search handoff.
#[cfg(feature = "feeds")]
use super::catalog_media as media;
use super::*;
pub(super) fn response(request: &Request, body: &Value) -> Result<Value> {
    if request.operation != Operation::Browse {
        return Err("Open this DVIDS item at its publisher");
    }
    let mut items = feed(body)?;
    if let Some(q) = &request.query {
        let lower = q.to_lowercase();
        items.retain(|item| {
            format!("{} {}", item.title, item.description)
                .to_lowercase()
                .contains(&lower)
        });
        let mut source =
            Url::parse("https://www.dvidshub.net/search").map_err(|_| "Invalid DVIDS search")?;
        source
            .query_pairs_mut()
            .append_pair("q", q)
            .append_pair("filter[type]", "video");
        items.insert(0,Item{source_id:"dvids".into(),id:"dvids-search".into(),title:format!("Search the full DVIDS catalog for {q}"),kind:"episode".into(),creator:"DVIDS".into(),
   description:"Open all publisher search results. DVIDS requires an issued API key for its full native search API; this public feed contains recent videos.".into(),
   duration_seconds:None,artwork:None,source_url:source.to_string(),license:License{name:"Publisher rights and access terms".into(),label:"Search at the original source".into(),url:"https://www.dvidshub.net/about/copyright".into()},
   attribution:"Defense Visual Information Distribution Service. Original credits and non-endorsement conditions apply.".into(),allowed_countries:vec!["US".into()],permitted_actions:vec!["openSource".into()],has_children:false});
    }
    items.truncate(PAGE_SIZE);
    if request.offset()? != 0 {
        items.clear();
    }
    serde_json::to_value(BrowsePage {
        schema: 1,
        source_id: "dvids".into(),
        items,
        next_cursor: None,
    })
    .map_err(|_| "DVIDS feed could not be encoded")
}
#[cfg(feature = "feeds")]
fn feed(body: &Value) -> Result<Vec<Item>> {
    use serde_json::json;
    let text = body.as_str().ok_or("DVIDS returned an invalid RSS feed")?;
    let descriptor = json!({"kind":"rss","url":"https://www.dvidshub.net/rss/video","title":"DVIDS recent videos"});
    let inspected = crate::external_sources::inspect(&json!({"source":descriptor,"country":"US"}))?;
    let input = json!({"operation":"externalSourceBrowse","source":descriptor,"sourceId":inspected["source"]["id"],"country":"US","enabled":true,"freeLibrariesEnabled":true});
    let result = crate::external_sources::complete(&input, text)?;
    let rows = result["items"]
        .as_array()
        .ok_or("DVIDS returned an invalid RSS page")?;
    Ok(rows.iter().filter_map(|v|{
  let mut item:Item=serde_json::from_value(v.clone()).ok()?;
  let source=https_url(&item.source_url,&["www.dvidshub.net"],"/video/")?;
  let u=Url::parse(&source).ok()?;let id=u.path().strip_prefix("/video/")?.split('/').next().and_then(number)?;
  item.source_id="dvids".into();item.id=format!("dvids-{id}");item.kind="episode".into();item.has_children=false;
  item.description=media::plain(&item.description,4096);item.artwork=None;
  item.license=License{name:"Publisher rights and access terms".into(),label:"Original publisher access".into(),url:"https://www.dvidshub.net/about/copyright".into()};
  item.attribution=format!("{} — {}. DVIDS. Retain the publisher credits and non-endorsement notice; third-party materials may carry separate restrictions. {source}",item.title,item.creator);
  item.permitted_actions=vec!["openSource".into()];item.allowed_countries=vec!["US".into()];Some(item)
 }).collect())
}
#[cfg(not(feature = "feeds"))]
fn feed(_body: &Value) -> Result<Vec<Item>> {
    Err("This build does not include RSS catalog support")
}
pub(super) fn url(request: &Request) -> Result<Url> {
    if request.operation != Operation::Browse {
        return Err("Open this DVIDS item at its publisher");
    }
    Url::parse("https://www.dvidshub.net/rss/video").map_err(|_| "Invalid DVIDS source")
}

#[cfg(all(test, feature = "feeds"))]
mod tests {
    use super::*;
    #[test]
    fn publisher_search_handoff_and_recent_items_share_the_twenty_row_bound() {
        let entries=(1_u32..=20).map(|id|format!(
            "<item><guid>news-{id}</guid><title>News {id}</title><link>https://www.dvidshub.net/video/{id}/news</link><description>News report</description></item>"
        )).collect::<String>();
        let body = Value::String(format!(
            "<rss version=\"2.0\"><channel><title>News</title>{entries}</channel></rss>"
        ));
        let request = Request::parse(
            &serde_json::json!({"operation":"freeLibraryBrowse","sourceId":"dvids",
            "country":"US","enabled":true,"freeLibrariesEnabled":true,"query":"News"}),
        )
        .unwrap();
        let page = response(&request, &body).unwrap();
        assert_eq!(page["items"].as_array().unwrap().len(), PAGE_SIZE);
        assert_eq!(page["items"][0]["id"], "dvids-search");
        assert_eq!(
            page["items"][0]["permittedActions"],
            serde_json::json!(["openSource"])
        );
        assert!(
            !page["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == "dvids-20")
        );
        assert!(page["nextCursor"].is_null());
    }
}
