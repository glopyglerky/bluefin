use super::*;

pub fn records(source: &str) -> Result<Vec<Record>> {
    let mut records = match source {
        "blender" => Ok(blender()),
        "incompetech" => Ok(starter_media::incompetech()),
        "dvids" => Ok(starter_media::dvids()),
        "ccmixter" => ccmixter_records(
            &serde_json::from_str(include_str!("data/ccmixter.json"))
                .map_err(|_| "The reviewed music catalog is invalid")?,
        ),
        "librivox" => librivox_records(
            &serde_json::from_str(include_str!("data/librivox.json"))
                .map_err(|_| "The reviewed audiobook catalog is invalid")?,
        ),
        "loc" => Ok(loc()),
        "gutenberg" => {
            let mut books = named_sources::gutenberg_books();
            books.extend(gutenberg::records(
                &serde_json::from_str(include_str!("data/gutenberg.json"))
                    .map_err(|_| "The reviewed book catalog is invalid")?,
            )?);
            Ok(books)
        }
        "commons" => Ok(named_sources::records(source)),
        "internet-archive" | "radio-browser" => Ok(vec![]),
        _ => Err("This free library is unavailable"),
    }?;
    let extra = match source {
        "blender" => Some((include_str!("data/blender.json"), "blender")),
        "incompetech" => Some((include_str!("data/incompetech.json"), "incompetech")),
        "loc" => Some((include_str!("data/loc.json"), "loc")),
        _ => None,
    };
    if let Some((data, provider)) = extra {
        let body =
            serde_json::from_str(data).map_err(|_| "The reviewed provider catalog is invalid")?;
        records.extend(match provider {
            "blender" => super::blender::records(&body)?,
            "incompetech" => super::incompetech::records(&body)?,
            _ => super::loc::records(&body)?,
        });
    }
    Ok(records)
}
fn blender() -> Vec<Record> {
    [
        ("sample-bunny","Big Buck Bunny",
         "A gentle giant rabbit outwits three troublesome woodland animals. The complete Blender Foundation film includes its original credits.",
         634.584,"https://peach.blender.org/about/",
         "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8","application/vnd.apple.mpegurl",
         "https://studio.blender.org/files/public/thumbnail/92/96/9296b1255fff3ef0e25da43f70616349_m.webp",false),
        ("sintel","Sintel",
         "A young traveller searches for the dragon she rescued. The complete Blender Foundation film includes its original credits.",
         888.064,"https://durian.blender.org/sharing/",
         "https://www.peach.themazzone.com/durian/movies/sintel-1024-surround.mp4","video/mp4",
         "https://durian.blender.org/wp-content/uploads/2010/05/sintel_watchonline.jpg",true),
    ].into_iter().map(|(id,title,description,duration,source,stream,mime,art,download)| {
        let license = License { name:"CC BY 3.0".into(),url:"https://creativecommons.org/licenses/by/3.0/".into(),
            label:"Creative Commons Attribution".into() };
        let attribution = format!("{title} — Blender Foundation. CC BY 3.0. Full original film credits are retained. {source}");
        Record {
            item: Item { source_id:"blender".into(),id:id.into(),title:title.into(),kind:"movie".into(),
                creator:"Blender Foundation".into(),description:description.into(),duration_seconds:Some(duration),
                artwork:Some(Artwork { url:art.into(),creator:"Blender Foundation".into(),
                    license_name:license.name.clone(),license_url:license.url.clone(),
                    attribution:format!("{title} project image — Blender Foundation, CC BY 3.0."),
                    source_url:source.into() }),
                source_url:source.into(),license,attribution,allowed_countries:vec![],
                permitted_actions:actions(download),has_children:false },
            stream_url:Some(stream.into()),mime_type:Some(mime.into()),parent_id:None,
        }
    }).collect()
}
fn loc() -> Vec<Record> {
    [
        ("film-2023602025","The Hitch-Hiker","Ida Lupino",
         "A 1953 suspense film selected for the National Film Registry.",4258.0,"2023602025","00047382"),
        ("film-00694220","The Great Train Robbery","Edwin S. Porter; Edison Manufacturing Company",
         "A 1903 silent western selected for the National Film Registry.",701.0,"00694220","00000765"),
    ].into_iter().map(|(id,title,creator,description,duration,item_id,resource)| {
        let source = format!("https://www.loc.gov/item/{item_id}/");
        let license = License { name:"Public domain in the United States".into(),
            url:"https://www.loc.gov/free-to-use/public-domain-films-from-the-national-film-registry/".into(),
            label:"United States public domain".into() };
        let root = format!("https://tile.loc.gov/storage-services/service/mbrs/ntscrm/{resource}/{resource}");
        let attribution = format!("{title} — {creator}. Library of Congress National Film Registry public-domain selection. {source}");
        Record {
            item:Item { source_id:"loc".into(),id:id.into(),title:title.into(),kind:"movie".into(),
                creator:creator.into(),description:description.into(),duration_seconds:Some(duration),
                artwork:Some(Artwork { url:format!("{root}.jpg"),creator:creator.into(),license_name:license.name.clone(),
                    license_url:license.url.clone(),attribution:format!("Frame from {title}; courtesy of the Library of Congress."),
                    source_url:source.clone() }),
                source_url:source,license,attribution,allowed_countries:vec!["US".into()],
                permitted_actions: if item_id == "00694220" { vec!["openSource".into()] } else { actions(true) },has_children:false },
            stream_url:Some(format!("{root}.mp4")),mime_type:Some("video/mp4".into()),parent_id:None,
        }
    }).collect()
}
