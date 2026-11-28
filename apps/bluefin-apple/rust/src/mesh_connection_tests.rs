use super::*;
use bluefin_mesh_connect::native::PqcEndpoint;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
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
        let server = PqcEndpoint::server(
            &DeviceIdentity::from_seed([83; 32]).unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            "bluefin/connect/1",
        )
        .await
        .unwrap();
        let config = Config::from_request(&json!({
            "relayAllowlist": [],
            "mesh": {
                "deviceSeed": hex(&[84; 32]),
                "serverAddress": server.server_address().unwrap(),
                "sessionId": "1".repeat(64),
                "apiOrigin": "https://accounts.example"
            }
        }))
        .unwrap();
        let evidence = Arc::new(Evidence {
            accepted: AtomicUsize::new(0),
            endpoints: Mutex::new(Vec::new()),
            requests: Mutex::new(HashMap::new()),
            parallel: Barrier::new(5),
            partial_response: Notify::new(),
            held_response: Notify::new(),
            release_response: Notify::new(),
        });
        let accepting = server.clone();
        let observed = evidence.clone();
        let task = tokio::spawn(async move {
            let mut channels = JoinSet::new();
            loop {
                tokio::select! {
                    Some(_) = channels.join_next(), if !channels.is_empty() => {},
                    pending = accepting.incoming() => {
                        let Ok(pending) = pending else { break; };
                        let evidence = observed.clone();
                        channels.spawn(async move {
                            let Ok(mut connection) = pending.authenticate().await else { return; };
                            evidence.accepted.fetch_add(1, Ordering::SeqCst);
                            evidence.endpoints.lock().unwrap().push(connection.remote_endpoint());
                            while let Ok(request) = connection.receive::<Value>().await {
                                assert_eq!(request["body"]["session_id"], "1".repeat(64));
                                assert_eq!(request["body"]["binding"], json!(connection.binding()));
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
                                if connection.send(&json!({"version":1,"body":{"type":"response_head",
                                    "status":200,"headers":[["content-type","application/json"]]}})).await.is_err() { break; }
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
                                    "bytes":b"{\"ok\":true}".to_vec()}})).await.is_err() { break; }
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
        let (proxy_id, base) = crate::mesh_proxy::start(fixture.config.clone()).unwrap();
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
        crate::mesh_proxy::stop(proxy_id).unwrap();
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
        assert!(fetch_checked(
            &fixture.config,
            "POST",
            "/mutation",
            &[],
            Some(b"{}".to_vec()),
            false
        )
        .await
        .is_err());
        assert_eq!(
            fixture.count("/mutation"),
            1,
            "uncertain mutations must not be replayed"
        );
        assert!(fetch_checked(
            &fixture.config,
            "GET",
            "/QuickConnect/Initiate",
            &[],
            None,
            false
        )
        .await
        .is_err());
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

    // Exhaust ordinary FFI admission without involving a socket or credential.
    struct RestoreAdmission(usize);
    impl Drop for RestoreAdmission {
        fn drop(&mut self) {
            crate::ACTIVE.store(self.0, Ordering::SeqCst);
        }
    }
    let _restore = RestoreAdmission(crate::ACTIVE.swap(4, Ordering::SeqCst));
    let changed = crate::envelope(br#"{"operation":"meshNetworkChanged"}"#);
    assert_eq!(changed["ok"], true);
    assert_eq!(changed["value"]["notified"], 0);
    let suspended = crate::envelope(br#"{"operation":"meshSuspendResources"}"#);
    assert_eq!(suspended["ok"], true);
    let closed = crate::envelope(br#"{"operation":"meshCloseResources"}"#);
    assert_eq!(closed["ok"], true);
    for operation in ["meshWarmConnection", "meshRevoke", "meshBegin"] {
        let request = serde_json::to_vec(&json!({"operation":operation})).unwrap();
        assert_eq!(
            crate::envelope(&request)["error"],
            "Client busy",
            "local lifecycle exemption must not grant remote request admission"
        );
    }
}

#[test]
fn idle_suspension_preserves_downloads_and_cancelled_cleanup_keeps_endpoint_custody() {
    let _owner = TEST_OWNER.lock().unwrap();
    runtime().unwrap().block_on(async {
        pool::close_all().await.unwrap();
        let mut fixture = Fixture::new().await;
        // Use the same Api::media_fetch/Tunnel seam as offline::download,
        // including its owned loopback proxy, while the body is still pending.
        // This is the first request: its fresh channel must survive the proxy
        // runtime shutting down, without being warmed by a control request.
        let api_request = json!({
            "deviceId":"fixture-device", "userId":"fixture-user", "relayAllowlist":[],
            "mesh":{
                "deviceSeed":hex(&[84;32]), "serverAddress":fixture.config.server,
                "sessionId":fixture.config.session_id, "apiOrigin":fixture.config.origin.as_str()
            }
        });
        let (url, tunnel) = tokio::task::spawn_blocking(move || {
            let api = crate::Api::new(&api_request).unwrap();
            api.media_fetch(api.url(&["Items", "held", "Download"]).unwrap())
                .unwrap()
        })
        .await
        .unwrap();
        assert!(tunnel.is_some());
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
        assert!(fixture
            .evidence
            .endpoints
            .lock()
            .unwrap()
            .iter()
            .all(|id| id == &expected));
        pool::close_all().await.unwrap();
        fixture.stop().await;
    });
}
