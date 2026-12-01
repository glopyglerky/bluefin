//! Regression tests for relay recovery through Iroh's public endpoint API.
//! The loopback fixture never completes a relay handshake or carries application data.
//! HTTP is confined to this fixture; application relay admission is unchanged.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

use iroh::{Endpoint, EndpointAddr, RelayMode, RelayUrl, SecretKey};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    task::{JoinHandle, JoinSet},
    time::{timeout, timeout_at},
};

const RECOVERY_WINDOW: Duration = Duration::from_secs(2);

#[derive(Debug)]
enum RelayEvent {
    Rejected { attempt: usize, at: Instant },
    Held { attempt: usize },
    Closed { attempt: usize },
}

struct RelayFixture {
    url: RelayUrl,
    hold: Arc<AtomicBool>,
    events: mpsc::Receiver<RelayEvent>,
    task: Option<JoinHandle<()>>,
}

impl RelayFixture {
    async fn start(hold: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap())
            .parse()
            .unwrap();
        let hold = Arc::new(AtomicBool::new(hold));
        let sequence = Arc::new(AtomicUsize::new(0));
        let (send, events) = mpsc::channel(64);
        let mode = hold.clone();
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let (stream, _) = accepted.unwrap();
                        connections.spawn(handle_http(
                            stream, mode.clone(), sequence.clone(), send.clone(),
                        ));
                    }
                    completed = connections.join_next(), if !connections.is_empty() => {
                        completed.unwrap().unwrap();
                    }
                }
            }
        });
        Self {
            url,
            hold,
            events,
            task: Some(task),
        }
    }

    async fn endpoint(&self, seed: u8) -> Endpoint {
        Endpoint::builder(iroh::endpoint::presets::Minimal)
            .secret_key(SecretKey::from_bytes(&[seed; 32]))
            .clear_address_lookup()
            .clear_ip_transports()
            .clear_relay_transports()
            .relay_mode(RelayMode::custom([self.url.clone()]))
            .portmapper_config(iroh::endpoint::PortmapperConfig::Disabled)
            .bind()
            .await
            .unwrap()
    }

    fn start_dial(&self, endpoint: &Endpoint) -> JoinHandle<()> {
        let endpoint = endpoint.clone();
        let target = EndpointAddr::new(SecretKey::from_bytes(&[79; 32]).public())
            .with_relay_url(self.url.clone());
        tokio::spawn(async move {
            // A deliberately absent peer makes the endpoint use its sole configured relay.
            // No account, PQ application handshake, or application request is attempted.
            let _ = endpoint
                .connect(target, b"bluefin/relay-recovery-test/1")
                .await;
        })
    }

    async fn stop(mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            let _ = task.await;
        }
    }
}

impl Drop for RelayFixture {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

async fn handle_http(
    mut stream: TcpStream,
    hold: Arc<AtomicBool>,
    sequence: Arc<AtomicUsize>,
    events: mpsc::Sender<RelayEvent>,
) {
    let mut headers = Vec::new();
    let mut chunk = [0; 1024];
    while !headers.windows(4).any(|part| part == b"\r\n\r\n") {
        let count = stream.read(&mut chunk).await.unwrap_or(0);
        if count == 0 || headers.len() + count > 16 * 1024 {
            return;
        }
        headers.extend_from_slice(&chunk[..count]);
    }
    let request = String::from_utf8_lossy(&headers).to_ascii_lowercase();
    if !request.contains("\r\nupgrade: websocket\r\n") {
        // Net-report HTTP probes are not relay connection attempts.
        let _ = stream
            .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
        return;
    }

    let attempt = sequence.fetch_add(1, Ordering::SeqCst) + 1;
    if hold.load(Ordering::SeqCst) {
        let _ = events.send(RelayEvent::Held { attempt }).await;
        // Keep the TCP connection alive while withholding the WebSocket upgrade.
        // A network reset must cancel this obsolete dial, observable as EOF here.
        let mut byte = [0];
        if stream.read(&mut byte).await.unwrap_or(0) == 0 {
            let _ = events.send(RelayEvent::Closed { attempt }).await;
        }
    } else {
        let _ = stream.write_all(
            b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        ).await;
        let _ = stream.shutdown().await;
        drop(stream);
        let _ = events
            .send(RelayEvent::Rejected {
                attempt,
                at: Instant::now(),
            })
            .await;
    }
}

#[tokio::test]
async fn explicit_network_change_restarts_an_obsolete_relay_dial() {
    let mut relay = RelayFixture::start(true).await;
    let endpoint = relay.endpoint(71).await;
    let original_id = endpoint.id();
    let connecting = relay.start_dial(&endpoint);
    let first = timeout(Duration::from_secs(15), relay.events.recv())
        .await
        .unwrap()
        .unwrap();
    let first_attempt = match first {
        RelayEvent::Held { attempt } => attempt,
        event => panic!("expected a held relay upgrade, got {event:?}"),
    };

    // The host's interfaces are unchanged. This is the same public notification used
    // by the app after restored reachability or foregrounding.
    let started = Instant::now();
    let deadline = tokio::time::Instant::now() + RECOVERY_WINDOW;
    let notified = timeout_at(deadline, endpoint.network_change())
        .await
        .is_ok();
    let mut replacement = None;
    let mut obsolete_closed = false;
    while notified && (replacement.is_none() || !obsolete_closed) {
        match timeout_at(deadline, relay.events.recv()).await {
            Ok(Some(RelayEvent::Held { attempt })) if attempt > first_attempt => {
                replacement = Some(attempt);
            }
            Ok(Some(RelayEvent::Closed { attempt })) if attempt == first_attempt => {
                obsolete_closed = true;
            }
            Ok(Some(_)) => {}
            _ => break,
        }
    }
    let elapsed = started.elapsed();
    let current_id = endpoint.id();
    connecting.abort();
    let _ = connecting.await;
    endpoint.close().await;
    relay.stop().await;

    assert_eq!(
        original_id, current_id,
        "network recovery replaced the endpoint identity"
    );
    assert!(
        notified && replacement.is_some() && obsolete_closed && elapsed <= RECOVERY_WINDOW,
        "explicit network change must replace and drop the obsolete relay dial before its old \
         10-second deadline; notified={notified}, replacement={replacement:?}, obsolete_closed={obsolete_closed}, \
         observed={elapsed:?}"
    );
    eprintln!("relay pending-dial recovery: {elapsed:?}");
}

#[tokio::test]
async fn explicit_network_change_wakes_existing_relay_backoff() {
    let mut relay = RelayFixture::start(false).await;
    let endpoint = relay.endpoint(72).await;
    let original_id = endpoint.id();
    let connecting = relay.start_dial(&endpoint);
    let (last_attempt, preceding_gap) = timeout(Duration::from_secs(80), async {
        let mut previous = None;
        loop {
            if let Some(RelayEvent::Rejected { attempt, at }) = relay.events.recv().await {
                let gap = previous.map(|before| at.duration_since(before));
                previous = Some(at);
                // In the pinned 10ms, factor-2 backoff with additive jitter below 100%,
                // a preceding gap of at least 4s requires a base delay of at least 2.56s.
                // The next failure therefore waits at least 5.12s before another dial.
                if attempt >= 10 && gap.is_some_and(|gap| gap >= Duration::from_secs(4)) {
                    break (attempt, gap.unwrap());
                }
            }
        }
    })
    .await
    .expect("fixture did not reach the real relay backoff");

    relay.hold.store(true, Ordering::SeqCst);
    // Let the failed HTTP upgrade reach the actor before notifying it.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let started = Instant::now();
    let deadline = tokio::time::Instant::now() + RECOVERY_WINDOW;
    let resumed = timeout_at(deadline, async {
        endpoint.network_change().await;
        loop {
            if let Some(RelayEvent::Held { attempt }) = relay.events.recv().await
                && attempt > last_attempt
            {
                break attempt;
            }
        }
    })
    .await;
    let elapsed = started.elapsed();
    let current_id = endpoint.id();
    connecting.abort();
    let _ = connecting.await;
    endpoint.close().await;
    relay.stop().await;

    assert_eq!(
        original_id, current_id,
        "network recovery replaced the endpoint identity"
    );
    assert!(
        resumed.is_ok() && elapsed <= RECOVERY_WINDOW,
        "explicit network change must wake the existing relay actor before its old backoff; \
         last_attempt={last_attempt}, preceding_gap={preceding_gap:?}, observed={elapsed:?}"
    );
    eprintln!("relay backoff recovery: {elapsed:?}; preceding failed-dial gap: {preceding_gap:?}");
}

#[tokio::test]
async fn a_network_notification_burst_recovers_one_surviving_relay_dial() {
    use std::collections::BTreeSet;

    let mut relay = RelayFixture::start(true).await;
    let endpoint = relay.endpoint(73).await;
    let original_id = endpoint.id();
    let connecting = relay.start_dial(&endpoint);
    let first = timeout(Duration::from_secs(15), relay.events.recv())
        .await
        .unwrap()
        .unwrap();
    let first_attempt = match first {
        RelayEvent::Held { attempt } => attempt,
        event => panic!("expected a held relay upgrade, got {event:?}"),
    };

    let started = Instant::now();
    let deadline = tokio::time::Instant::now() + RECOVERY_WINDOW;
    let notified = timeout_at(deadline, async {
        for _ in 0..64 {
            endpoint.network_change().await;
        }
    })
    .await
    .is_ok();
    let mut live = BTreeSet::from([first_attempt]);
    let mut latest = first_attempt;
    let mut settled = false;
    if notified {
        loop {
            let quiet_until = std::cmp::min(
                deadline,
                tokio::time::Instant::now() + Duration::from_millis(200),
            );
            match timeout_at(quiet_until, relay.events.recv()).await {
                Ok(Some(RelayEvent::Held { attempt })) => {
                    latest = latest.max(attempt);
                    live.insert(attempt);
                }
                Ok(Some(RelayEvent::Closed { attempt })) => {
                    live.remove(&attempt);
                }
                Ok(Some(RelayEvent::Rejected { .. })) => {
                    panic!("hold-only fixture rejected a relay upgrade");
                }
                Ok(None) => break,
                Err(_) => {
                    settled = tokio::time::Instant::now() < deadline
                        && latest > first_attempt
                        && !live.contains(&first_attempt)
                        && live.len() == 1;
                    if settled || tokio::time::Instant::now() >= deadline {
                        break;
                    }
                }
            }
        }
    }
    let elapsed = started.elapsed();
    let current_id = endpoint.id();
    connecting.abort();
    let _ = connecting.await;
    endpoint.close().await;
    relay.stop().await;

    assert_eq!(
        original_id, current_id,
        "notification burst replaced the endpoint"
    );
    assert!(
        notified && settled && elapsed <= RECOVERY_WINDOW,
        "network hints must coalesce without starving the actor or leaving obsolete sockets; \
         notified={notified}, settled={settled}, latest={latest}, live={live:?}, observed={elapsed:?}"
    );
    eprintln!(
        "relay notification burst: {elapsed:?}; replacement attempts: {}",
        latest - first_attempt
    );
}

// Exercise the exact production watch helper without importing Iroh's unrelated
// upstream test-only server/ACME dependency graph.
#[path = "../../../../vendor/iroh-server-1.4.1/src/socket/transports/relay/actor/retry_signal.rs"]
mod production_retry_signal;
