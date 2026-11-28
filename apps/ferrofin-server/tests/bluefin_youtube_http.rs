//! The shipped server binary owns account authentication and optional provider configuration.
//! This test starts without provider credentials; it never calls Apple or Google.
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use std::{
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Fixture(Child);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn binary_youtube_entry_authenticates_and_returns_external_fallback_without_a_key() {
    let root = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let name = format!("youtube-fixture-{}", uuid::Uuid::new_v4().simple());
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferrofin-server"));
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("FERROFIN_ADMIN_USER", "youtube-fixture")
        .env(
            "FERROFIN_ADMIN_PASSWORD",
            "synthetic-youtube-fixture-password",
        )
        .env("FERROFIN_SERVER_NAME", &name)
        .env("FERROFIN_DISABLE_EXTENSIONS", "true")
        .env("FERROFIN_DETECT_NETWORK_CHANGE", "false")
        .env("FERROFIN_LOG", "error")
        .arg("--data-dir")
        .arg(root.path())
        .args(["--bind", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut process = Fixture(command.spawn().expect("start the built fixture binary"));
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Ok(response) = client
            .get(format!("{base}/System/Info/Public"))
            .send()
            .await
            && let Ok(value) = response.json::<Value>().await
            && value["ServerName"] == name
        {
            break;
        }
        assert!(
            process.0.try_wait().unwrap().is_none(),
            "fixture exited during startup"
        );
        assert!(Instant::now() < deadline, "fixture did not become ready");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let path = format!("{base}/Bluefin/YouTube/Prepare");
    let body = json!({"videoId":"dQw4w9WgXcQ"});
    let apple_path = format!("{base}/Bluefin/AppleMusic/Token");
    assert_eq!(
        client.post(&apple_path).header("Origin", "https://bluefin.example")
            .send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .post(&path)
            .json(&body)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let login = client.post(format!("{base}/Users/AuthenticateByName"))
        .header("Authorization", r#"MediaBrowser Client="Bluefin YouTube test", Device="Fixture", DeviceId="youtube-fixture", Version="1""#)
        .json(&json!({"Username":"youtube-fixture","Pw":"synthetic-youtube-fixture-password"}))
        .send().await.unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    let login: Value = login.json().await.unwrap();
    let token = login["AccessToken"].as_str().unwrap();
    let authorization = format!(
        r#"MediaBrowser Client="Bluefin YouTube test", Device="Fixture", DeviceId="youtube-fixture", Version="1", Token="{token}""#
    );
    assert_eq!(login["User"]["Policy"]["EnableMediaPlayback"], true);
    let response = client.post(&apple_path)
        .header("Authorization", &authorization)
        .header("Origin", "https://bluefin.example")
        .send().await.unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()["cache-control"], "private, no-store");
    let text = response.text().await.unwrap();
    assert!(!text.contains(token));
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(),
        json!({"code":"apple_music_web_not_configured"}));
    let response = client
        .post(&path)
        .header("Authorization", &authorization)
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let text = response.text().await.unwrap();
    assert!(!text.contains(token));
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["availability"], "notConfigured");
    assert_eq!(value["videoId"], "dQw4w9WgXcQ");
    assert!(value["madeForKids"].is_null() && value["embeddable"].is_null());
    assert_eq!(
        client
            .post(&path)
            .header("Authorization", &authorization)
            .json(&json!({"videoId":"../invalid"}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    // A real policy update must affect the already-issued session before provider setup.
    let user_id = login["User"]["Id"].as_str().unwrap();
    let mut policy = login["User"]["Policy"].clone();
    policy["EnableMediaPlayback"] = json!(false);
    assert_eq!(
        client.post(format!("{base}/Users/{user_id}/Policy"))
            .header("Authorization", &authorization).json(&policy)
            .send().await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
    let denied = client.post(&apple_path)
        .header("Authorization", &authorization)
        .header("Origin", "https://bluefin.example")
        .send().await.unwrap();
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert_eq!(denied.headers()["cache-control"], "private, no-store");
    assert_eq!(denied.json::<Value>().await.unwrap(),
        json!({"code":"media_playback_not_permitted"}));
    assert_eq!(
        client
            .post(format!("{base}/Sessions/Logout"))
            .header("Authorization", &authorization)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        client
            .post(&path)
            .header("Authorization", &authorization)
            .json(&body)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client.post(&apple_path)
            .header("Authorization", &authorization)
            .header("Origin", "https://bluefin.example")
            .send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
}
