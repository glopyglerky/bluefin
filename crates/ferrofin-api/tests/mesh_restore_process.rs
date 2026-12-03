//! Actual candidate-process acceptance over loopback HTTP and strict PQ iroh.
//!
//! The authenticator is software, and both peers run on the qualification host.
//! The default uses direct transport; BLUEFIN_TEST_RELAY_URL opts into an
//! approved relay-only path with a library read and media range check. Neither
//! mode proves browser secure-context, physical device, or federation behavior.
//! Account/grant/session rows are created only by the server APIs;
//! the driver's SQLite connections are read-only evidence checks.
//!
//! Intentionally ignored by routine suites. An admitted Forge invocation must
//! select this exact test with --ignored --exact and supply the candidate
//! executable plus its retained SHA-256; there is no fallback binary.

#![cfg(unix)]

use std::{
    fmt::Write as _,
    io::Read as _,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use bluefin_mesh_connect::{
    ConnectInvite, DeviceApprovalRequest, Error as MeshError, InviteIntent, ServerAddress,
    native::{DeviceIdentity, PqcConnection, PqcEndpoint, RelayPolicy},
    protocol::{Envelope, PasskeyOptionsRequest, Request},
};
use reqwest::Client;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{
    Connection as _,
    sqlite::{SqliteConnectOptions, SqliteConnection},
};
use tokio::{io::AsyncBufReadExt as _, sync::mpsc};
use webauthn_authenticator_rs::{WebauthnAuthenticator, softpasskey::SoftPasskey};

const ORIGIN: &str = "https://bluefin-restore.test";
const NATIVE_ORIGIN: &str = "https://bluefin-native.test";
const ADMIN: &str = "restore-fixture-admin";
const PASSWORD: &str = "Synthetic restore fixture password";
const CLIENT: &str = r#"MediaBrowser Client="mesh-restore-acceptance", Device="fixture", DeviceId="restore-http-admin", Version="1""#;
const DEADLINE: Duration = Duration::from_secs(120);

fn candidate() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("BLUEFIN_TEST_SERVER_BINARY")
            .expect("the admitted job must supply BLUEFIN_TEST_SERVER_BINARY"),
    )
    .canonicalize()
    .expect("candidate executable");
    let expected = std::env::var("BLUEFIN_TEST_SERVER_SHA256")
        .expect("the admitted job must supply the retained BLUEFIN_TEST_SERVER_SHA256");
    assert!(
        expected.len() == 64
            && expected
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "candidate SHA-256 must be lowercase hexadecimal"
    );
    let mut file = std::fs::File::open(&path).unwrap();
    assert!(file.metadata().unwrap().is_file());
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 65536].into_boxed_slice();
    loop {
        let count = file.read(&mut buffer).unwrap();
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    let mut actual = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(&mut actual, "{byte:02x}").unwrap();
    }
    assert_eq!(
        actual, expected,
        "the selected executable must match the qualified artifact"
    );
    eprintln!(
        "actual-binary mesh restore: executable={} sha256={actual}; loopback peers; software authenticator",
        path.display()
    );
    path
}

fn envelope(request: Request) -> Value {
    serde_json::to_value(Envelope::new(request)).unwrap()
}

async fn http(
    client: &Client,
    base: &str,
    method: &str,
    path: &str,
    token: &str,
    body: Value,
) -> (u16, Value) {
    let mut request = client
        .request(method.parse().unwrap(), format!("{base}{path}"))
        .header("Authorization", format!("{CLIENT}, Token=\"{token}\""))
        .header("Origin", ORIGIN);
    if !body.is_null() {
        request = request.json(&body);
    }
    let response = request.send().await.expect("candidate HTTP request");
    let status = response.status().as_u16();
    let bytes = response.bytes().await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn expect_http(
    client: &Client,
    base: &str,
    method: &str,
    path: &str,
    token: &str,
    body: Value,
    expected: u16,
) -> Value {
    let (status, value) = http(client, base, method, path, token, body).await;
    assert_eq!(status, expected, "{method} {path}");
    value
}

struct Process {
    child: tokio::process::Child,
    output: tokio::task::JoinHandle<String>,
    ready: mpsc::UnboundedReceiver<()>,
    base: String,
    name: String,
    lifetimes: usize,
}

impl Process {
    async fn start(root: &Path, relays: &[String]) -> Self {
        Self::start_with_native_profile(root, relays, false).await
    }

    async fn start_with_native_profile(root: &Path, relays: &[String], native: bool) -> Self {
        Self::start_with_controls(root, relays, native, false, None).await
    }

    async fn start_with_local_owner(root: &Path, media_account: Option<uuid::Uuid>) -> Self {
        Self::start_with_controls(root, &[], false, true, media_account).await
    }

    async fn start_with_controls(
        root: &Path,
        relays: &[String],
        native: bool,
        local_owner: bool,
        media_account: Option<uuid::Uuid>,
    ) -> Self {
        let executable = candidate();
        for directory in ["data", "config", "cache", "web", "identity"] {
            std::fs::create_dir_all(root.join(directory)).unwrap();
        }
        std::fs::set_permissions(
            root.join("identity"),
            std::fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        std::fs::write(
            root.join("config/network.json"),
            br#"{"AutoDiscovery":false,"EnableRemoteAccess":true}"#,
        )
        .unwrap();
        // Keep the selected UDP port across server lifetimes. The real owner
        // retains its key under identity/, outside the database backup tree.
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let address = udp.local_addr().unwrap();
        let mesh_config = root.join("mesh.json");
        let mut mesh = json!({
            "secret_seed_file": root.join("identity/key"),
            "bind_address": address,
            "relay_urls": relays,
            "allow_experimental_pqc": true
        });
        if native {
            mesh["native_passkeys"] = json!({
                "rp_id": "bluefin-native.test",
                "origin": NATIVE_ORIGIN,
                "android_origins": []
            });
        }
        std::fs::write(&mesh_config, serde_json::to_vec(&mesh).unwrap()).unwrap();
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = tcp.local_addr().unwrap().port();
        let name = format!("mesh-restore-{}", uuid::Uuid::new_v4().simple());
        let mut command = tokio::process::Command::new(executable);
        command
            .env_clear()
            .current_dir(root)
            .kill_on_drop(true)
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("TMPDIR", root)
            .env("FERROFIN_DATA_DIR", root.join("data"))
            .env("FERROFIN_CONFIG_DIR", root.join("config"))
            .env("FERROFIN_CACHE_DIR", root.join("cache"))
            .env("FERROFIN_WEB_DIR", root.join("web"))
            .env("FERROFIN_BIND_ADDR", "127.0.0.1")
            .env("FERROFIN_PORT", port.to_string())
            .env("FERROFIN_SERVER_NAME", &name)
            .env("FERROFIN_PUBLISHED_URL", ORIGIN)
            .env("FERROFIN_ADMIN_USER", ADMIN)
            .env("FERROFIN_ADMIN_PASSWORD", PASSWORD)
            .env("FERROFIN_LOG_FORMAT", "json")
            .env("FERROFIN_STUDIOS_REPO_URL", "http://127.0.0.1:9")
            .env("FERROFIN_MUSICBRAINZ_URL", "http://127.0.0.1:9")
            .env("BLUEFIN_MESH_CONNECT_CONFIG", mesh_config)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if local_owner {
            let directory = root.join("local-owner");
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
            command.env(
                "BLUEFIN_LOCAL_CONNECT_SOCKET",
                directory.join("device.sock"),
            );
            if let Some(account) = media_account {
                command.env("BLUEFIN_LOCAL_CONNECT_MEDIA_ACCOUNT", account.to_string());
            }
        }
        for (fixture, setting) in [
            ("BLUEFIN_TEST_FFMPEG", "FERROFIN_FFMPEG_PATH"),
            ("BLUEFIN_TEST_FFPROBE", "FERROFIN_FFPROBE_PATH"),
        ] {
            if let Some(path) = std::env::var_os(fixture) {
                command.env(setting, path);
            }
        }
        drop((tcp, udp));
        let mut child = command
            .spawn()
            .expect("start the exact candidate executable");
        let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let (ready, receive) = mpsc::unbounded_channel();
        let output = tokio::spawn(async move {
            let mut log = String::new();
            while let Some(line) = lines.next_line().await.unwrap() {
                if line.contains("ferrofin-server ready") {
                    let _ = ready.send(());
                }
                if log.len() < 1024 * 1024 {
                    log.push_str(&line);
                    log.push('\n');
                }
            }
            log
        });
        let mut process = Self {
            child,
            output,
            ready: receive,
            base: format!("http://127.0.0.1:{port}"),
            name,
            lifetimes: 0,
        };
        process.next_lifetime().await;
        process
    }

    async fn next_lifetime(&mut self) {
        tokio::time::timeout(DEADLINE, self.ready.recv())
            .await
            .expect("candidate did not finish its next server lifetime")
            .expect("candidate exited before its next server lifetime");
        assert!(self.child.try_wait().unwrap().is_none());
        self.lifetimes += 1;
    }

    async fn stop(self, client: &Client, admin: &str) {
        self.stop_after_lifetimes(client, admin, 3).await;
    }

    async fn stop_after_lifetimes(
        mut self,
        client: &Client,
        admin: &str,
        expected_lifetimes: usize,
    ) {
        expect_http(
            client,
            &self.base,
            "POST",
            "/System/Shutdown",
            admin,
            Value::Null,
            204,
        )
        .await;
        let status = tokio::time::timeout(DEADLINE, self.child.wait())
            .await
            .expect("candidate did not shut down")
            .unwrap();
        let log = self.output.await.unwrap();
        assert!(status.success(), "candidate process failed: {log}");
        assert_eq!(
            self.lifetimes, expected_lifetimes,
            "every expected server lifetime must become ready"
        );
        assert!(
            log.contains("PQ mesh transport stopped"),
            "mesh shutdown receipt: {log}"
        );
    }
}

async fn issue(
    client: &Client,
    base: &str,
    admin: &str,
    intent: &str,
    user: Option<&str>,
) -> ConnectInvite {
    let value = expect_http(
        client,
        base,
        "POST",
        "/Bluefin/Accounts/Mesh/Invite",
        admin,
        json!({"intent":intent,"accountId":user,"lifetimeSeconds":600}),
        200,
    )
    .await;
    ConnectInvite::parse(value["code"].as_str().unwrap()).unwrap()
}

async fn rpc(endpoint: &PqcEndpoint, address: &ServerAddress, request: &Value) -> Value {
    let mut connection = endpoint.connect_server(address).await.unwrap();
    connection.send(request).await.unwrap();
    let response = connection.receive().await.unwrap();
    connection.close().await;
    response
}

struct Pairing {
    finish: Value,
    receipt: Value,
}

async fn pair(
    client: &Client,
    base: &str,
    endpoint: &PqcEndpoint,
    device: &DeviceIdentity,
    authenticator: &mut WebauthnAuthenticator<SoftPasskey>,
    invite: &ConnectInvite,
    request_tag: u8,
) -> Pairing {
    let mut connection = endpoint.connect(invite).await.unwrap();
    connection
        .send(&envelope(Request::Begin {
            request_id: [request_tag; 32],
            invitation: invite.clone(),
            device_public_key: device.public_key(),
            device_label: "Actual binary restore fixture".into(),
            account_name: None,
        }))
        .await
        .unwrap();
    let begin: Value = connection.receive().await.unwrap();
    assert_eq!(begin["body"]["type"], "begin_result");
    let browser = reqwest::Url::parse(
        begin["body"]["passkey_options"]["browserUrl"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(browser.origin().ascii_serialization(), ORIGIN);
    let (challenge, secret) = browser.fragment().unwrap().split_once('.').unwrap();
    let options = expect_http(
        client,
        base,
        "POST",
        "/Bluefin/Accounts/Mesh/Passkey/Options",
        "",
        json!({"challenge":challenge,"secret":secret}),
        200,
    )
    .await;
    // Exercise the real browser-proof adapter. This software authenticator
    // supplies a valid WebAuthn registration/assertion; it is not a browser.
    let public = json!({"publicKey":options["publicKey"]});
    let origin = reqwest::Url::parse(ORIGIN).unwrap();
    let credential = match options["kind"].as_str().unwrap() {
        "registration" => serde_json::to_value(
            authenticator
                .do_registration(origin, serde_json::from_value(public).unwrap())
                .unwrap(),
        )
        .unwrap(),
        "assertion" => serde_json::to_value(
            authenticator
                .do_authentication(origin, serde_json::from_value(public).unwrap())
                .unwrap(),
        )
        .unwrap(),
        _ => panic!("unknown passkey ceremony"),
    };
    expect_http(
        client,
        base,
        "POST",
        "/Bluefin/Accounts/Mesh/Passkey/Verify",
        "",
        json!({"challenge":challenge,"secret":secret,"credential":credential}),
        204,
    )
    .await;
    let finish = envelope(Request::Finish {
        request_id: [request_tag + 1; 32],
        challenge_id: begin["body"]["challenge_id"].as_str().unwrap().into(),
        passkey_response: json!({"browser":true}),
        device_signature: device
            .sign(
                begin["body"]["device_proof_message"]
                    .as_str()
                    .unwrap()
                    .as_bytes(),
            )
            .unwrap(),
    });
    connection.send(&finish).await.unwrap();
    let receipt: Value = connection.receive().await.unwrap();
    assert_eq!(receipt["body"]["type"], "finish_result");
    connection.close().await;
    Pairing { finish, receipt }
}

fn control(connection: &PqcConnection, session: &str) -> Value {
    json!({"version":1,"body":{
        "type":"control","session_id":session,"binding":connection.binding(),
        "request":{"method":"GET","path":"/Users/Me","headers":[],"body":[]}
    }})
}

async fn mesh_get(
    endpoint: &PqcEndpoint,
    address: &ServerAddress,
    session: &str,
    path: &str,
    range: Option<&str>,
) -> (u16, Vec<u8>) {
    let mut connection = endpoint.connect_server(address).await.unwrap();
    let headers = range
        .map(|value| vec![("range", value)])
        .unwrap_or_default();
    let kind = if range.is_some() { "media" } else { "control" };
    let request = json!({"version":1,"body":{
        "type":kind,"session_id":session,"binding":connection.binding(),
        "request":{"method":"GET","path":path,"headers":headers,"body":[]}
    }});
    connection.send(&request).await.unwrap();
    let head: Value = connection.receive().await.unwrap();
    assert_eq!(head["body"]["type"], "response_head");
    let status = u16::try_from(head["body"]["status"].as_u64().unwrap()).unwrap();
    let mut body = Vec::new();
    let mut ended = false;
    for _ in 0..128 {
        let frame: Value = connection.receive().await.unwrap();
        if frame["body"]["type"] == "response_end" {
            ended = true;
            break;
        }
        assert_eq!(frame["body"]["type"], "response_chunk");
        body.extend(serde_json::from_value::<Vec<u8>>(frame["body"]["bytes"].clone()).unwrap());
        assert!(body.len() <= 1024 * 1024);
    }
    assert!(ended, "bounded response must complete");
    connection.close().await;
    (status, body)
}

async fn me(endpoint: &PqcEndpoint, address: &ServerAddress, session: &str) -> Value {
    let (status, body) = mesh_get(endpoint, address, session, "/Users/Me", None).await;
    assert_eq!(status, 200);
    serde_json::from_slice(&body).unwrap()
}

async fn check_library_and_media(
    root: &Path,
    http: &Client,
    base: &str,
    admin: &str,
    remote: &PqcEndpoint,
    address: &ServerAddress,
    session: &str,
) {
    const FIXTURE: &[u8] =
        include_bytes!("../../../apps/bluefin-apple/Resources/Preview/BluefinOceanStudy.mp4");
    let folder = root.join("relay-fixture-library");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("Bluefin Relay Fixture.mp4"), FIXTURE).unwrap();
    let mut add = reqwest::Url::parse(&format!("{base}/Library/VirtualFolders")).unwrap();
    add.query_pairs_mut()
        .append_pair("name", "Relay Fixture")
        .append_pair("collectionType", "movies")
        .append_pair("paths", folder.to_str().unwrap())
        .append_pair("refreshLibrary", "true");
    expect_http(
        http,
        base,
        "POST",
        &format!("{}?{}", add.path(), add.query().unwrap()),
        admin,
        Value::Null,
        204,
    )
    .await;
    let item = tokio::time::timeout(DEADLINE, async {
        loop {
            let (status, body) = mesh_get(
                remote,
                address,
                session,
                "/Items?Recursive=true&IncludeItemTypes=Movie&Limit=20",
                None,
            )
            .await;
            assert_eq!(status, 200);
            let page: Value = serde_json::from_slice(&body).unwrap();
            if let Some(item) = page["Items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["Name"] == "Bluefin Relay Fixture")
                .and_then(|item| item["Id"].as_str())
            {
                break item.to_owned();
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await
    .expect("the synthetic media item must appear through the relay-only transport");
    let (status, bytes) = mesh_get(
        remote,
        address,
        session,
        &format!("/Videos/{item}/stream?Static=true"),
        Some("bytes=0-63"),
    )
    .await;
    assert_eq!(status, 206);
    assert_eq!(bytes.as_slice(), &FIXTURE[..64]);
}

async fn denied(endpoint: &PqcEndpoint, address: &ServerAddress, session: &str) {
    // Require an application reply after a successful fresh PQ handshake.
    // This differs from the committed revocation's [71; 32] request ID. A
    // restored live grant would be revoked by this probe and return success,
    // which must fail immediately rather than making later checks pass.
    let mut proof = endpoint.connect_server(address).await.unwrap();
    let request_id = [72u8; 32];
    let request = json!({"version":1,"body":{
        "type":"revoke_session","session_id":session,
        "request_id":request_id,"binding":proof.binding()
    }});
    proof.send(&request).await.unwrap();
    let rejected: Value = proof
        .receive()
        .await
        .expect("authorization evidence requires an explicit application reply");
    assert_eq!(
        rejected["body"]["type"], "error",
        "a revived grant must fail this probe"
    );
    assert_eq!(rejected["body"]["code"], "denied");
    proof.close().await;

    // The control route must also return no account data. Network includes
    // underlying IO errors, so this check alone is not authorization evidence.
    let mut connection = endpoint.connect_server(address).await.unwrap();
    let request = control(&connection, session);
    connection.send(&request).await.unwrap();
    assert!(
        matches!(
            connection.receive::<Value>().await,
            Err(MeshError::Closed | MeshError::Network)
        ),
        "old session returned control data or failed to complete its closure check"
    );
    connection.close().await;
}

async fn revoke(endpoint: &PqcEndpoint, address: &ServerAddress, session: &str) -> Value {
    let mut connection = endpoint.connect_server(address).await.unwrap();
    let request_id = [71u8; 32];
    let request = json!({"version":1,"body":{
        "type":"revoke_session","session_id":session,
        "request_id":request_id,"binding":connection.binding()
    }});
    connection.send(&request).await.unwrap();
    let response: Value = connection.receive().await.unwrap();
    assert_eq!(response["body"]["type"], "session_revoked");
    assert_eq!(response["body"]["session_id"], session);
    connection.close().await;
    response
}

async fn read_database(root: &Path) -> SqliteConnection {
    let _ = ferrofin_db::init_sqlite();
    SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(root.join("data/ferrofin.db"))
            .create_if_missing(false)
            .read_only(true),
    )
    .await
    .unwrap()
}

fn assert_rejected(response: &Value) {
    assert_eq!(response["body"]["type"], "error");
    assert!(matches!(
        response["body"]["code"].as_str(),
        Some("denied" | "used")
    ));
}

async fn authenticate_admin(client: &Client, base: &str) -> Value {
    expect_http(
        client,
        base,
        "POST",
        "/Users/AuthenticateByName",
        "",
        json!({"Username":ADMIN,"Pw":PASSWORD}),
        200,
    )
    .await
}

async fn restore_device_and_endpoint(
    invitation: &ConnectInvite,
    relays: &[String],
) -> (ServerAddress, DeviceIdentity, PqcEndpoint) {
    let mut address = invitation.server_address();
    let device = if relays.is_empty() {
        DeviceIdentity::from_seed([61; 32]).unwrap()
    } else {
        DeviceIdentity::generate().unwrap()
    };
    let endpoint = if relays.is_empty() {
        PqcEndpoint::client(&device).await.unwrap()
    } else {
        assert_eq!(address.relay_urls.as_slice(), relays);
        address.direct_addresses.clear();
        PqcEndpoint::relay_only_client(&device, RelayPolicy::allowlist(relays.to_vec()).unwrap())
            .await
            .unwrap()
    };
    (address, device, endpoint)
}

fn process_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(60))
        .no_proxy()
        .build()
        .unwrap()
}

fn restore_relays() -> Vec<String> {
    std::env::var_os("BLUEFIN_TEST_RELAY_URL")
        .map(|relay| {
            let relay = relay
                .into_string()
                .expect("the approved relay URL must be UTF-8");
            assert!(matches!(
                relay.as_str(),
                "https://use1-1.relay.n0.iroh.link./" | "https://usw1-1.relay.n0.iroh.link./"
            ));
            vec![relay]
        })
        .unwrap_or_default()
}

fn native_relays() -> Vec<String> {
    std::env::var_os("BLUEFIN_TEST_RELAY_URL")
        .map(|relay| {
            let relay = relay
                .into_string()
                .expect("approved relay URL must be UTF-8");
            assert!(matches!(
                relay.as_str(),
                "https://use1-1.relay.n0.iroh.link./" | "https://usw1-1.relay.n0.iroh.link./"
            ));
            vec![relay]
        })
        .unwrap_or_default()
}

async fn restart_process(context: &HttpContext<'_>, process: &mut Process) {
    let HttpContext {
        client,
        base,
        admin,
        ..
    } = *context;
    expect_http(
        client,
        base,
        "POST",
        "/System/Restart",
        admin,
        Value::Null,
        204,
    )
    .await;
    process.next_lifetime().await;
}

async fn restore_relay_endpoint(
    context: &HttpContext<'_>,
    endpoint: &mut PqcEndpoint,
    device: &DeviceIdentity,
    address: &ServerAddress,
    relays: &[String],
    session: &str,
    user: &str,
) {
    let HttpContext {
        root,
        client,
        base,
        admin,
    } = *context;
    // A stable routing identity has one live endpoint owner. Retire it
    // before proving that a replacement can restore the durable session.
    endpoint.close().await;
    *endpoint =
        PqcEndpoint::relay_only_client(device, RelayPolicy::allowlist(relays.to_vec()).unwrap())
            .await
            .unwrap();
    assert_eq!(me(endpoint, address, session).await["Id"], user);
    assert_eq!(endpoint.direct_addresses(), [] as [std::net::SocketAddr; 0]);
    assert_eq!(address.direct_addresses, [] as [std::net::SocketAddr; 0]);
    check_library_and_media(root, client, base, admin, endpoint, address, session).await;
}

#[derive(Clone, Copy)]
struct HttpContext<'a> {
    root: &'a Path,
    client: &'a Client,
    base: &'a str,
    admin: &'a str,
}

struct RestoreSnapshot {
    bearer: String,
    unused: ConnectInvite,
    archive: String,
    sentinel: String,
}

async fn restore_admin(client: &Client, process: &Process) -> Value {
    let base = process.base.as_str();
    let public = expect_http(
        client,
        base,
        "GET",
        "/System/Info/Public",
        "",
        Value::Null,
        200,
    )
    .await;
    assert_eq!(public["ServerName"], process.name);
    let authentication = authenticate_admin(client, base).await;
    let admin = authentication["AccessToken"].as_str().unwrap();
    expect_http(
        client,
        base,
        "PUT",
        "/Bluefin/Accounts/Settings",
        admin,
        json!({"allowSignups":true,"meshSignupApproval":"manual"}),
        204,
    )
    .await;
    authentication
}

async fn approve_pending_pairing(
    context: &HttpContext<'_>,
    endpoint: &PqcEndpoint,
    address: &ServerAddress,
    paired: &Pairing,
) -> Value {
    let HttpContext {
        client,
        base,
        admin,
        ..
    } = *context;
    assert_eq!(paired.receipt["body"]["session"]["state"], "pending");
    let handle = paired.receipt["body"]["session"]["handle"]
        .as_str()
        .unwrap();
    expect_http(
        client,
        base,
        "POST",
        &format!("/Bluefin/Accounts/Mesh/Requests/{handle}/Approve"),
        admin,
        Value::Null,
        200,
    )
    .await;
    let approved = rpc(
        endpoint,
        address,
        &json!({"version":1,"body":{"type":"status","handle":handle}}),
    )
    .await;
    assert_eq!(approved["body"]["state"], "approved");
    approved
}

async fn save_restore_snapshot(
    context: &HttpContext<'_>,
    endpoint: &PqcEndpoint,
    address: &ServerAddress,
    session: &str,
    user: &str,
) -> RestoreSnapshot {
    let HttpContext {
        root,
        client,
        base,
        admin,
    } = *context;
    let mut database = read_database(root).await;
    let bearer: String = sqlx::query_scalar("SELECT AccessToken FROM Devices WHERE DeviceId=?")
        .bind(format!("bluefin-mesh:{session}"))
        .fetch_one(&mut database)
        .await
        .unwrap();
    database.close().await.unwrap();
    expect_http(client, base, "GET", "/Users/Me", &bearer, Value::Null, 401).await;
    let unused = issue(client, base, admin, "login", Some(user)).await;
    let manifest = expect_http(
        client,
        base,
        "POST",
        "/Backup/Create",
        admin,
        json!({"Database":true}),
        200,
    )
    .await;
    let archive = Path::new(manifest["Path"].as_str().unwrap())
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    // A real post-snapshot database mutation proves the archive was applied;
    // an ordinary restart cannot satisfy the later missing-user assertion.
    let created = expect_http(
        client,
        base,
        "POST",
        "/Users/New",
        admin,
        json!({"Name":"post-backup-sentinel","Password":"Synthetic sentinel password"}),
        200,
    )
    .await;
    let sentinel = created["Id"].as_str().unwrap();
    let revoked = revoke(endpoint, address, session).await;
    assert_eq!(revoke(endpoint, address, session).await, revoked);
    denied(endpoint, address, session).await;
    RestoreSnapshot {
        bearer,
        unused,
        archive,
        sentinel: sentinel.to_owned(),
    }
}

async fn apply_restore_snapshot(
    context: &HttpContext<'_>,
    process: &mut Process,
    snapshot: &RestoreSnapshot,
) {
    let HttpContext {
        client,
        base,
        admin,
        ..
    } = *context;
    let archive = &snapshot.archive;
    let sentinel = &snapshot.sentinel;
    expect_http(
        client,
        base,
        "POST",
        "/Backup/Restore",
        admin,
        json!({"ArchiveFileName":archive}),
        204,
    )
    .await;
    process.next_lifetime().await;
    let info = expect_http(client, base, "GET", "/System/Info", admin, Value::Null, 200).await;
    assert_eq!(info["ServerName"], process.name);
    assert_eq!(info["HasPendingRestart"], false);
    expect_http(
        client,
        base,
        "GET",
        &format!("/Users/{sentinel}"),
        admin,
        Value::Null,
        404,
    )
    .await;
    let ordinary = expect_http(client, base, "GET", "/Users/Me", admin, Value::Null, 200).await;
    assert_eq!(ordinary["Name"], ADMIN, "unrelated HTTP session survives");
}

async fn assert_restored_authority_retired(
    context: &HttpContext<'_>,
    endpoint: &PqcEndpoint,
    current_address: &ServerAddress,
    device: &DeviceIdentity,
    finish: &Value,
    session: &str,
    snapshot: RestoreSnapshot,
) {
    let HttpContext {
        root, client, base, ..
    } = *context;
    let RestoreSnapshot { bearer, unused, .. } = snapshot;
    denied(endpoint, current_address, session).await;
    assert_rejected(&rpc(endpoint, current_address, finish).await);
    assert_rejected(
        &rpc(
            endpoint,
            current_address,
            &envelope(Request::Begin {
                request_id: [81; 32],
                invitation: unused,
                device_public_key: device.public_key(),
                device_label: "Restored stale invitation".into(),
                account_name: None,
            }),
        )
        .await,
    );
    let mut database = read_database(root).await;
    let retained: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM Devices WHERE AccessToken=?")
        .bind(&bearer)
        .fetch_one(&mut database)
        .await
        .unwrap();
    assert_eq!(retained, 0, "restored internal bearer must be removed");
    let retained: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM BluefinMeshSessions WHERE Id=?")
        .bind(session)
        .fetch_one(&mut database)
        .await
        .unwrap();
    assert_eq!(retained, 0);
    database.close().await.unwrap();
    expect_http(client, base, "GET", "/Users/Me", &bearer, Value::Null, 401).await;
}

async fn assert_password_only_account(root: &Path) {
    let mut database = read_database(root).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM BluefinPasskeys")
            .fetch_one(&mut database)
            .await
            .unwrap(),
        0,
        "first native enrollment must start with a password-only account"
    );
    database.close().await.unwrap();
}

async fn sign_in_second_native(
    context: &HttpContext<'_>,
    address: &ServerAddress,
    second_endpoint: &PqcEndpoint,
    second_device: &DeviceIdentity,
    authenticator: &mut WebauthnAuthenticator<SoftPasskey>,
    user: &str,
    session: &str,
) -> Pairing {
    let HttpContext {
        client,
        base,
        admin,
        ..
    } = *context;
    let second_invitation = issue(client, base, admin, "login", Some(user)).await;
    let signed_in = pair_native(
        second_endpoint,
        address,
        second_device,
        authenticator,
        second_invitation,
        30,
        false,
    )
    .await;
    let second_session = signed_in.receipt["body"]["session"]["id"].as_str().unwrap();
    assert_ne!(session, second_session);
    assert_eq!(
        me(second_endpoint, address, second_session).await["Id"],
        user
    );
    signed_in
}

async fn assert_native_wrong_device_denied(
    address: &ServerAddress,
    relays: &[String],
    enrolled: &Pairing,
    session: &str,
) {
    let thief_device = DeviceIdentity::generate().unwrap();
    let thief = native_endpoint(&thief_device, relays).await;
    assert_eq!(
        rpc(&thief, address, &enrolled.finish).await["body"]["code"],
        "denied",
        "a copied exact Finish is bound to its original device"
    );
    denied(&thief, address, session).await;
    thief.close().await;
}

async fn assert_native_session_records(root: &Path, address: &ServerAddress) {
    let mut database = read_database(root).await;
    let native_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM BluefinPasskeys WHERE RelyingPartyId=? AND NativeServerIdentity=?",
    )
    .bind("bluefin-native.test")
    .bind(address.identity())
    .fetch_one(&mut database)
    .await
    .unwrap();
    assert_eq!(
        native_count, 1,
        "second-device sign-in must reuse the native credential"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM BluefinPasskeys WHERE RelyingPartyId IS NULL",
        )
        .fetch_one(&mut database)
        .await
        .unwrap(),
        0,
        "no browser-RP credential may be synthesized"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM BluefinMeshSessions")
            .fetch_one(&mut database)
            .await
            .unwrap(),
        2,
        "exact replay must not allocate another session"
    );
    database.close().await.unwrap();
}

async fn assert_device_request_preview(context: &HttpContext<'_>, code: &str) {
    let HttpContext {
        root,
        client,
        base,
        admin,
    } = *context;
    expect_http(
        client,
        base,
        "POST",
        "/Bluefin/Accounts/Mesh/DeviceRequest/Preview",
        "",
        json!({"code":code}),
        401,
    )
    .await;
    let preview = expect_http(
        client,
        base,
        "POST",
        "/Bluefin/Accounts/Mesh/DeviceRequest/Preview",
        admin,
        json!({"code":code}),
        200,
    )
    .await;
    assert_eq!(preview["intent"], "device_request");
    assert_eq!(preview["deviceLabel"], "Actual receiver phone");
    let mut database = read_database(root).await;
    for (table, query) in [
        ("BluefinPasskeys", "SELECT COUNT(*) FROM BluefinPasskeys"),
        (
            "BluefinMeshInvites",
            "SELECT COUNT(*) FROM BluefinMeshInvites",
        ),
        (
            "BluefinMeshSessions",
            "SELECT COUNT(*) FROM BluefinMeshSessions",
        ),
    ] {
        assert_eq!(
            sqlx::query_scalar::<_, i64>(query)
                .fetch_one(&mut database)
                .await
                .unwrap(),
            0,
            "previewing an untrusted request must not create {table} rows"
        );
    }
    database.close().await.unwrap();
}

async fn enroll_approved_receiver(
    endpoint: &PqcEndpoint,
    address: &ServerAddress,
    invitation: &ConnectInvite,
    user: &str,
) -> (Value, Value) {
    let enroll = device_enroll(invitation, 100, "Actual receiver phone");
    let thief_device = DeviceIdentity::generate().unwrap();
    let thief = PqcEndpoint::client(&thief_device).await.unwrap();
    assert_rejected(&rpc(&thief, address, &enroll).await);
    let receipt = rpc(endpoint, address, &enroll).await;
    assert_eq!(receipt["body"]["type"], "finish_result");
    assert_eq!(receipt["body"]["session"]["kind"], "session");
    assert!(receipt["body"]["session"].get("token").is_none());
    let session = receipt["body"]["session"]["id"].as_str().unwrap();
    assert_eq!(me(endpoint, address, session).await["Id"], user);
    assert_eq!(rpc(endpoint, address, &enroll).await, receipt);
    assert_rejected(
        &rpc(
            endpoint,
            address,
            &device_enroll(invitation, 101, "Actual receiver phone"),
        )
        .await,
    );
    assert_rejected(&rpc(&thief, address, &enroll).await);
    denied(&thief, address, session).await;
    thief.close().await;
    (enroll, receipt)
}

async fn approve_second_receiver(
    endpoint: &PqcEndpoint,
    address: &ServerAddress,
    session: &str,
    second_device: &DeviceIdentity,
    second_endpoint: &PqcEndpoint,
    user: &str,
) -> (Value, Value) {
    let second_request = device_request(second_device, "Actual receiver TV");
    let second_code = second_request.to_code().unwrap();
    let second_preview = mesh_post_json(
        endpoint,
        address,
        session,
        "/Bluefin/Accounts/Mesh/DeviceRequest/Preview",
        json!({"code":second_code}),
    )
    .await;
    assert_eq!(second_preview["deviceLabel"], "Actual receiver TV");
    let second_approved = mesh_post_json(
        endpoint,
        address,
        session,
        "/Bluefin/Accounts/Mesh/Invite",
        json!({"intent":"device_approval","deviceRequest":second_code,
            "lifetimeSeconds":300,"includeImages":false}),
    )
    .await;
    let second_invitation = approval_invite(&second_approved, &second_request);
    let second_enroll = device_enroll(&second_invitation, 110, "Actual receiver TV");
    let second_receipt = rpc(second_endpoint, address, &second_enroll).await;
    assert_eq!(second_receipt["body"]["type"], "finish_result");
    let second_session = second_receipt["body"]["session"]["id"].as_str().unwrap();
    assert_ne!(session, second_session);
    assert_eq!(
        me(second_endpoint, address, second_session).await["Id"],
        user
    );
    (second_enroll, second_receipt)
}

async fn assert_approved_device_records(context: &HttpContext<'_>, session: &str) {
    let HttpContext {
        root, client, base, ..
    } = *context;
    let mut database = read_database(root).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM BluefinPasskeys")
            .fetch_one(&mut database)
            .await
            .unwrap(),
        0,
        "approved device sessions must not be reported as OS/WebAuthn passkeys"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM BluefinMeshSessions")
            .fetch_one(&mut database)
            .await
            .unwrap(),
        2,
        "exact enrollment replay must retain one session per receiver"
    );
    let bearer: String = sqlx::query_scalar("SELECT AccessToken FROM Devices WHERE DeviceId=?")
        .bind(format!("bluefin-mesh:{session}"))
        .fetch_one(&mut database)
        .await
        .unwrap();
    database.close().await.unwrap();
    expect_http(client, base, "GET", "/Users/Me", &bearer, Value::Null, 401).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an admitted Forge job with an exact candidate executable and SHA-256"]
async fn actual_binary_restore_retires_old_mesh_authority() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let client = process_client();
    let relays = restore_relays();
    let mut process = Process::start(root, &relays).await;
    let base = process.base.clone();
    let authentication = restore_admin(&client, &process).await;
    let admin = authentication["AccessToken"].as_str().unwrap();
    let context = HttpContext {
        root,
        client: &client,
        base: &base,
        admin,
    };
    let invitation = issue(&client, &base, admin, "signup", None).await;
    let (address, device, mut endpoint) = restore_device_and_endpoint(&invitation, &relays).await;
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let paired = pair(
        &client,
        &base,
        &endpoint,
        &device,
        &mut authenticator,
        &invitation,
        21,
    )
    .await;
    let approved = approve_pending_pairing(&context, &endpoint, &address, &paired).await;
    let session = approved["body"]["session"]["id"].as_str().unwrap();
    let viewer = me(&endpoint, &address, session).await;
    let user = viewer["Id"].as_str().unwrap();
    assert!(viewer["Name"].as_str().unwrap().starts_with("bluefin-"));
    if !relays.is_empty() {
        restore_relay_endpoint(
            &context,
            &mut endpoint,
            &device,
            &address,
            &relays,
            session,
            user,
        )
        .await;
    }
    assert_eq!(
        rpc(&endpoint, &address, &paired.finish).await,
        paired.receipt,
        "exact Finish retry works before restore"
    );

    let snapshot = save_restore_snapshot(&context, &endpoint, &address, session, user).await;

    apply_restore_snapshot(&context, &mut process, &snapshot).await;

    // Authenticate to the restarted owner before testing denial: a dead
    // listener or failed handshake cannot masquerade as revoked authority.
    let login = issue(&client, &base, admin, "login", Some(user)).await;
    let current_address = login.server_address();
    assert_eq!(current_address.endpoint_id, address.endpoint_id);
    assert_eq!(
        current_address.server_certificate_sha256,
        address.server_certificate_sha256
    );
    assert_restored_authority_retired(
        &context,
        &endpoint,
        &current_address,
        &device,
        &paired.finish,
        session,
        snapshot,
    )
    .await;

    let fresh = pair(
        &client,
        &base,
        &endpoint,
        &device,
        &mut authenticator,
        &login,
        41,
    )
    .await;
    let fresh_session = fresh.receipt["body"]["session"]["id"].as_str().unwrap();
    assert_ne!(fresh_session, session);
    assert_eq!(
        me(&endpoint, &current_address, fresh_session).await["Id"],
        user
    );
    restart_process(&context, &mut process).await;
    assert_eq!(
        me(&endpoint, &current_address, fresh_session).await["Id"],
        user,
        "ordinary restart preserves the new device session and restored account"
    );
    denied(&endpoint, &current_address, session).await;
    endpoint.close().await;
    process.stop(&client, admin).await;
    eprintln!(
        "actual-binary mesh restore passed: HTTP backup/restore; owner-approved signup; real PQ/WebAuthn; \
         pre-revocation snapshot; old grant/Finish/invite/bearer refused; original HTTP token retained; \
         fresh passkey login and ordinary restart preserved"
    );
}

fn native_options(start: &Value, id: u8, password: Option<&str>) -> Value {
    serde_json::to_value(Envelope::new(PasskeyOptionsRequest::new(
        [id; 32],
        start["body"]["challenge_id"].as_str().unwrap().to_owned(),
        password,
    )))
    .unwrap()
}

fn native_credential(
    authenticator: &mut WebauthnAuthenticator<SoftPasskey>,
    options: &Value,
    address: &ServerAddress,
) -> Value {
    use base64_022::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};

    assert_eq!(options["rpId"], "bluefin-native.test");
    assert_eq!(options["origin"], NATIVE_ORIGIN);
    assert!(options.get("browserUrl").is_none());
    let origin = reqwest::Url::parse(NATIVE_ORIGIN).unwrap();
    let handle = address
        .native_passkey_user_handle(options["accountBindingId"].as_str().unwrap())
        .unwrap();
    let mut input = json!({"publicKey":options["publicKey"]});
    if options["kind"] == "registration" {
        assert_eq!(
            input["publicKey"]["user"]["id"],
            URL_SAFE_NO_PAD.encode(handle)
        );
        assert_eq!(
            input["publicKey"]["authenticatorSelection"]["residentKey"],
            "required"
        );
        assert_eq!(
            input["publicKey"]["authenticatorSelection"]["requireResidentKey"],
            true
        );
        // The software authenticator exercises valid signatures and UV, but
        // cannot store discoverable credentials. Actual OS custody and prompts
        // require the separately signed physical-device acceptance.
        input["publicKey"]["authenticatorSelection"]["residentKey"] = json!("discouraged");
        input["publicKey"]["authenticatorSelection"]["requireResidentKey"] = json!(false);
        serde_json::to_value(
            authenticator
                .do_registration(origin, serde_json::from_value(input).unwrap())
                .unwrap(),
        )
        .unwrap()
    } else {
        assert_eq!(options["kind"], "assertion");
        let mut credential = serde_json::to_value(
            authenticator
                .do_authentication(origin, serde_json::from_value(input).unwrap())
                .unwrap(),
        )
        .unwrap();
        // Model the OS's stored user handle. It is not part of the WebAuthn
        // signature; native adapter tests separately check trusted result
        // capture and refuse a remote server's substitute handle.
        credential["response"]["userHandle"] = json!(URL_SAFE_NO_PAD.encode(handle));
        credential
    }
}

async fn pair_native(
    endpoint: &PqcEndpoint,
    address: &ServerAddress,
    device: &DeviceIdentity,
    authenticator: &mut WebauthnAuthenticator<SoftPasskey>,
    invitation: ConnectInvite,
    request_tag: u8,
    enroll: bool,
) -> Pairing {
    let mut connection = endpoint.connect_server(address).await.unwrap();
    connection
        .send(&envelope(Request::Begin {
            request_id: [request_tag; 32],
            invitation,
            device_public_key: device.public_key(),
            device_label: "Actual binary native Connect acceptance".into(),
            account_name: None,
        }))
        .await
        .unwrap();
    let start: Value = connection.receive().await.unwrap();
    assert_eq!(start["body"]["type"], "begin_result");
    connection
        .send(&native_options(&start, request_tag + 1, None))
        .await
        .unwrap();
    let mut response: Value = connection.receive().await.unwrap();
    assert_eq!(response["body"]["type"], "passkey_options_result");
    assert_eq!(
        response["body"]["request_id"],
        json!(vec![request_tag + 1; 32])
    );
    assert_eq!(
        response["body"]["challenge_id"],
        start["body"]["challenge_id"]
    );
    if enroll {
        assert_eq!(
            response["body"]["passkey_options"]["kind"],
            "account_verification"
        );
        connection
            .send(&native_options(
                &start,
                request_tag + 2,
                Some("incorrect fixture password"),
            ))
            .await
            .unwrap();
        let refused: Value = connection.receive().await.unwrap();
        assert_eq!(refused["body"]["type"], "error");
        assert_eq!(refused["body"]["code"], "denied");
        connection
            .send(&native_options(&start, request_tag + 3, Some(PASSWORD)))
            .await
            .unwrap();
        response = connection.receive().await.unwrap();
        assert_eq!(response["body"]["type"], "passkey_options_result");
        assert_eq!(
            response["body"]["request_id"],
            json!(vec![request_tag + 3; 32])
        );
        assert_eq!(
            response["body"]["challenge_id"],
            start["body"]["challenge_id"]
        );
        assert_eq!(response["body"]["passkey_options"]["kind"], "registration");
    } else {
        assert_eq!(response["body"]["passkey_options"]["kind"], "assertion");
    }
    let finish = envelope(Request::Finish {
        request_id: [request_tag + 4; 32],
        challenge_id: start["body"]["challenge_id"].as_str().unwrap().to_owned(),
        passkey_response: native_credential(
            authenticator,
            &response["body"]["passkey_options"],
            address,
        ),
        device_signature: device
            .sign(
                start["body"]["device_proof_message"]
                    .as_str()
                    .unwrap()
                    .as_bytes(),
            )
            .unwrap(),
    });
    connection.send(&finish).await.unwrap();
    let receipt: Value = connection.receive().await.unwrap();
    assert_eq!(receipt["body"]["type"], "finish_result");
    assert_eq!(receipt["body"]["session"]["kind"], "session");
    assert!(receipt["body"]["session"].get("token").is_none());
    connection.close().await;
    Pairing { finish, receipt }
}

async fn native_endpoint(device: &DeviceIdentity, relays: &[String]) -> PqcEndpoint {
    if relays.is_empty() {
        PqcEndpoint::client(device).await.unwrap()
    } else {
        let endpoint = PqcEndpoint::relay_only_client(
            device,
            RelayPolicy::allowlist(relays.to_vec()).unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(endpoint.direct_addresses(), [] as [std::net::SocketAddr; 0]);
        endpoint
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an admitted Forge job with an exact candidate executable and SHA-256"]
async fn actual_binary_native_connect_enrolls_and_recovers_over_pq() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let client = process_client();
    let relays = native_relays();
    let mut process = Process::start_with_native_profile(root, &relays, true).await;
    let base = process.base.clone();
    let authentication = authenticate_admin(&client, &base).await;
    let admin = authentication["AccessToken"].as_str().unwrap();
    let user = authentication["User"]["Id"].as_str().unwrap();
    let context = HttpContext {
        root,
        client: &client,
        base: &base,
        admin,
    };
    assert_password_only_account(root).await;

    let invitation = issue(&client, &base, admin, "login", Some(user)).await;
    let mut address = invitation.server_address();
    if !relays.is_empty() {
        assert_eq!(address.relay_urls, relays);
        address.direct_addresses.clear();
    }
    let device = DeviceIdentity::generate().unwrap();
    let mut endpoint = native_endpoint(&device, &relays).await;
    let mut authenticator = WebauthnAuthenticator::new(SoftPasskey::new(true));
    let enrolled = pair_native(
        &endpoint,
        &address,
        &device,
        &mut authenticator,
        invitation,
        10,
        true,
    )
    .await;
    let session = enrolled.receipt["body"]["session"]["id"].as_str().unwrap();
    assert_eq!(me(&endpoint, &address, session).await["Id"], user);
    assert_eq!(
        rpc(&endpoint, &address, &enrolled.finish).await,
        enrolled.receipt
    );

    let second_device = DeviceIdentity::generate().unwrap();
    let second_endpoint = native_endpoint(&second_device, &relays).await;
    let signed_in = sign_in_second_native(
        &context,
        &address,
        &second_endpoint,
        &second_device,
        &mut authenticator,
        user,
        session,
    )
    .await;
    let second_session = signed_in.receipt["body"]["session"]["id"].as_str().unwrap();

    assert_native_wrong_device_denied(&address, &relays, &enrolled, session).await;

    // Drop the actual UDP endpoint and recreate it from retained identity.
    // This proves session survival across socket ownership replacement, not
    // autonomous UI recovery or an OS's Wi-Fi/cellular transition behavior.
    endpoint.close().await;
    endpoint = native_endpoint(&device, &relays).await;
    assert_eq!(me(&endpoint, &address, session).await["Id"], user);
    assert_eq!(
        rpc(&endpoint, &address, &enrolled.finish).await,
        enrolled.receipt
    );
    check_library_and_media(root, &client, &base, admin, &endpoint, &address, session).await;

    restart_process(&context, &mut process).await;
    assert_eq!(me(&endpoint, &address, session).await["Id"], user);
    assert_eq!(
        me(&second_endpoint, &address, second_session).await["Id"],
        user
    );
    assert_eq!(
        rpc(&endpoint, &address, &enrolled.finish).await,
        enrolled.receipt,
        "a completed native Finish retains its exact receipt across server restart"
    );

    assert_native_session_records(root, &address).await;

    let revoked = revoke(&endpoint, &address, session).await;
    assert_eq!(revoke(&endpoint, &address, session).await, revoked);
    denied(&endpoint, &address, session).await;
    assert_eq!(
        me(&second_endpoint, &address, second_session).await["Id"],
        user
    );
    endpoint.close().await;
    second_endpoint.close().await;
    process.stop_after_lifetimes(&client, admin, 2).await;
    eprintln!(
        "actual-binary native Connect passed: password-only first enrollment and second-device \
         assertion over strict PQ; wrong password/device denied; exact Finish replay; endpoint \
         replacement; real library/media; server restart; isolated idempotent revocation; \
         software authenticator only"
    );
}

fn device_request(device: &DeviceIdentity, label: &str) -> DeviceApprovalRequest {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
        .try_into()
        .unwrap();
    DeviceApprovalRequest::new(
        Sha256::digest(device.public_key()).into(),
        label.into(),
        now,
    )
    .unwrap()
}

fn approval_invite(value: &Value, request: &DeviceApprovalRequest) -> ConnectInvite {
    assert_eq!(value["intent"], "device_approval");
    assert_eq!(value["singleUse"], true);
    let invitation = ConnectInvite::parse(value["code"].as_str().unwrap()).unwrap();
    assert_eq!(invitation.intent, InviteIntent::DeviceApproval);
    assert!(invitation.account_hint.is_some());
    assert!(invitation.expires_at_unix_ms <= request.expires_at_unix_ms);
    let now: u64 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
        .try_into()
        .unwrap();
    assert!(invitation.expires_at_unix_ms > now);
    assert!(invitation.expires_at_unix_ms - now <= 300_000);
    invitation
}

fn device_enroll(invitation: &ConnectInvite, request_tag: u8, label: &str) -> Value {
    envelope(Request::DeviceEnroll {
        request_id: [request_tag; 32],
        invitation: invitation.clone(),
        device_label: label.into(),
    })
}

async fn mesh_post_json(
    endpoint: &PqcEndpoint,
    address: &ServerAddress,
    session: &str,
    path: &str,
    body: Value,
) -> Value {
    let mut connection = endpoint.connect_server(address).await.unwrap();
    let request = json!({"version":1,"body":{
        "type":"control","session_id":session,"binding":connection.binding(),
        "request":{"method":"POST","path":path,
            "headers":[["content-type","application/json"]],
            "body":serde_json::to_vec(&body).unwrap()}
    }});
    connection.send(&request).await.unwrap();
    let head: Value = connection.receive().await.unwrap();
    assert_eq!(head["body"]["type"], "response_head");
    assert_eq!(head["body"]["status"], 200, "{path}: {head}");
    let mut bytes = Vec::new();
    let mut ended = false;
    for _ in 0..128 {
        let frame: Value = connection.receive().await.unwrap();
        if frame["body"]["type"] == "response_end" {
            ended = true;
            break;
        }
        assert_eq!(frame["body"]["type"], "response_chunk");
        bytes.extend(serde_json::from_value::<Vec<u8>>(frame["body"]["bytes"].clone()).unwrap());
        assert!(bytes.len() <= 1024 * 1024);
    }
    assert!(ended, "bounded approval API response must complete");
    connection.close().await;
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an admitted Forge job with an exact candidate executable and SHA-256"]
async fn actual_binary_device_approval_enrolls_and_recovers_without_passkey_profile() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let client = process_client();
    // This route deliberately has no native RP or associated-domain profile.
    // The request is not a credential; only an authenticated owner can approve
    // it, and the eventual receiver must prove the bound key on the PQ tunnel.
    let mut process = Process::start(root, &[]).await;
    let base = process.base.clone();
    let mesh_config: Value =
        serde_json::from_slice(&std::fs::read(root.join("mesh.json")).unwrap()).unwrap();
    assert!(mesh_config.get("native_passkeys").is_none());
    let authentication = authenticate_admin(&client, &base).await;
    let admin = authentication["AccessToken"].as_str().unwrap();
    let user = authentication["User"]["Id"].as_str().unwrap();
    let context = HttpContext {
        root,
        client: &client,
        base: &base,
        admin,
    };
    let device = DeviceIdentity::generate().unwrap();
    let mut endpoint = PqcEndpoint::client(&device).await.unwrap();
    let request = device_request(&device, "Actual receiver phone");
    let code = request.to_code().unwrap();
    assert_device_request_preview(&context, &code).await;
    let approved = expect_http(
        &client,
        &base,
        "POST",
        "/Bluefin/Accounts/Mesh/Invite",
        admin,
        json!({"intent":"device_approval","deviceRequest":code,
            "lifetimeSeconds":300,"includeImages":false}),
        200,
    )
    .await;
    let invitation = approval_invite(&approved, &request);
    let address = invitation.server_address();
    let (enroll, receipt) = enroll_approved_receiver(&endpoint, &address, &invitation, user).await;
    let session = receipt["body"]["session"]["id"].as_str().unwrap();

    // A connected device can preview and explicitly approve the next device
    // over the same authenticated tunnel. No HTTP token or server URL crosses
    // into the receiving device's request or enrollment protocol.
    let second_device = DeviceIdentity::generate().unwrap();
    let second_endpoint = PqcEndpoint::client(&second_device).await.unwrap();
    let (second_enroll, second_receipt) = approve_second_receiver(
        &endpoint,
        &address,
        session,
        &second_device,
        &second_endpoint,
        user,
    )
    .await;
    let second_session = second_receipt["body"]["session"]["id"].as_str().unwrap();

    endpoint.close().await;
    endpoint = PqcEndpoint::client(&device).await.unwrap();
    assert_eq!(me(&endpoint, &address, session).await["Id"], user);
    assert_eq!(rpc(&endpoint, &address, &enroll).await, receipt);
    check_library_and_media(root, &client, &base, admin, &endpoint, &address, session).await;
    restart_process(&context, &mut process).await;
    assert_eq!(me(&endpoint, &address, session).await["Id"], user);
    assert_eq!(
        me(&second_endpoint, &address, second_session).await["Id"],
        user
    );
    assert_eq!(rpc(&endpoint, &address, &enroll).await, receipt);
    assert_eq!(
        rpc(&second_endpoint, &address, &second_enroll).await,
        second_receipt
    );
    assert_approved_device_records(&context, session).await;

    let revoked = revoke(&endpoint, &address, session).await;
    assert_eq!(revoke(&endpoint, &address, session).await, revoked);
    denied(&endpoint, &address, session).await;
    assert_rejected(&rpc(&endpoint, &address, &enroll).await);
    assert_eq!(
        me(&second_endpoint, &address, second_session).await["Id"],
        user
    );
    assert_eq!(
        rpc(&second_endpoint, &address, &second_enroll).await,
        second_receipt
    );
    endpoint.close().await;
    second_endpoint.close().await;
    process.stop_after_lifetimes(&client, admin, 2).await;
    eprintln!(
        "actual-binary approved-device Connect passed: no native passkey profile; authenticated \
         request preview and explicit approval; wrong key and unbound bearer denied; two receivers; \
         peer-to-peer approval; exact DeviceEnroll retry; endpoint replacement; real library/media; \
         server restart; isolated idempotent revocation; zero OS/WebAuthn passkeys"
    );
}

#[path = "mesh_restore_process/standalone_peer.rs"]
mod standalone_peer;

#[path = "mesh_restore_process/local_owner.rs"]
mod local_owner;
