//! Small, publisher-reviewed starters shared with every native and web client.
use super::*;

pub const DVIDS_NOTICE: &str = "The appearance of U.S. Department of War (DoW) visual information does not imply or constitute DoW endorsement.";

pub fn incompetech() -> Vec<Record> {
    let source = "https://incompetech.com/music/royalty-free/index.html?isrc=USUAN1400037";
    vec![Record {
        item: Item {
            source_id: "incompetech".into(), id: "sample-carefree".into(), title: "Carefree".into(),
            kind: "audio".into(), creator: "Kevin MacLeod".into(),
            description: "An upbeat instrumental with ukulele, guitar, marimba, glockenspiel and percussion.".into(),
            duration_seconds: Some(205.139625),
            // No album image is inferred from the recording's music license.
            artwork: None, source_url: source.into(),
            license: License { name: "CC BY 4.0".into(),
                url: "https://creativecommons.org/licenses/by/4.0/".into(), label: "Creative Commons Attribution".into() },
            attribution: "\"Carefree\" Kevin MacLeod (incompetech.com). Licensed under Creative Commons: By Attribution 4.0. https://creativecommons.org/licenses/by/4.0/".into(),
            allowed_countries: vec![], permitted_actions: actions(true), has_children: false,
        },
        stream_url: Some("https://incompetech.com/music/royalty-free/mp3-royaltyfree/Carefree.mp3".into()),
        mime_type: Some("audio/mpeg".into()), parent_id: None,
    }]
}
pub fn dvids() -> Vec<Record> {
    [
        ("sample-citizen-soldiers","Our Citizen Soldiers","episode",
            "Episode 1 profiles Capt. Michael Campbell of the Georgia Army National Guard.",
            "U.S. Army; Staff Sgt. Rydell Tomas Jr",107.833333,
            "https://www.dvidshub.net/video/913532/our-citizen-soldiers-episode-1",
            "https://d34w7g4gy10iej.cloudfront.net/video/2402/DOD_110138423/DOD_110138423.mp4",
            "https://d1ldvf68ux039x.cloudfront.net/thumbs/frames/video/2402/913532/DOD_110138423.1000000/1000w_q95.jpg"),
        ("sample-m-pact","DJ M-Pact","musicVideo",
            "A music video introducing DJ M-Pact at AFN Sasebo.",
            "U.S. Navy; Mass Communication Specialist 2nd Class Darek Leary",60.026633,
            "https://www.dvidshub.net/video/985360/dj-m-pact-music-video",
            "https://d34w7g4gy10iej.cloudfront.net/video/2510/DOD_111358131/DOD_111358131.mp4",
            "https://d1ldvf68ux039x.cloudfront.net/thumbs/frames/video/2510/985360/DOD_111358131.0000003/1000w_q95.jpg"),
    ].into_iter().map(|(id,title,kind,description,creator,duration,source,stream,art)| {
        let license = License { name:"Public domain in the United States".into(),
            url:"https://www.dvidshub.net/about/copyright".into(), label:"United States public domain".into() };
        let attribution = format!("{title} — {creator}. Public-domain identification and media supplied by DVIDS. {DVIDS_NOTICE}");
        Record {
            item:Item { source_id:"dvids".into(),id:id.into(),title:title.into(),kind:kind.into(),
                creator:creator.into(),description:description.into(),duration_seconds:Some(duration),
                artwork:Some(Artwork { url:art.into(),creator:creator.into(),license_name:license.name.clone(),
                    license_url:license.url.clone(),attribution:format!("Frame from {title}. {creator}. {DVIDS_NOTICE}"),
                    source_url:source.into() }),
                source_url:source.into(),license,attribution,allowed_countries:vec!["US".into()],
                // The public rendition can be viewed anonymously. The publisher's
                // dedicated download flow asks for login; do not advertise it here.
                permitted_actions:actions(false),has_children:false },
            stream_url:Some(stream.into()),mime_type:Some("video/mp4".into()),parent_id:None,
        }
    }).collect()
}
