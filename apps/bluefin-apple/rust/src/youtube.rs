//! Native provider boundary: Rust validates identity and authenticated admission;
//! the OS WebView alone renders YouTube's official visible player.
use super::*;
use bluefin_contract::youtube::{
    parse_destination, parse_public_selection, parse_public_source, public_prepare,
    public_source_prepare, valid_public_source_cursor, Availability, Preparation,
    PublicAvailability, PublicEligibility, PublicSourcePage,
};

pub(super) fn public_call(v: &Value, operation: &str) -> Result<Value> {
    if operation == "youtubePublicSourcePrepare" {
        return serde_json::to_value(public_source_prepare(v).map_err(err)?)
            .map_err(|_| err("Invalid public YouTube source"));
    }
    if operation == "youtubePublicBrowse" {
        return public_browse(v);
    }
    if operation == "youtubePublicPrepare" {
        return serde_json::to_value(public_prepare(v).map_err(err)?)
            .map_err(|_| err("Invalid public YouTube selection"));
    }
    let fields = v
        .as_object()
        .ok_or_else(|| err("Invalid public YouTube request"))?;
    if fields
        .keys()
        .any(|key| !matches!(key.as_str(), "operation" | "input" | "publicOrigin"))
    {
        return Err(err(
            "Public YouTube eligibility does not accept a private session",
        ));
    }
    let selection = parse_public_selection(text(v, "input")?)
        .ok_or_else(|| err("Enter a public YouTube video or playlist link or ID"))?;
    let origin = super::server(&json!({"server":text(v,"publicOrigin")?}))?;
    let url = origin
        .join(&format!(
            "Bluefin/Public/YouTube/{}/{}",
            selection.kind.as_str(),
            selection.id
        ))
        .map_err(|_| err("Invalid public YouTube eligibility URL"))?;
    let response = super::public_catalog::read_catalog_response(url.as_str(), &[], 16 * 1024, 20)?;
    let eligibility: PublicEligibility = serde_json::from_value(response)
        .map_err(|_| err("Invalid public YouTube eligibility response"))?;
    let now = unix_now()?;
    if eligibility.schema_version != 1
        || eligibility.kind != selection.kind
        || eligibility.id != selection.id
        || (eligibility.availability == PublicAvailability::Ready
            && !eligibility.allows_player(&selection, now))
    {
        return Err(err(
            "Public YouTube eligibility returned a different, incomplete or expired selection",
        ));
    }
    serde_json::to_value(eligibility)
        .map_err(|_| err("Invalid public YouTube eligibility response"))
}

fn unix_now() -> Result<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|_| err("The device clock could not be verified."))
}

fn public_browse(v: &Value) -> Result<Value> {
    let fields = v
        .as_object()
        .ok_or_else(|| err("Invalid public YouTube request"))?;
    if fields.keys().any(|key| {
        !matches!(
            key.as_str(),
            "operation" | "input" | "publicOrigin" | "cursor"
        )
    }) {
        return Err(err(
            "Public YouTube browsing does not accept a private session",
        ));
    }
    let source = parse_public_source(text(v, "input")?)
        .ok_or_else(|| err("Enter a public YouTube channel or playlist link or ID"))?;
    let cursor = match fields.get("cursor") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_str()
                .filter(|cursor| valid_public_source_cursor(cursor))
                .ok_or_else(|| err("Invalid public YouTube page cursor"))?,
        ),
    };
    let mut url = super::server(&json!({"server":text(v,"publicOrigin")?}))?;
    url.path_segments_mut()
        .map_err(|_| err("Invalid public YouTube catalog URL"))?
        .pop_if_empty()
        .extend([
            "Bluefin",
            "Public",
            "YouTube",
            "Catalog",
            source.kind.as_str(),
            &source.id,
        ]);
    let query = cursor.map(|cursor| [("cursor", cursor)]);
    let response = super::public_catalog::read_catalog_response(
        url.as_str(),
        query
            .as_ref()
            .map(|items| items.as_slice())
            .unwrap_or_default(),
        64 * 1024,
        30,
    )?;
    let page: PublicSourcePage = serde_json::from_value(response)
        .map_err(|_| err("Invalid public YouTube catalog response"))?;
    if !page.matches(&source, unix_now()?) {
        return Err(err(
            "The YouTube catalog returned a different, incomplete or expired page",
        ));
    }
    serde_json::to_value(page).map_err(|_| err("Invalid public YouTube catalog response"))
}

pub(super) fn prepare(api: &Api<'_>) -> Result<Value> {
    let destination =
        parse_destination(text(api.v, "url")?).ok_or_else(|| err("Invalid YouTube video link."))?;
    let raw = api.post(
        &["Bluefin", "YouTube", "Prepare"],
        json!({"videoId":destination.video_id}),
    )?;
    let admission: Preparation = serde_json::from_value(raw)
        .map_err(|_| err("YouTube eligibility could not be verified."))?;
    if admission.schema_version != 1 || admission.video_id != destination.video_id {
        return Err(err("YouTube eligibility returned a different video."));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| err("The device clock could not be verified."))?
        .as_secs();
    let ready = admission.allows_player(&destination.video_id, now);
    if admission.availability == Availability::Ready && !ready {
        return Err(err("YouTube eligibility expired or was incomplete."));
    }
    Ok(
        json!({"videoId":destination.video_id,"startSeconds":destination.start_seconds,
        "watchUrl":destination.watch_url,"availability":admission.availability,
        "canEmbed":ready,"madeForKids":admission.made_for_kids,"expiresAt":admission.expires_at}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
        time::Instant,
    };

    #[test]
    fn public_catalog_parses_handles_and_rejects_private_browse_authority_before_io() {
        let route = super::super::call(&json!({
            "operation":"youtubePublicSourcePrepare","input":"https://www.youtube.com/@example/videos"
        })).unwrap();
        assert_eq!(route["watchUrl"], "https://www.youtube.com/@example");
        for unwanted in [
            json!({"token":"fixture"}),
            json!({"cursor":"private-provider-page"}),
        ] {
            let mut request = json!({"operation":"youtubePublicBrowse","input":"@example",
                "publicOrigin":"https://example.invalid"});
            request
                .as_object_mut()
                .unwrap()
                .extend(unwanted.as_object().unwrap().clone());
            assert!(super::super::call(&request).is_err());
        }
    }

    #[test]
    fn public_selection_runs_before_account_transport_and_eligibility_rejects_account_fields() {
        let value = super::super::call(&json!({
            "operation":"youtubePublicPrepare","input":"PLC77007E23FF423C6"
        }))
        .unwrap();
        assert_eq!(value["kind"], "playlist");
        assert_eq!(
            value["watchUrl"],
            "https://www.youtube.com/playlist?list=PLC77007E23FF423C6"
        );
        assert!(super::super::call(&json!({
            "operation":"youtubePublicEligibility","input":"dQw4w9WgXcQ",
            "publicOrigin":"https://example.invalid","token":"fixture"
        }))
        .is_err());
    }

    fn fixture(body: Value) -> (Value, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let task = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                if let Ok((stream, _)) = listener.accept() {
                    break stream;
                }
                assert!(
                    Instant::now() < deadline,
                    "native fixture request timed out"
                );
                thread::sleep(Duration::from_millis(5));
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut byte = [0];
            while !bytes.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                bytes.push(byte[0]);
                assert!(bytes.len() < 16_384);
            }
            let header = String::from_utf8(bytes).unwrap();
            let size: usize = header
                .lines()
                .find_map(|line| {
                    line.to_lowercase()
                        .strip_prefix("content-length:")
                        .map(|value| value.trim().parse().unwrap())
                })
                .unwrap();
            let mut payload = vec![0; size];
            stream.read_exact(&mut payload).unwrap();
            let request = header + &String::from_utf8(payload).unwrap();
            let body = body.to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            request
        });
        (
            json!({"operation":"youtubePrepare","server":format!("http://{address}/media"),"allowLocalHttp":true,
            "token":"synthetic-token","userId":"viewer","url":"https://youtu.be/dQw4w9WgXcQ?t=62"}),
            task,
        )
    }

    #[test]
    fn native_admission_uses_authenticated_server_transport_without_media_or_api_keys() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let (value, task) = fixture(
            json!({"schemaVersion":1,"videoId":"dQw4w9WgXcQ","availability":"ready",
            "embeddable":true,"madeForKids":true,"checkedAt":now,"expiresAt":now+300}),
        );
        let result = super::super::call(&value).unwrap();
        assert_eq!(result["canEmbed"], true);
        assert_eq!(result["madeForKids"], true);
        assert_eq!(result["startSeconds"], 62);
        let request = task.join().unwrap();
        assert!(request.starts_with("POST /media/Bluefin/YouTube/Prepare HTTP/1.1\r\n"));
        assert!(request.contains("Token=\"synthetic-token\""));
        assert!(request.ends_with(r#"{"videoId":"dQw4w9WgXcQ"}"#));
        assert!(!request.contains("youtube.com") && !request.contains("youtu.be"));
        assert!(!result.to_string().contains("synthetic-token"));
    }

    #[test]
    fn native_admission_rejects_wrong_identity_stale_or_missing_kids_flag() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        for (id, kids, expires) in [
            ("aaaaaaaaaaa", json!(false), now + 300),
            ("dQw4w9WgXcQ", Value::Null, now + 300),
            ("dQw4w9WgXcQ", json!(false), now - 1),
        ] {
            let (value, task) = fixture(
                json!({"schemaVersion":1,"videoId":id,"availability":"ready",
                "embeddable":true,"madeForKids":kids,"checkedAt":now,"expiresAt":expires}),
            );
            assert!(super::super::call(&value).is_err());
            task.join().unwrap();
        }
    }
}
