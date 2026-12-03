use super::*;
use crate::native::PqcEndpoint;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    sync::{Barrier, Notify},
    task::{JoinHandle, JoinSet},
};

static TEST_OWNER: Mutex<()> = Mutex::new(());

struct Evidence {
    accepted: AtomicUsize,
    endpoints: Mutex<Vec<String>>,
    requests: Mutex<HashMap<String, usize>>,
    revocations: Mutex<Vec<Value>>,
    parallel: Barrier,
    partial_response: Notify,
    held_response: Notify,
    release_response: Notify,
}
struct Fixture {
    server: PqcEndpoint,
    task: JoinHandle<()>,
    config: Config,
    evidence: Arc<Evidence>,
}
impl Fixture {
    async fn new() -> Self {
        Self::with_handshake_delay(Duration::ZERO).await
    }

    async fn with_handshake_delay(handshake_delay: Duration) -> Self {
        let server = PqcEndpoint::server(
            &DeviceIdentity::from_seed([83; 32]).unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            "bluefin/connect/1",
        )
        .await
        .unwrap();
        let config = Config::admit(&json!({
            "relayAllowlist": [],
            "mesh": {
                "deviceSeed": hex(&[84; 32]),
                "serverAddress": server.server_address().unwrap(),
                "sessionId": hex(&random().unwrap()),
                "apiOrigin": "https://accounts.example"
            }
        }))
        .unwrap();
        let evidence = Arc::new(Evidence {
            accepted: AtomicUsize::new(0),
            endpoints: Mutex::new(Vec::new()),
            requests: Mutex::new(HashMap::new()),
            revocations: Mutex::new(Vec::new()),
            parallel: Barrier::new(5),
            partial_response: Notify::new(),
            held_response: Notify::new(),
            release_response: Notify::new(),
        });
        let accepting = server.clone();
        let observed = evidence.clone();
        let session_id = config.session_id.clone();
        let task = tokio::spawn(async move {
            let mut channels = JoinSet::new();
            loop {
                tokio::select! {
                    Some(_) = channels.join_next(), if !channels.is_empty() => {},
                    pending = accepting.incoming() => {
                        let Ok(pending) = pending else { break; };
                        let evidence = observed.clone();
                        let session_id = session_id.clone();
                        channels.spawn(async move {
                            if !handshake_delay.is_zero() {
                                tokio::time::sleep(handshake_delay).await;
                            }
                            let Ok(mut connection) = pending.authenticate().await else { return; };
                            evidence.accepted.fetch_add(1, Ordering::SeqCst);
                            evidence.endpoints.lock().unwrap().push(connection.remote_endpoint());
                            while let Ok(request) = connection.receive::<Value>().await {
                                assert_eq!(request["body"]["session_id"], session_id);
                                assert_eq!(request["body"]["binding"], json!(connection.binding()));
                                if request["body"]["type"] == "revoke_session" {
                                    evidence.revocations.lock().unwrap().push(request.clone());
                                    connection.send(&json!({"version":1,"body":{"type":"session_revoked",
                                        "session_id":session_id,"request_id":request["body"]["request_id"]}})).await.unwrap();
                                    continue;
                                }
                                let path = request["body"]["request"]["path"].as_str().unwrap().to_owned();
                                let attempt = {
                                    let mut requests = evidence.requests.lock().unwrap();
                                    let count = requests.entry(path.clone()).or_default();
                                    *count += 1;
                                    *count
                                };
                                if path == "/parallel" { evidence.parallel.wait().await; }
                                if path == "/mutation" || path == "/QuickConnect/Initiate" || (path == "/Items/retry" && attempt == 1) {
                                    connection.abort();
                                    break;
                                }
                                if path == "/badframe" {
                                    let _ = connection.send(&json!({"version":2,"body":{"type":"response_end"}})).await;
                                    break;
                                }
                                let image=path.contains("/Images/");
                                if path.starts_with("/Bluefin/TV/v1/media/") && ["/1", "/2", "/3"].iter().any(|suffix| path.ends_with(suffix)) {
                                    // /1 lies about length, /2 omits it, /3 is exactly one bounded chunk.
                                    let headers = if path.ends_with("/1") { json!([["content-type","video/mp2t"],["content-length","1"]]) }
                                        else { json!([["content-type","video/mp2t"]]) };
                                    if connection.send(&json!({"version":1,"body":{"type":"response_head","status":200,"headers":headers}})).await.is_err(){break;}
                                    for _ in 0..if path.ends_with("/3") {1}else{3} {
                                        if connection.send(&json!({"version":1,"body":{"type":"response_chunk","bytes":vec![7u8;8192]}})).await.is_err(){break;}
                                    }
                                    let _=connection.send(&json!({"version":1,"body":{"type":"response_end"}})).await;
                                    continue;
                                }
                                if connection.send(&json!({"version":1,"body":{"type":"response_head",
                                    "status":200,"headers":[["content-type",if image{"image/png"}else{"application/json"}]]}})).await.is_err() { break; }
                                if path == "/cancel" {
                                    evidence.partial_response.notify_one();
                                    // The request owner cancels after receiving the head. Its
                                    // lease must close this channel, not cache unread response bytes.
                                    assert!(connection.receive::<Value>().await.is_err());
                                    break;
                                }
                                if path == "/held" || path == "/Items/held/Download" {
                                    evidence.held_response.notify_one();
                                    evidence.release_response.notified().await;
                                }
                                if connection.send(&json!({"version":1,"body":{"type":"response_chunk",
                                    "bytes":if image{b"fixture-image".to_vec()}else{b"{\"ok\":true}".to_vec()}}})).await.is_err() { break; }
                                if connection.send(&json!({"version":1,"body":{"type":"response_end"}})).await.is_err() { break; }
                            }
                        });
                    }
                }
            }
            channels.abort_all();
            while channels.join_next().await.is_some() {}
        });
        Self {
            server,
            task,
            config,
            evidence,
        }
    }
    fn count(&self, path: &str) -> usize {
        self.evidence
            .requests
            .lock()
            .unwrap()
            .get(path)
            .copied()
            .unwrap_or(0)
    }
    async fn stop(&mut self) {
        self.server.close().await;
        let _ = (&mut self.task).await;
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[test]
fn foreground_warmup_survives_delayed_pq_handshake() {
    let _owner = TEST_OWNER.lock().unwrap();
    runtime().unwrap().block_on(async {
        pool::close_all().await.unwrap();
        // A working cellular path may take longer than the old 10-second
        // health budget to finish QUIC and the pinned inner PQ handshake.
        let handshake_delay = Duration::from_secs(12);
        let mut fixture = Fixture::with_handshake_delay(handshake_delay).await;
        let request = json!({
            "operation":"meshWarmConnection",
            "relayAllowlist":[], "meshOwner":hex(&fixture.config.owner_stamp().unwrap()),
            "mesh":{
                "deviceSeed":hex(&[84;32]), "serverAddress":fixture.config.server,
                "sessionId":fixture.config.session_id, "apiOrigin":fixture.config.origin.as_str()
            }
        });
        let started = std::time::Instant::now();
        let result = tokio::task::spawn_blocking(move || crate::account::call(&request))
            .await
            .unwrap()
            .unwrap();
        let elapsed = started.elapsed();
        let accepted = fixture.evidence.accepted.load(Ordering::SeqCst);
        let pings = fixture.count("/System/Ping");
        pool::close_all().await.unwrap();
        fixture.stop().await;

        eprintln!(
            "mesh_warmup delayed_handshake_ms={} elapsed_ms={} accepted_channels={} pings={} result={}",
            handshake_delay.as_millis(),
            elapsed.as_millis(),
            accepted,
            pings,
            result
        );
        assert_eq!(
            result["connected"], true,
            "foreground recovery must let a valid delayed PQ handshake finish"
        );
        assert!(elapsed >= handshake_delay);
        assert_eq!(accepted, 1, "recovery must finish the original connection");
        assert_eq!(pings, 1, "the health probe must not be replayed");
    });
}

#[test]
fn foreground_requests_reuse_pq_channels_and_recover_without_replaying_mutations() {
    let _owner = TEST_OWNER.lock().unwrap();
    runtime().unwrap().block_on(async {
        pool::close_all().await.unwrap();
        let mut fixture = Fixture::new().await;
        for sample in ["cold", "warm"] {
            // Production reconstructs this identity from Keychain for each call.
            let mut config = fixture.config.clone();
            config.identity = DeviceIdentity::from_seed([84; 32]).unwrap();
            let start = std::time::Instant::now();
            let response = fetch_checked(&config, "GET", "/ready", &[], None, false)
                .await
                .unwrap();
            eprintln!(
                "mesh_loopback sample={sample} elapsed_us={} accepted_channels={}",
                start.elapsed().as_micros(),
                fixture.evidence.accepted.load(Ordering::SeqCst)
            );
            assert_eq!(
                serde_json::from_slice::<Value>(&response.bytes).unwrap(),
                json!({"ok":true})
            );
        }
        assert_eq!(
            fixture.evidence.accepted.load(Ordering::SeqCst),
            1,
            "complete requests should reuse their authenticated PQ channel"
        );
        let entrypoint_session = json!({
            "operation":"meshRequest", "method":"GET",
            "url":"https://accounts.example/Items/entrypoint",
            "relayAllowlist":[], "meshOwner":hex(&fixture.config.owner_stamp().unwrap()),
            "mesh":{
                "deviceSeed":hex(&[84;32]), "serverAddress":fixture.config.server,
                "sessionId":fixture.config.session_id, "apiOrigin":fixture.config.origin.as_str()
            }
        });
        let response = tokio::task::spawn_blocking({
            let request = entrypoint_session.clone();
            move || crate::account::call(&request)
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(response, json!({"ok":true}));
        assert_eq!(fixture.count("/Items/entrypoint"), 1);
        let mut foreign = entrypoint_session.clone();
        foreign["url"] = json!("https://other.example/Items/entrypoint");
        assert!(
            tokio::task::spawn_blocking(move || crate::account::call(&foreign))
                .await
                .unwrap()
                .is_err()
        );
        assert_eq!(
            fixture.count("/Items/entrypoint"),
            1,
            "the shipped JSON entrypoint refuses a foreign origin before any application send"
        );
        let healthy = tokio::task::spawn_blocking(move || {
            let mut request = entrypoint_session;
            request["operation"] = json!("meshWarmConnection");
            crate::account::call(&request)
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(healthy["connected"], true);
        assert_eq!(fixture.count("/System/Ping"), 1);

        assert_eq!(pool::network_changed().await, 1);
        fetch_checked(&fixture.config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();
        assert_eq!(
            fixture.evidence.accepted.load(Ordering::SeqCst),
            1,
            "a path notification must not discard a healthy connection"
        );

        // The actual loopback media adapter shares the process endpoint and
        // complete channels; destroying its short-lived runtime cannot stop it.
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (proxy_id, base) = crate::account::mesh_proxy::start(fixture.config.clone()).unwrap();
        let url = Url::parse(&format!("{base}/Items/fixture/Download")).unwrap();
        let port = url.port().unwrap();
        let mut local = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let request = format!(
            "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n",
            url.path()
        );
        local.write_all(request.as_bytes()).await.unwrap();
        let mut bytes = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), local.read_to_end(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        assert!(bytes.starts_with(b"HTTP/1.1 200"));
        assert!(bytes.ends_with(b"{\"ok\":true}"));
        crate::account::mesh_proxy::stop(proxy_id).unwrap();
        fetch_checked(&fixture.config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();
        assert_eq!(
            fixture.evidence.accepted.load(Ordering::SeqCst),
            1,
            "media completion and proxy shutdown must preserve the shared channel"
        );

        let parallel_start = std::time::Instant::now();
        let mut concurrent = JoinSet::new();
        for _ in 0..5 {
            let config = fixture.config.clone();
            concurrent.spawn(async move {
                fetch_checked(&config, "GET", "/parallel", &[], None, false).await
            });
        }
        tokio::time::timeout(Duration::from_secs(20), async {
            while let Some(result) = concurrent.join_next().await {
                assert_eq!(result.unwrap().unwrap().status, 200);
            }
        })
        .await
        .expect("five callers must not queue behind one framed response");
        assert_eq!(fixture.count("/parallel"), 5);
        eprintln!(
            "mesh_loopback concurrent_requests=5 elapsed_us={} accepted_channels={}",
            parallel_start.elapsed().as_micros(),
            fixture.evidence.accepted.load(Ordering::SeqCst)
        );

        fetch_checked(&fixture.config, "GET", "/Items/retry", &[], None, false)
            .await
            .unwrap();
        assert_eq!(
            fixture.count("/Items/retry"),
            2,
            "a lost read may redial once"
        );
        assert!(
            fetch_checked(
                &fixture.config,
                "POST",
                "/mutation",
                &[],
                Some(b"{}".to_vec()),
                false
            )
            .await
            .is_err()
        );
        assert_eq!(
            fixture.count("/mutation"),
            1,
            "uncertain mutations must not be replayed"
        );
        assert!(
            fetch_checked(
                &fixture.config,
                "GET",
                "/QuickConnect/Initiate",
                &[],
                None,
                false
            )
            .await
            .is_err()
        );
        assert_eq!(
            fixture.count("/QuickConnect/Initiate"),
            1,
            "a GET is not automatically safe to replay"
        );
        assert!(
            fetch_checked(&fixture.config, "GET", "/badframe", &[], None, false)
                .await
                .is_err()
        );
        assert_eq!(
            fixture.count("/badframe"),
            1,
            "malformed responses are not transient network failures"
        );
        fetch_checked(&fixture.config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();

        let accepted = fixture.evidence.accepted.load(Ordering::SeqCst);
        let mut refused = fixture.config.clone();
        refused.server.direct_addresses.clear();
        refused.server.relay_urls = vec!["https://not-admitted.invalid/".into()];
        assert!(matches!(
            fetch_checked(&refused, "GET", "/ready", &[], None, false).await,
            Err(pool::Failure::Transport(MeshError::RelayNotAllowed))
        ));
        assert_eq!(
            fixture.evidence.accepted.load(Ordering::SeqCst),
            accepted,
            "cached channels cannot bypass current relay-route admission"
        );

        let mut wrong_pin = fixture.config.clone();
        wrong_pin.server.server_certificate_sha256 = [99; 32];
        assert!(matches!(
            fetch_checked(&wrong_pin, "GET", "/ready", &[], None, false).await,
            Err(pool::Failure::Transport(MeshError::Authentication))
        ));
        fetch_checked(&fixture.config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();

        let expected = hex(&fixture.config.identity.listener_endpoint_id().unwrap());
        assert!(
            fixture
                .evidence
                .endpoints
                .lock()
                .unwrap()
                .iter()
                .all(|id| id == &expected),
            "control concurrency must retain one protected endpoint identity"
        );
        // More discarded pairing/revocation identities than the owner bound
        // must evict idle owners, while every fresh request still proves its key.
        for seed in 100..117 {
            let mut config = fixture.config.clone();
            config.identity = DeviceIdentity::from_seed([seed; 32]).unwrap();
            assert_eq!(
                fetch_checked(&config, "GET", "/ready", &[], None, false)
                    .await
                    .unwrap()
                    .status,
                200
            );
        }
        pool::close_all().await.unwrap();
        fixture.stop().await;
    });
}

#[test]
fn cancelled_response_and_retired_generation_cannot_reenter_the_pool() {
    let _owner = TEST_OWNER.lock().unwrap();
    runtime().unwrap().block_on(async {
        pool::close_all().await.unwrap();
        let mut fixture = Fixture::new().await;
        let config = fixture.config.clone();
        let pending = tokio::spawn(async move {
            fetch_checked(&config, "GET", "/cancel", &[], None, false).await
        });
        tokio::time::timeout(
            Duration::from_secs(10),
            fixture.evidence.partial_response.notified(),
        )
        .await
        .unwrap();
        pending.abort();
        assert!(matches!(pending.await,Err(error) if error.is_cancelled()));
        fetch_checked(&fixture.config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();
        assert_eq!(
            fixture.evidence.accepted.load(Ordering::SeqCst),
            2,
            "an incomplete response must be replaced, never reused"
        );

        pool::close_all().await.unwrap();
        let accepted = fixture.evidence.accepted.load(Ordering::SeqCst);
        assert!(matches!(
            fetch_checked(&fixture.config, "GET", "/ready", &[], None, false).await,
            Err(pool::Failure::Retired)
        ));
        assert_eq!(
            fixture.evidence.accepted.load(Ordering::SeqCst),
            accepted,
            "late requests from the old foreground generation cannot recreate an endpoint"
        );
        fixture.config.generation = pool::generation();
        fetch_checked(&fixture.config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();
        let expected = hex(&fixture.config.identity.listener_endpoint_id().unwrap());
        assert!(
            fixture
                .evidence
                .endpoints
                .lock()
                .unwrap()
                .iter()
                .all(|id| id == &expected),
            "foreground restoration must retain the endpoint identity"
        );
        pool::close_all().await.unwrap();
        fixture.stop().await;
    });
}

#[test]
fn idle_suspension_preserves_downloads_and_cancelled_cleanup_keeps_endpoint_custody() {
    let _owner = TEST_OWNER.lock().unwrap();
    runtime().unwrap().block_on(async {
        pool::close_all().await.unwrap();
        let mut fixture = Fixture::new().await;
        // Use the shared media adapter underlying native desktop and Apple.
        // This is the first request: its fresh channel must survive the proxy
        // runtime shutting down, without being warmed by a control request.
        let api_request = json!({
            "deviceId":"fixture-device", "userId":"fixture-user", "relayAllowlist":[],
            "meshOwner":hex(&fixture.config.owner_stamp().unwrap()),
            "mesh":{
                "deviceSeed":hex(&[84;32]), "serverAddress":fixture.config.server,
                "sessionId":fixture.config.session_id, "apiOrigin":fixture.config.origin.as_str()
            }
        });
        let (url, tunnel) = tokio::task::spawn_blocking(move || {
            let proxy = crate::account::MediaProxy::start(&api_request).unwrap();
            let target = Url::parse("https://accounts.example/Items/held/Download").unwrap();
            (proxy.url(&target).unwrap(), proxy)
        })
        .await
        .unwrap();
        let pending = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let port = url.port().unwrap();
            let mut local = tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .unwrap();
            let request = format!(
                "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n",
                url.path()
            );
            local.write_all(request.as_bytes()).await.unwrap();
            let mut bytes = Vec::new();
            local.read_to_end(&mut bytes).await.unwrap();
            bytes
        });
        tokio::time::timeout(
            Duration::from_secs(10),
            fixture.evidence.held_response.notified(),
        )
        .await
        .unwrap();
        let mut idle_config = fixture.config.clone();
        idle_config.identity = DeviceIdentity::from_seed([85; 32]).unwrap();
        fetch_checked(&idle_config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();
        let generation = pool::generation();
        let suspended = tokio::task::spawn_blocking(|| call(&json!({}), "meshSuspendResources"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            suspended["retired"], 1,
            "suspend retires the idle endpoint while keeping the owned download proxy and lease"
        );
        assert_eq!(pool::generation(), generation);
        fixture.evidence.release_response.notify_one();
        let bytes = pending.await.unwrap();
        assert!(bytes.starts_with(b"HTTP/1.1 200"));
        assert!(bytes.ends_with(b"{\"ok\":true}"));
        tokio::task::spawn_blocking(move || drop(tunnel))
            .await
            .unwrap();
        fetch_checked(&fixture.config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();
        assert_eq!(fixture.evidence.accepted.load(Ordering::SeqCst), 2);
        fetch_checked(&idle_config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();
        assert_eq!(
            fixture.evidence.accepted.load(Ordering::SeqCst),
            3,
            "a saved Config remains valid after its idle endpoint was suspended"
        );

        // Hold the real endpoint owner at a close boundary, then cancel the UI
        // cleanup caller. Neither cancellation nor a second cleanup may release
        // the stable identity while the first owner has not actually stopped.
        let locked = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let identity = fixture.config.identity.clone();
        let held_locked = locked.clone();
        let held_release = release.clone();
        let holder = tokio::spawn(async move {
            pool::hold_endpoint_for_test(&identity, held_locked, held_release).await;
        });
        locked.notified().await;
        let previous = pool::generation();
        let cleanup = tokio::spawn(pool::close_all());
        tokio::time::timeout(Duration::from_secs(10), async {
            while pool::generation() == previous {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        cleanup.abort();
        assert!(matches!(cleanup.await,Err(error) if error.is_cancelled()));
        let second_cleanup = tokio::spawn(pool::close_all());
        let mut current = fixture.config.clone();
        current.generation = pool::generation();
        let accepted = fixture.evidence.accepted.load(Ordering::SeqCst);
        assert!(matches!(
            fetch_checked(&current, "GET", "/ready", &[], None, false).await,
            Err(pool::Failure::Busy)
        ));
        assert_eq!(fixture.evidence.accepted.load(Ordering::SeqCst), accepted);
        release.notify_one();
        holder.await.unwrap();
        second_cleanup.await.unwrap().unwrap();
        assert!(matches!(
            fetch_checked(&fixture.config, "GET", "/ready", &[], None, false).await,
            Err(pool::Failure::Retired)
        ));
        fixture.config.generation = pool::generation();
        fetch_checked(&fixture.config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();
        assert_eq!(
            fixture.evidence.accepted.load(Ordering::SeqCst),
            accepted + 1
        );
        pool::close_all().await.unwrap();
        fixture.stop().await;
    });
}

#[test]
fn a_read_waits_for_idle_retirement_without_duplicate_endpoint_registration() {
    let _owner = TEST_OWNER.lock().unwrap();
    runtime().unwrap().block_on(async {
        pool::close_all().await.unwrap();
        let mut fixture = Fixture::new().await;
        fetch_checked(&fixture.config, "GET", "/ready", &[], None, false)
            .await
            .unwrap();
        let generation = pool::generation();
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let waiting = Arc::new(Notify::new());
        pool::pause_retirement_for_test(
            &fixture.config.identity,
            started.clone(),
            release.clone(),
            waiting.clone(),
        );
        let suspension = tokio::spawn(pool::suspend_idle());
        tokio::time::timeout(Duration::from_secs(10), started.notified())
            .await
            .unwrap();
        let config = fixture.config.clone();
        let request =
            tokio::spawn(
                async move { fetch_checked(&config, "GET", "/ready", &[], None, false).await },
            );
        tokio::time::timeout(Duration::from_secs(10), waiting.notified())
            .await
            .unwrap();
        assert_eq!(
            fixture.evidence.accepted.load(Ordering::SeqCst),
            1,
            "a request cannot dial while the old endpoint still owns its stable identity"
        );
        release.notify_one();
        assert_eq!(suspension.await.unwrap().unwrap(), 1);
        assert_eq!(
            request.await.unwrap().unwrap().status,
            200,
            "an unsent read should wait for idle cleanup without failing the download"
        );
        assert_eq!(pool::generation(), generation);
        assert_eq!(fixture.evidence.accepted.load(Ordering::SeqCst), 2);
        let expected = hex(&fixture.config.identity.listener_endpoint_id().unwrap());
        assert!(
            fixture
                .evidence
                .endpoints
                .lock()
                .unwrap()
                .iter()
                .all(|id| id == &expected)
        );
        pool::close_all().await.unwrap();
        fixture.stop().await;
    });
}

#[test]
fn saved_onboarding_replays_only_exact_requests_after_transport_loss() {
    let _owner = TEST_OWNER.lock().unwrap();
    runtime().unwrap().block_on(async {
        pool::close_all().await.unwrap();
        let server=PqcEndpoint::server(&DeviceIdentity::from_seed([31;32]).unwrap(),
            "127.0.0.1:0".parse().unwrap(),vec![],"bluefin/connect/1").await.unwrap();
        let address=server.server_address().unwrap();
        let device=DeviceIdentity::from_seed([32;32]).unwrap();
        let observations=Arc::new(Mutex::new(Vec::<(Value,[u8;32],Vec<u8>,String)>::new()));
        let incoming=Arc::new(AtomicUsize::new(0));
        let observed=observations.clone();let accepted=incoming.clone();let listening=server.clone();
        let task=tokio::spawn(async move {
            let mut channels=JoinSet::new();
            loop { tokio::select! {
                Some(_) = channels.join_next(), if !channels.is_empty()=>{},
                pending=listening.incoming()=>{
                    let Ok(pending)=pending else {break;};
                    accepted.fetch_add(1,Ordering::SeqCst);
                    let observed=observed.clone();
                    channels.spawn(async move {
                        let Ok(mut channel)=pending.authenticate().await else {return;};
                        let Ok(request)=channel.receive::<Value>().await else {return;};
                        let id=request["body"]["request_id"][0].as_u64().unwrap();
                        let attempt={
                            let mut recorded=observed.lock().unwrap();
                            let attempt=recorded.iter().filter(|entry|entry.0["body"]["request_id"][0]==id).count()+1;
                            recorded.push((request.clone(),channel.binding(),channel.peer_device().unwrap().public_key().to_vec(),channel.remote_endpoint()));
                            attempt
                        };
                        if (matches!(id, 1 | 2 | 3 | 6) && attempt==1) || id==5 {channel.abort();return;}
                        let response=if id==4 {json!({"version":1,"body":{"type":"error","request_id":request["body"]["request_id"],"code":"denied"}})}
                            else {json!({"version":1,"body":{"type":"fixture_receipt","request_id":request["body"]["request_id"]}})};
                        let _=channel.send(&response).await;
                        channel.close().await;
                    });
                }
            }}
            channels.abort_all();
            while channels.join_next().await.is_some() {}
        });
        struct StopTask(JoinHandle<()>);
        impl Drop for StopTask {fn drop(&mut self){self.0.abort();}}
        let task=StopTask(task);
        let invite=crate::ConnectInvite {
            authority_id:[1;32],authority_generation:1,authority_epoch:[2;32],
            endpoint_id:address.endpoint_id,server_certificate_sha256:address.server_certificate_sha256,
            invitation_id:[3;32],secret:[4;32],expires_at_unix_ms:u64::MAX,
            service:address.service.clone(),intent:crate::InviteIntent::Login,account_hint:None,
            relay_urls:address.relay_urls.clone(),direct_addresses:address.direct_addresses.clone(),
        };
        let begin=Request::Begin{request_id:[1;32],invitation:invite.clone(),device_public_key:device.public_key(),device_label:"Native retry test".into(),account_name:None};
        begin.validate().unwrap();
        let finish=Request::Finish{request_id:[2;32],challenge_id:"a".repeat(64),passkey_response:json!({"type":"public-key","response":{}}),
            device_signature:device.sign(b"bluefin-mesh-device-v1:retry-test").unwrap()};
        finish.validate().unwrap();
        let mut approved = invite.clone();
        approved.intent = crate::InviteIntent::DeviceApproval;
        approved.account_hint = Some([9; 32]);
        let enrollment = Request::DeviceEnroll { request_id: [6; 32], invitation: approved,
            device_label: "Approved native retry".into() };
        enrollment.validate().unwrap();
        let messages=[serde_json::to_value(Envelope::new(begin)).unwrap(),serde_json::to_value(Envelope::new(finish)).unwrap(),
            json!({"version":1,"body":{"type":"status","request_id":vec![3u8;32],"handle":"b".repeat(64)}}),
            serde_json::to_value(Envelope::new(enrollment)).unwrap()];
        for message in &messages {
            assert!(onboarding_retry_allowed(message));
            let result=exchange(&json!({}),&device,&address,message).await.unwrap();
            assert_eq!(result["body"]["request_id"],message["body"]["request_id"]);
            let recorded=observations.lock().unwrap();
            let attempts:Vec<_>=recorded.iter().filter(|entry|entry.0["body"]["request_id"]==message["body"]["request_id"]).collect();
            assert_eq!(attempts.len(),2);
            assert_eq!(&attempts[0].0,message);assert_eq!(&attempts[1].0,message,"retry does not regenerate a proof, credential, or request ID");
            assert_ne!(attempts[0].1,attempts[1].1,"each attempt proves a fresh PQ channel binding");
            assert_eq!(attempts[0].2,device.public_key());assert_eq!(attempts[1].2,device.public_key());
            assert_eq!(attempts[0].3,attempts[1].3,"recovery retains the protected iroh endpoint identity");
        }
        let denied=serde_json::to_value(Envelope::new(Request::Begin{request_id:[4;32],invitation:invite,device_public_key:device.public_key(),device_label:"Denied".into(),account_name:None})).unwrap();
        assert_eq!(exchange(&json!({}),&device,&address,&denied).await.unwrap()["body"]["code"],"denied");
        let password=serde_json::to_value(Envelope::new(crate::protocol::PasskeyOptionsRequest::new([5;32],"a".repeat(64),Some("ephemeral fixture password")))).unwrap();
        assert!(!onboarding_retry_allowed(&password));
        assert!(exchange(&json!({}),&device,&address,&password).await.is_err());
        for id in [4,5] {assert_eq!(observations.lock().unwrap().iter().filter(|entry|entry.0["body"]["request_id"][0]==id).count(),1,"denials and password requests are never replayed");}
        let before=incoming.load(Ordering::SeqCst);let count=observations.lock().unwrap().len();
        let mut wrong_pin=address.clone();wrong_pin.server_certificate_sha256=[99;32];
        assert!(exchange(&json!({}),&device,&wrong_pin,&messages[0]).await.is_err());
        assert_eq!(incoming.load(Ordering::SeqCst),before+1,"pin rejection is not a transient network failure");
        assert_eq!(observations.lock().unwrap().len(),count,"no application request may cross an unproved pin");
        for error in [MeshError::Authentication,MeshError::Crypto,MeshError::InvalidMessage,MeshError::RelayNotAllowed,MeshError::ServiceMismatch] {
            assert!(!pool::Failure::Transport(error).transport_retry());
        }
        pool::close_all().await.unwrap();server.close().await;drop(task);
    });
}

#[test]
fn tv_lease_decoder_reads_only_through_the_captured_pq_account_and_retires() {
    let _owner = TEST_OWNER.lock().unwrap();
    let runtime = runtime().unwrap();
    runtime.block_on(pool::close_all()).unwrap();
    let mut fixture = runtime.block_on(Fixture::new());
    let session = crate::account::SessionConnection::captured(fixture.config.clone());
    let path = format!("/Bluefin/TV/v1/media/{}/0", "a".repeat(64));
    let target = Url::parse(&format!("https://accounts.example{path}")).unwrap();
    let proxy = session.tv_media_proxy(&target, Some(8192)).unwrap();
    let local = proxy.url(&target).unwrap();
    let result = runtime.block_on(async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", local.port().unwrap()))
            .await
            .unwrap();
        socket
            .write_all(
                format!(
                    "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
                    local.path(),
                    local.port().unwrap()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut bytes = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), socket.read_to_end(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        bytes
    });
    assert!(result.starts_with(b"HTTP/1.1 200"));
    assert!(result.ends_with(b"{\"ok\":true}\r\n0\r\n\r\n"));
    assert_eq!(fixture.count(&path), 1);
    assert!(
        proxy
            .url(&Url::parse(&format!("https://elsewhere.example{path}")).unwrap())
            .is_err()
    );
    close_resources().unwrap();
    let count = fixture.evidence.accepted.load(Ordering::SeqCst);
    assert!(session.media_proxy().is_err());
    assert!(
        runtime
            .block_on(tokio::net::TcpStream::connect((
                "127.0.0.1",
                local.port().unwrap()
            )))
            .is_err()
    );
    assert_eq!(fixture.evidence.accepted.load(Ordering::SeqCst), count);
    drop(proxy);
    runtime.block_on(fixture.stop());
}

#[test]
fn tv_decoder_response_budget_is_enforced_without_trusting_content_length() {
    let _owner = TEST_OWNER.lock().unwrap();
    let runtime = runtime().unwrap();
    runtime.block_on(pool::close_all()).unwrap();
    let mut fixture = runtime.block_on(Fixture::new());
    let session = crate::account::SessionConnection::captured(fixture.config.clone());
    let root = format!(
        "https://accounts.example/Bluefin/TV/v1/media/{}/0",
        "a".repeat(64)
    );
    let target = Url::parse(&root).unwrap();
    let proxy = session.tv_media_proxy(&target, Some(8192)).unwrap();
    for resource in [1, 2, 3] {
        let target = Url::parse(&root.replace("/0", &format!("/{resource}"))).unwrap();
        let local = proxy.url(&target).unwrap();
        let result = runtime.block_on(async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", local.port().unwrap()))
                .await
                .unwrap();
            socket
                .write_all(
                    format!(
                        "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
                        local.path(),
                        local.port().unwrap()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            let mut bytes = Vec::new();
            tokio::time::timeout(Duration::from_secs(10), socket.read_to_end(&mut bytes))
                .await
                .unwrap()
                .unwrap();
            bytes
        });
        let header_end = result
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
            .unwrap()
            + 4;
        let headers = std::str::from_utf8(&result[..header_end]).unwrap();
        assert!(headers.contains("transfer-encoding: chunked"));
        assert!(!headers.contains("content-length"));
        assert_eq!(
            result.len() - header_end,
            8192 + 8 + if resource == 3 { 5 } else { 0 }
        );
        assert_eq!(
            result.ends_with(b"0\r\n\r\n"),
            resource == 3,
            "over-budget replies must not look complete"
        );
    }
    let other = Url::parse(&root.replace(&"a".repeat(64), &"b".repeat(64))).unwrap();
    assert!(proxy.url(&other).is_err());
    let local = proxy.url(&target).unwrap();
    let forged = local.path().replace(
        &format!("media/{}", "a".repeat(64)),
        &format!("media/{}", "b".repeat(64)),
    );
    let refused = runtime.block_on(async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", local.port().unwrap()))
            .await
            .unwrap();
        socket
            .write_all(
                format!(
                    "GET {forged} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
                    local.port().unwrap()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut bytes = Vec::new();
        socket.read_to_end(&mut bytes).await.unwrap();
        bytes
    });
    assert!(refused.starts_with(b"HTTP/1.1 403"));
    assert_eq!(fixture.count(other.path()), 0);
    proxy.close().unwrap();
    close_resources().unwrap();
    runtime.block_on(fixture.stop());
}

#[test]
fn captured_session_refuses_api_images_health_and_media_after_account_retirement() {
    let _owner = TEST_OWNER.lock().unwrap();
    let runtime = runtime().unwrap();
    runtime.block_on(pool::close_all()).unwrap();
    let mut fixture = runtime.block_on(Fixture::new());
    let session = crate::account::SessionConnection::captured(fixture.config.clone());
    let read = Url::parse("https://accounts.example/Items").unwrap();
    let image = Url::parse("https://accounts.example/Items/fixture/Images/Primary").unwrap();
    assert_eq!(session.request("GET", &read, None).unwrap()["ok"], true);
    assert_eq!(session.image(&image).unwrap(), b"fixture-image");
    assert_eq!(session.health().unwrap()["connected"], true);
    let proxy = session.media_proxy().unwrap();
    assert!(
        proxy
            .url(&Url::parse("https://different.example/Items/fixture/Download").unwrap())
            .is_err()
    );
    proxy.close().unwrap();

    close_resources().unwrap();
    let count = fixture.evidence.accepted.load(Ordering::SeqCst);
    assert!(session.request("GET", &read, None).is_err());
    assert!(session.image(&image).is_err());
    let health = session.health().unwrap();
    assert_eq!(health["connected"], false);
    assert_eq!(health["retryable"], false);
    assert!(session.media_proxy().is_err());
    assert_eq!(fixture.count("/Items"), 1);
    assert_eq!(fixture.count("/Items/fixture/Images/Primary"), 1);
    assert_eq!(fixture.count("/System/Ping"), 1);
    assert_eq!(
        fixture.evidence.accepted.load(Ordering::SeqCst),
        count,
        "queued old-session work must not acquire a fresh endpoint generation"
    );

    let mut fields = json!({"relayAllowlist":[],"mesh":{
        "deviceSeed":hex(&[84;32]),"serverAddress":fixture.server.server_address().unwrap(),
        "sessionId":fixture.config.session_id,"apiOrigin":"https://accounts.example"
    }});
    assert!(
        crate::account::SessionConnection::new(&fields).is_err(),
        "re-reading the retired grant cannot admit a fresh owner"
    );
    fields["mesh"]["sessionId"] = json!(hex(&random().unwrap()));
    let fresh = crate::account::SessionConnection::new(&fields).unwrap();
    assert_ne!(fresh.config.generation, session.config.generation);
    assert_eq!(fixture.count("/Items"), 1);
    close_resources().unwrap();
    runtime.block_on(fixture.stop());
}

#[test]
fn captured_session_keeps_application_relay_authority_for_every_transport_operation() {
    let _owner = TEST_OWNER.lock().unwrap();
    let runtime = runtime().unwrap();
    runtime.block_on(pool::close_all()).unwrap();
    let mut fixture = runtime.block_on(Fixture::new());
    let relays = vec!["https://approved-relay.example/".to_owned()];
    let fields = json!({"relayAllowlist":relays,"mesh":{
        "deviceSeed":hex(&[84;32]),"serverAddress":fixture.server.server_address().unwrap(),
        "sessionId":fixture.config.session_id,"apiOrigin":"https://accounts.example"
    }});
    let session = crate::account::SessionConnection::new(&fields).unwrap();
    let expected = RelayPolicy::allowlist(relays).unwrap();
    assert_eq!(session.config.relay_policy, expected);
    let proxy = session.media_proxy().unwrap();
    assert_eq!(proxy.config.relay_policy, expected);
    let mut hinted = fixture.config.server.clone();
    hinted.direct_addresses.clear();
    hinted.relay_urls = vec!["https://invitation-only.example/".into()];
    assert!(
        session
            .config
            .relay_policy
            .validate_server_address(&hinted)
            .is_err()
    );
    proxy.close().unwrap();

    // Retirement stops each real operation before it can contact any relay.
    // This test checks ownership, not external relay availability.
    close_resources().unwrap();
    let read = Url::parse("https://accounts.example/Items").unwrap();
    let image = Url::parse("https://accounts.example/Items/fixture/Images/Primary").unwrap();
    assert!(session.request("GET", &read, None).is_err());
    assert!(session.image(&image).is_err());
    assert_eq!(session.health().unwrap()["connected"], false);
    assert!(session.media_proxy().is_err());
    assert_eq!(session.config.relay_policy, expected);
    assert_eq!(fixture.evidence.accepted.load(Ordering::SeqCst), 0);
    runtime.block_on(fixture.stop());
}

fn owner_fields(fixture: &Fixture) -> Value {
    json!({"relayAllowlist":[], "meshOwner":hex(&fixture.config.owner_stamp().unwrap()),
        "mesh":{"deviceSeed":hex(&[84;32]), "serverAddress":fixture.config.server,
            "sessionId":fixture.config.session_id, "apiOrigin":fixture.config.origin.as_str()}})
}

#[test]
fn deferred_serialized_account_work_cannot_recapture_a_retired_generation() {
    let _owner = TEST_OWNER.lock().unwrap();
    let runtime = runtime().unwrap();
    close_resources().unwrap();
    let mut fixture = runtime.block_on(Fixture::new());
    let mut fields = owner_fields(&fixture);
    fields["operation"] = json!("meshRequest");
    fields["method"] = json!("POST");
    fields["url"] = json!("https://accounts.example/Users/owner/FavoriteItems/item");
    // This is the host boundary: immutable bytes are captured before dispatch.
    let queued = serde_json::to_vec(&fields).unwrap();
    let stamp = call(&fields, "meshSessionOwner").unwrap()["owner"].clone();
    assert_eq!(stamp, fields["meshOwner"]);
    assert_eq!(fixture.evidence.accepted.load(Ordering::SeqCst), 0);

    close_resources().unwrap();
    let dispatched: Value = serde_json::from_slice(&queued).unwrap();
    let error = crate::account::call(&dispatched).unwrap_err();
    assert!(error.contains("closed app session"));
    assert!(!pool::Failure::Retired.retryable());
    assert!(call(&dispatched, "meshSessionOwner").is_err());
    assert!(call(&dispatched, "meshSessionAdmit").is_err());
    assert!(crate::account::SessionConnection::new(&dispatched).is_err());
    assert!(
        request_with_headers(
            &dispatched,
            "GET",
            &Url::parse("https://accounts.example/Items").unwrap(),
            None,
            vec![]
        )
        .is_err()
    );
    for operation in ["meshWarmConnection", "meshImage"] {
        let mut request = dispatched.clone();
        request["resource"] = json!("https://accounts.example/Items/item/Images/Primary");
        assert!(call(&request, operation).is_err());
    }
    assert!(crate::account::MediaProxy::start(&dispatched).is_err());
    assert_eq!(fixture.count("/Users/owner/FavoriteItems/item"), 0);
    assert_eq!(
        fixture.evidence.accepted.load(Ordering::SeqCst),
        0,
        "no old grant may reopen an endpoint after the deferred call is dispatched"
    );
    runtime.block_on(fixture.stop());
}

#[test]
fn process_owner_requires_the_exact_immutable_grant_binding() {
    let _owner = TEST_OWNER.lock().unwrap();
    let runtime = runtime().unwrap();
    close_resources().unwrap();
    let mut fixture = runtime.block_on(Fixture::new());
    let fields = owner_fields(&fixture);
    assert!(crate::account::SessionConnection::from_request(&fields).is_ok());
    assert_eq!(
        call(&fields, "meshSessionAdmit").unwrap()["owner"],
        fields["meshOwner"]
    );
    for field in [
        "deviceSeed",
        "sessionId",
        "apiOrigin",
        "endpoint_id",
        "server_certificate_sha256",
        "meshOwner",
    ] {
        let mut changed = fields.clone();
        match field {
            "apiOrigin" => changed["mesh"][field] = json!("https://different.example"),
            "endpoint_id" | "server_certificate_sha256" => {
                changed["mesh"]["serverAddress"][field] = json!(vec![99u8; 32])
            }
            "meshOwner" => changed[field] = json!(hex(&random().unwrap())),
            _ => changed["mesh"][field] = json!("f".repeat(64)),
        }
        assert!(
            crate::account::SessionConnection::from_request(&changed).is_err(),
            "{field}"
        );
    }
    let mut absent = fields.clone();
    absent.as_object_mut().unwrap().remove("meshOwner");
    absent["generation"] = json!(pool::generation());
    assert!(
        crate::account::SessionConnection::from_request(&absent).is_err(),
        "a caller-chosen generation is not an owner stamp"
    );
    let mut rebound = fields.clone();
    rebound["mesh"]["apiOrigin"] = json!("https://different.example");
    assert!(
        call(&rebound, "meshSessionAdmit").is_err(),
        "changing logical origin cannot mint another binding for the same grant"
    );
    let generation = fixture.config.generation;
    runtime.block_on(pool::network_changed());
    runtime.block_on(pool::suspend_idle()).unwrap();
    assert_eq!(
        call(&fields, "meshSessionOwner").unwrap()["owner"],
        fields["meshOwner"]
    );
    assert_eq!(
        Config::from_request(&fields).unwrap().generation,
        generation
    );
    assert_eq!(fixture.evidence.accepted.load(Ordering::SeqCst), 0);
    close_resources().unwrap();
    assert!(call(&rebound, "meshSessionAdmit").is_err());
    runtime.block_on(fixture.stop());
}

#[test]
fn retired_grant_cleanup_can_only_release_its_exact_receipt_and_revoke() {
    let _owner = TEST_OWNER.lock().unwrap();
    let runtime = runtime().unwrap();
    close_resources().unwrap();
    let mut fixture = runtime.block_on(Fixture::new());
    let mut fields = owner_fields(&fixture);
    fields.as_object_mut().unwrap().remove("meshOwner");
    fields["deviceId"] = json!("fixture-device");
    fields["playSessionId"] = json!("fixture-play");
    fields["playMethod"] = json!("Transcode");
    fields["liveStreamId"] = json!("fixture-live");
    close_resources().unwrap();
    let cleanup = crate::account::SessionConnection::for_playback_cleanup(&fields).unwrap();
    let encoding = Url::parse("https://accounts.example/Videos/ActiveEncodings?deviceId=fixture-device&playSessionId=fixture-play").unwrap();
    let live =
        Url::parse("https://accounts.example/LiveStreams/Close?liveStreamId=fixture-live").unwrap();
    assert_eq!(
        cleanup.request("DELETE", &encoding, None).unwrap()["ok"],
        true
    );
    assert_eq!(cleanup.request("POST", &live, None).unwrap()["ok"], true);
    let accepted = fixture.evidence.accepted.load(Ordering::SeqCst);
    let mutation = Url::parse("https://accounts.example/Users/owner/FavoriteItems/item").unwrap();
    assert!(cleanup.request("POST", &mutation, None).is_err());
    assert!(cleanup.request("GET", &encoding, None).is_err());
    assert!(
        cleanup
            .request("DELETE", &encoding, Some(Value::Null))
            .is_err()
    );
    assert!(
        cleanup
            .request_with_headers(
                "",
                "DELETE",
                &encoding,
                None,
                vec![("x-extra".into(), "value".into())]
            )
            .is_err()
    );
    let other =
        Url::parse("https://accounts.example/LiveStreams/Close?liveStreamId=other").unwrap();
    assert!(cleanup.request("POST", &other, None).is_err());
    assert!(cleanup.health().is_err());
    assert!(
        cleanup
            .image(&Url::parse("https://accounts.example/Items/item/Images/Primary").unwrap())
            .is_err()
    );
    assert!(cleanup.media_proxy().is_err());
    assert_eq!(fixture.evidence.accepted.load(Ordering::SeqCst), accepted);
    assert_eq!(fixture.count("/Users/owner/FavoriteItems/item"), 0);
    assert!(call(&fields, "meshSessionAdmit").is_err());

    fields["requestId"] = json!("a".repeat(64));
    assert!(call(&fields, "meshRevoke").unwrap().is_null());
    let revoked = fixture.evidence.revocations.lock().unwrap();
    assert_eq!(revoked.len(), 1);
    assert_eq!(revoked[0]["body"]["session_id"], fixture.config.session_id);
    assert_eq!(revoked[0]["body"]["request_id"], json!(vec![170u8; 32]));
    drop(revoked);
    assert!(
        call(&fields, "meshSessionOwner").is_err(),
        "cleanup never restores ordinary authority"
    );
    close_resources().unwrap();
    runtime.block_on(fixture.stop());
}
