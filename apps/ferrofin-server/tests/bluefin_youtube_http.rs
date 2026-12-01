//! The shipped server binary owns account authentication and optional provider configuration.
//! This test starts without provider credentials; it never calls Apple or Google.
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use std::{
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    process::{Child, Command},
    time::{Duration, Instant},
};

struct Fixture {
    process: Child,
    log: PathBuf,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        if std::thread::panicking() {
            // The fixture has no real credentials. Keep only a bounded tail in
            // the test receipt before its disposable directory is removed.
            if let Ok(mut file) = std::fs::File::open(&self.log) {
                let length = file.metadata().map_or(0, |value| value.len());
                let _ = file.seek(SeekFrom::Start(length.saturating_sub(16 * 1024)));
                let mut bytes = Vec::new();
                let _ = file.take(16 * 1024).read_to_end(&mut bytes);
                eprintln!(
                    "fixture server log tail:\n{}",
                    String::from_utf8_lossy(&bytes)
                );
            }
        }
    }
}

async fn assert_music_routes(client: &Client, base: &str) {
    let path = format!("{base}/Bluefin/YouTube/Prepare");
    let body = json!({"videoId":"dQw4w9WgXcQ"});
    let apple_path = format!("{base}/Bluefin/AppleMusic/Token");
    assert_eq!(
        client
            .post(&apple_path)
            .header("Origin", "https://bluefin.example")
            .send()
            .await
            .unwrap()
            .status(),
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
    assert_provider_fallbacks(client, &apple_path, &path, &body, token, &authorization).await;
    assert_policy_and_logout(
        client,
        base,
        &apple_path,
        &path,
        &body,
        &authorization,
        &login,
    )
    .await;
}

async fn assert_provider_fallbacks(
    client: &Client,
    apple_path: &str,
    path: &str,
    body: &Value,
    token: &str,
    authorization: &str,
) {
    let response = client
        .post(apple_path)
        .header("Authorization", authorization)
        .header("Origin", "https://bluefin.example")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()["cache-control"], "private, no-store");
    let text = response.text().await.unwrap();
    assert!(!text.contains(token));
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        json!({"code":"apple_music_web_not_configured"})
    );
    let response = client
        .post(path)
        .header("Authorization", authorization)
        .json(body)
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
            .post(path)
            .header("Authorization", authorization)
            .json(&json!({"videoId":"../invalid"}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
}

async fn assert_policy_and_logout(
    client: &Client,
    base: &str,
    apple_path: &str,
    path: &str,
    body: &Value,
    authorization: &str,
    login: &Value,
) {
    // A real policy update must affect the already-issued session before provider setup.
    let user_id = login["User"]["Id"].as_str().unwrap();
    let mut policy = login["User"]["Policy"].clone();
    policy["EnableMediaPlayback"] = json!(false);
    assert_eq!(
        client
            .post(format!("{base}/Users/{user_id}/Policy"))
            .header("Authorization", authorization)
            .json(&policy)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    let denied = client
        .post(apple_path)
        .header("Authorization", authorization)
        .header("Origin", "https://bluefin.example")
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert_eq!(denied.headers()["cache-control"], "private, no-store");
    assert_eq!(
        denied.json::<Value>().await.unwrap(),
        json!({"code":"media_playback_not_permitted"})
    );
    assert_eq!(
        client
            .post(format!("{base}/Sessions/Logout"))
            .header("Authorization", authorization)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        client
            .post(path)
            .header("Authorization", authorization)
            .json(body)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .post(apple_path)
            .header("Authorization", authorization)
            .header("Origin", "https://bluefin.example")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binary_youtube_entry_authenticates_and_returns_external_fallback_without_a_key() {
    let root = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let name = format!("youtube-fixture-{}", uuid::Uuid::new_v4().simple());
    let log_path = root.path().join("server.log");
    let log = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&log_path)
        .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferrofin-server"));
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        // Keep both runtimes within this small subprocess test's thread budget.
        .env("TOKIO_WORKER_THREADS", "2")
        .env("FERROFIN_ADMIN_USER", "youtube-fixture")
        .env(
            "FERROFIN_ADMIN_PASSWORD",
            "synthetic-youtube-fixture-password",
        )
        .env("FERROFIN_SERVER_NAME", &name)
        .env("FERROFIN_DISABLE_EXTENSIONS", "true")
        .env("FERROFIN_DETECT_NETWORK_CHANGE", "false")
        .env("FERROFIN_LOG", "info")
        .env("TMPDIR", root.path())
        .env("FERROFIN_CONFIG_DIR", root.path().join("config"))
        .env("FERROFIN_CACHE_DIR", root.path().join("cache"))
        .env("FERROFIN_WEB_DIR", root.path().join("web"))
        .env(
            "FERROFIN_STUDIOS_REPO_URL",
            ferrofin_server::config::OFFLINE_PROVIDER_URL,
        )
        .env(
            "FERROFIN_MUSICBRAINZ_URL",
            ferrofin_server::config::OFFLINE_PROVIDER_URL,
        )
        .arg("--data-dir")
        .arg(root.path().join("data"))
        .args(["--bind", "127.0.0.1", "--port", &port.to_string()])
        .stdout(log.try_clone().unwrap())
        .stderr(log);
    // The managed test runtime supplies its verified trust store explicitly.
    // Keep that path while excluding provider credentials and the rest of the
    // parent environment. System trust remains the default outside that runtime.
    if let Some(certificates) = std::env::var_os("SSL_CERT_FILE") {
        command.env("SSL_CERT_FILE", certificates);
    }
    let mut process = Fixture {
        process: command.spawn().expect("start the built fixture binary"),
        log: log_path,
    };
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
        if let Some(status) = process.process.try_wait().unwrap() {
            panic!("fixture exited during startup: {status}");
        }
        assert!(Instant::now() < deadline, "fixture did not become ready");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_music_routes(&client, &base).await;
}
