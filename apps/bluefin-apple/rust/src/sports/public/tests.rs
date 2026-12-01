use super::*;
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
};

const OBSERVED: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../crates/bluefin-catalog/src/sports/fixtures/espn-nhl-scoreboard.json"
));

fn request() -> Value {
    json!({"operation":"publicSportsScoreboard","league":"nhl","date":"2026-11-29","relayAllowlist":[]})
}

/// One local response exercises the actual public client's transport policy.
/// The production request constructor has no caller-controlled origin.
fn response(status: &str, extra_headers: &str, body: Vec<u8>) -> (Url, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!(
        "http://{}/scoreboard?dates=20261129",
        listener.local_addr().unwrap()
    ))
    .unwrap();
    let status = status.to_owned();
    let extra_headers = extra_headers.to_owned();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut request = Vec::new();
        let mut byte = [0; 1];
        while !request.ends_with(b"\r\n\r\n") && request.len() < 8192 {
            if stream.read(&mut byte).unwrap_or(0) != 1 {
                break;
            }
            request.push(byte[0]);
        }
        let header = format!("HTTP/1.1 {status}\r\nConnection: close\r\n{extra_headers}\r\n");
        stream.write_all(header.as_bytes()).unwrap();
        // The bounded reader may close before the oversized test body finishes.
        let _ = stream.write_all(&body);
        String::from_utf8(request).unwrap()
    });
    (url, worker)
}

#[test]
fn actual_public_client_sends_only_anonymous_read_and_parses_contract() {
    let (url, worker) = response(
        "200 OK",
        &format!("Content-Length: {}\r\n", OBSERVED.len()),
        OBSERVED.into(),
    );
    let bytes = fetch_bytes(&client().unwrap(), &url).unwrap();
    let board = bluefin_catalog::sports::complete(&request(), &bytes, 0).unwrap();
    assert_eq!(board["events"].as_array().unwrap().len(), 2);
    let request = worker.join().unwrap().to_lowercase();
    assert!(request.starts_with("get /scoreboard?dates=20261129 http/1.1\r\n"));
    assert!(!request.contains("\r\nauthorization:"));
    assert!(!request.contains("\r\ncookie:"));
    assert!(!request.contains("relay.invalid"));
}

#[test]
fn redirect_and_http_failure_are_not_followed_or_exposed_as_data() {
    for status in ["302 Found", "503 Service Unavailable"] {
        let (url, worker) = response(
            status,
            "Location: http://192.0.2.1/must-not-follow\r\nContent-Length: 18\r\n",
            b"private-error-body".to_vec(),
        );
        assert_eq!(
            fetch_bytes(&client().unwrap(), &url).unwrap_err(),
            "Public sports feed is unavailable"
        );
        worker.join().unwrap();
    }
}

#[test]
fn content_length_and_streamed_body_limits_reject_oversized_provider() {
    let (url, worker) = response(
        "200 OK",
        &format!("Content-Length: {}\r\n", MAX_RESPONSE_BYTES + 1),
        vec![],
    );
    assert_eq!(
        fetch_bytes(&client().unwrap(), &url).unwrap_err(),
        "Public sports response is too large"
    );
    worker.join().unwrap();
    // HTTP/1.1 close-delimited response has no declared body length.
    let (url, worker) = response("200 OK", "", vec![b' '; MAX_RESPONSE_BYTES as usize + 1]);
    assert_eq!(
        fetch_bytes(&client().unwrap(), &url).unwrap_err(),
        "Public sports response is too large"
    );
    worker.join().unwrap();
}

#[test]
fn final_response_url_must_equal_the_fixed_request_url() {
    let (url, worker) = response(
        "200 OK",
        &format!("Content-Length: {}\r\n", OBSERVED.len()),
        OBSERVED.into(),
    );
    let response = client().unwrap().get(url.clone()).send().unwrap();
    let other = url.join("/different").unwrap();
    assert_eq!(
        read_response(response, &other).unwrap_err(),
        "Public sports feed is unavailable"
    );
    worker.join().unwrap();
}
