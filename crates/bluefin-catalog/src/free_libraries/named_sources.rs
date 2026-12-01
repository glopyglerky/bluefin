use super::*;

pub fn records(source: &str) -> Vec<Record> {
    if source == "commons" {
        return vec![spring()];
    }
    vec![]
}

/// Fixed reviewed full-text renditions. Source links remain canonical publisher
/// landing pages; readers never hotlink the main Gutenberg website's file store.
pub(super) fn gutenberg_books() -> Vec<Record> {
    [
        ("book-11", "Alice's Adventures in Wonderland", "Lewis Carroll", "11",
         "A complete English plain-text edition of Alice's adventures, including all twelve chapters. Illustration placeholders are retained; this text rendition does not include image files.",
         "Arthur DiBianca and David Widger",
         "https://mirrors.xmission.com/gutenberg/1/11/11-0.txt"),
        ("book-1342", "Pride and Prejudice", "Jane Austen", "1342",
         "The complete English novel, including all sixty-one chapters, George Saintsbury's preface and the original illustration captions. This plain-text rendition does not include image files.",
         "Chuck Greif and the Online Distributed Proofreading Team; source images from the Internet Archive. Preface by George Saintsbury; illustration captions credit Hugh Thomson",
         "https://mirrors.xmission.com/gutenberg/1/3/4/1342/1342-0.txt"),
    ].into_iter().map(|(id, title, creator, number, description, credits, text)| {
        let source = format!("https://www.gutenberg.org/ebooks/{number}");
        Record {
            item: Item {
                source_id: "gutenberg".into(), id: id.into(), title: title.into(),
                kind: "book".into(), creator: creator.into(), description: description.into(),
                duration_seconds: None, artwork: None,
                source_url: source.clone(),
                license: License {
                    name: "Public domain in the United States".into(),
                    url: "https://www.gutenberg.org/policy/permission.html".into(),
                    label: "United States public domain".into(),
                },
                attribution: format!("{title} — {creator}. Project Gutenberg eBook #{number}. Digital text: {credits}. Complete publisher text delivered by the XMission public mirror, with its original start/end markers and text retained. {source}"),
                allowed_countries: vec!["US".into()],
                permitted_actions: vec!["read".into(), "download".into(), "openSource".into()],
                has_children: false,
            },
            stream_url: Some(text.into()), mime_type: Some("text/plain".into()), parent_id: None,
        }
    }).collect()
}

fn spring() -> Record {
    let source = "https://commons.wikimedia.org/wiki/File:Spring_-_Blender_Open_Movie.webm";
    let license = License {
        name: "CC BY 4.0".into(),
        url: "https://creativecommons.org/licenses/by/4.0/".into(),
        label: "Creative Commons Attribution".into(),
    };
    Record {
        item: Item {
            source_id: "commons".into(), id: "commons-spring".into(), title: "Spring".into(), kind: "movie".into(),
            creator: "Andy Goralczyk / Blender Foundation".into(),
            description: "A shepherd girl and her dog encounter ancient spirits as winter gives way to spring. The complete Blender open film includes its original credits. This reviewed Commons record uses the publisher's 720p MP4 rendition.".into(),
            duration_seconds: Some(464.0),
            artwork: Some(Artwork {
                url: "https://thumb.wikimedia.org/wikipedia/commons/thumb/a/a5/Spring_-_Blender_Open_Movie.webm/960px-Spring_-_Blender_Open_Movie.webm.jpg".into(),
                creator: "Andy Goralczyk / Blender Foundation".into(),
                license_name: license.name.clone(), license_url: license.url.clone(),
                attribution: "Frame from Spring — © Blender Foundation | cloud.blender.org/spring. CC BY 4.0. Video thumbnail supplied by Wikimedia Commons; logos and trademarks are not separately licensed.".into(),
                source_url: source.into(),
            }),
            source_url: source.into(), license,
            attribution: "Spring — © Blender Foundation | cloud.blender.org/spring. Written and directed by Andy Goralczyk. CC BY 4.0. Complete film credits retained; this is the publisher's encoded MP4 rendition. Logos and trademarks remain excluded from the separate reuse license.".into(),
            allowed_countries: vec![], permitted_actions: actions(true), has_children: false,
        },
        stream_url: Some("https://video.blender.org/object-storage/web_videos/3d95fb3d-c866-42c8-9db1-fe82f48ccb95-720.mp4".into()),
        mime_type: Some("video/mp4".into()), parent_id: None,
    }
}

/// Preserve the fixed complete-text reader identities in discovery. The legacy
/// ebook identity still resolves its own exact plan; only presentation selects
/// the separately reviewed edition of these two works.
pub(super) fn gutenberg_display_item(item: &Item) -> Item {
    let reviewed = match item.id.as_str() {
        "ebook-11" => "book-11",
        "ebook-1342" => "book-1342",
        _ => return item.clone(),
    };
    gutenberg_books()
        .into_iter()
        .find(|record| record.item.id == reviewed && record.item.source_url == item.source_url)
        .map_or_else(|| item.clone(), |record| record.item)
}
