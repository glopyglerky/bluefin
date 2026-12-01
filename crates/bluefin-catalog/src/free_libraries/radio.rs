//! Radio Browser discovery. Directory data does not license broadcast content.
use super::catalog_media as media;
use super::*;
pub(super) fn records(body: &Value) -> Result<Vec<Record>> {
    let rows = body
        .as_array()
        .filter(|r| r.len() <= PAGE_SIZE)
        .ok_or("The radio directory returned an invalid page")?;
    Ok(rows.iter().filter_map(|row|{
  let id=row["stationuuid"].as_str().filter(|id|super::blender::uuid(id))?;
  if row["lastcheckok"]!=1{return None;}
  let title=required_text(&row["name"],1024)?;
  let home=row["homepage"].as_str().and_then(media::public_url).map(|u|u.to_string());
  let source=home.unwrap_or_else(||format!("https://www.radio-browser.info/history/{id}"));
  let stream=row["url_resolved"].as_str().and_then(media::public_url).map(|u|u.to_string());
  let mime=if row["hls"]==1{Some("application/vnd.apple.mpegurl")}else{match row["codec"].as_str().unwrap_or("").to_ascii_uppercase().as_str(){"MP3"=>Some("audio/mpeg"),"AAC"|"AAC+"|"AAC-LC"=>Some("audio/aac"),"FLAC"=>Some("audio/flac"),_=>None}};
  let playable=stream.is_some()&&mime.is_some();
  Some(Record{item:Item{source_id:"radio-browser".into(),id:format!("station-{id}"),title:title.clone(),kind:"audio".into(),creator:title,
   description:format!("{} · {}. Live radio from the broadcaster; schedules, availability and content rights remain with the broadcaster.",media::text(&row["countrycode"],8),media::text(&row["tags"],1024)),
   duration_seconds:None,artwork:None,source_url:source.clone(),license:License{name:"Broadcaster-controlled stream; directory metadata CC0".into(),label:"Live broadcaster stream".into(),url:source.clone()},
   attribution:format!("Station discovery: Radio Browser, public-domain directory metadata. Audio remains the broadcaster's content, supplied unchanged with its advertising and access conditions. No download or reuse license is implied. {source}"),
   allowed_countries:vec![],permitted_actions:if playable{actions(false)}else{vec!["openSource".into()]},has_children:false
  },stream_url:if playable{stream}else{None},mime_type:if playable{mime.map(String::from)}else{None},parent_id:None})
 }).collect())
}
pub(super) fn url(request: &Request) -> Result<Url> {
    let mut url = if request.operation == Operation::Plan {
        let id = request
            .item_id
            .as_deref()
            .and_then(|s| s.strip_prefix("station-"))
            .filter(|s| super::blender::uuid(s))
            .ok_or("Choose an exact radio station")?;
        Url::parse(&format!(
            "https://all.api.radio-browser.info/json/stations/byuuid/{id}"
        ))
    } else {
        Url::parse("https://all.api.radio-browser.info/json/stations/search")
    }
    .map_err(|_| "Invalid radio directory")?;
    if request.operation == Operation::Browse {
        url.query_pairs_mut()
            .append_pair("hidebroken", "true")
            .append_pair("limit", &PAGE_SIZE.to_string())
            .append_pair("offset", &request.offset()?.to_string())
            .append_pair("order", "name");
        if let Some(q) = &request.query {
            url.query_pairs_mut().append_pair("name", q);
        }
    }
    Ok(url)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn public_station_play_does_not_create_download_or_reuse_rights() {
        let mut body = json!([{"stationuuid":"595687e1-9fa0-49d7-8cb7-d6ed63f6d8b3","name":"Station","lastcheckok":1,"homepage":"https://station.example.org/","url_resolved":"https://stream.example.org/live.mp3","codec":"MP3","hls":0}]);
        let r = records(&body).unwrap();
        assert_eq!(r[0].item.permitted_actions, vec!["play", "openSource"]);
        assert!(r[0].item.license.name.contains("Broadcaster"));
        for field in [
            "token",
            "access_token",
            "passwd",
            "hdnea",
            "hdnts",
            "SIGNATURE",
        ] {
            body[0]["url_resolved"] = json!(format!(
                "https://stream.example.org/live.mp3?{field}=private"
            ));
            let blocked = records(&body).unwrap();
            assert_eq!(blocked[0].item.permitted_actions, vec!["openSource"]);
            assert!(blocked[0].stream_url.is_none());
        }
        body[0]["url_resolved"] = json!("https://127.0.0.1/private");
        assert_eq!(
            records(&body).unwrap()[0].item.permitted_actions,
            vec!["openSource"]
        );
    }
}
