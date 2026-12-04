//! Anonymous, bounded access to the portable public catalog contracts.
//!
//! This router deliberately has no account state and creates no session,
//! pairing, audio/video proxy, library mutation or playback lease. Fixed reviewed
//! full-text book editions are hash verified; provider parsing remains in Rust.
use std::{
    collections::BTreeMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::to_bytes,
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use bluefin_catalog::{
    external_sources, external_sources_http::ExternalSourceClient, free_libraries,
    free_libraries_http::FreeLibraryClient, public_live, sports,
};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

const PATH: &str = "/Bluefin/Public/v1/read";
const MAX_REQUEST: usize = 16 * 1024;
const MAX_RESPONSE: usize = 2 * 1024 * 1024;
const MAX_ACTIVE: usize = 8;
const MAX_PEERS: usize = 1024;
const PEER_PER_MINUTE: u16 = 120;
const GLOBAL_PER_MINUTE: u16 = 480;
const MINUTE: Duration = Duration::from_secs(60);

struct Window {
    began: Instant,
    count: u16,
}
impl Window {
    fn new(now: Instant) -> Self {
        Self {
            began: now,
            count: 0,
        }
    }
    fn reset_if_expired(&mut self, now: Instant) {
        if now.duration_since(self.began) >= MINUTE {
            *self = Self::new(now);
        }
    }
    fn retry_after(&self, now: Instant) -> u64 {
        MINUTE
            .saturating_sub(now.duration_since(self.began))
            .as_secs()
            .saturating_add(1)
            .min(60)
    }
}
struct Admission {
    global: Window,
    peers: BTreeMap<IpAddr, Window>,
}
impl Admission {
    fn new() -> Self {
        Self {
            global: Window::new(Instant::now()),
            peers: BTreeMap::new(),
        }
    }
    fn admit(&mut self, peer: IpAddr, now: Instant) -> Result<(), u64> {
        self.global.reset_if_expired(now);
        self.peers
            .retain(|_, window| now.duration_since(window.began) < MINUTE);
        if self.global.count >= GLOBAL_PER_MINUTE {
            return Err(self.global.retry_after(now));
        }
        if self.peers.len() >= MAX_PEERS && !self.peers.contains_key(&peer) {
            return Err(60);
        }
        let window = self.peers.entry(peer).or_insert_with(|| Window::new(now));
        if window.count >= PEER_PER_MINUTE {
            return Err(window.retry_after(now));
        }
        window.count += 1;
        self.global.count += 1;
        Ok(())
    }
}
pub(super) struct PublicReads {
    pub(super) active: Semaphore,
    admission: Mutex<Admission>,
}
pub(super) enum AdmissionError {
    Busy(u64),
    Unavailable,
}
impl PublicReads {
    pub(super) fn admit(&self, peer: IpAddr, now: Instant) -> Result<(), AdmissionError> {
        // PoisonError also owns a MutexGuard. Consume it in this synchronous
        // boundary so neither the success nor failure guard enters the HTTP
        // future across a body/provider await.
        let mut admission = self
            .admission
            .lock()
            .map_err(|_| AdmissionError::Unavailable)?;
        admission.admit(peer, now).map_err(AdmissionError::Busy)
    }
    pub(super) fn new() -> Self {
        Self {
            active: Semaphore::new(MAX_ACTIVE),
            admission: Mutex::new(Admission::new()),
        }
    }
}

/// The operator network filter is applied by the parent router. No account
/// middleware wraps this route; even an accidentally supplied credential fails.
pub(crate) fn router() -> Router {
    Router::new()
        .route(PATH, post(read))
        .with_state(Arc::new(PublicReads::new()))
}

fn response(status: StatusCode, value: &Value) -> Response {
    response_with_limit(status, value, MAX_RESPONSE)
}
fn response_with_limit(status: StatusCode, value: &Value, limit: usize) -> Response {
    let Ok(bytes) = serde_json::to_vec(value) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Public response unavailable",
        )
            .into_response();
    };
    if bytes.len() > limit {
        return failure(
            StatusCode::BAD_GATEWAY,
            "response_limit",
            "The public source response is too large.",
        );
    }
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response()
}
fn failure(status: StatusCode, code: &str, message: &str) -> Response {
    response(
        status,
        &json!({"schema":1,"error":{"code":code,"message":message}}),
    )
}
fn busy(seconds: u64) -> Response {
    let mut answer = failure(
        StatusCode::TOO_MANY_REQUESTS,
        "busy",
        "Public browsing is busy. Try again after the retry delay.",
    );
    if let Ok(value) = seconds.to_string().parse() {
        answer.headers_mut().insert(header::RETRY_AFTER, value);
    }
    answer
}
pub(super) fn credentials(headers: &HeaderMap) -> bool {
    headers.keys().any(|name| {
        let name = name.as_str();
        name.contains("authorization")
            || name.contains("cookie")
            || name.contains("token")
            || name.contains("api-key")
    })
}

fn allowed_fields(operation: &str) -> Result<&'static [&'static str], &'static str> {
    let allowed: &[&str] = match operation {
        "freeLibrarySources" => &["operation", "country"],
        "freeLibraryBrowse" => &[
            "operation",
            "sourceId",
            "country",
            "enabled",
            "freeLibrariesEnabled",
            "cursor",
            "query",
            "parentItemId",
        ],
        "freeLibraryPlan" | "freeLibraryResource" => &[
            "operation",
            "sourceId",
            "itemId",
            "country",
            "enabled",
            "freeLibrariesEnabled",
            "cursor",
            "action",
        ],
        "freeLibraryReadText" => &[
            "operation",
            "sourceId",
            "itemId",
            "country",
            "enabled",
            "freeLibrariesEnabled",
        ],
        "externalSourceInspect" => &["operation", "source", "country"],
        "externalSourceBrowse" => &[
            "operation",
            "source",
            "sourceId",
            "country",
            "enabled",
            "freeLibrariesEnabled",
            "cursor",
            "query",
        ],
        "externalSourcePlan" | "externalSourceResource" => &[
            "operation",
            "source",
            "sourceId",
            "itemId",
            "country",
            "enabled",
            "freeLibrariesEnabled",
            "cursor",
            "action",
        ],
        "publicSportsDirectory" => &["operation", "sport", "cursor"],
        "publicSportsCompetitionInfo" => &["operation", "competitionId"],
        "publicSportsCompetition" => &["operation", "competitionId", "date", "cursor"],
        "publicSportsEventContests" => &["operation", "competitionId", "date", "eventId", "cursor"],
        "publicSportsContest" => &[
            "operation",
            "competitionId",
            "date",
            "eventId",
            "contestId",
            "participantIds",
            "cursor",
            "detail",
        ],
        "publicSportsScoreboard" => &["operation", "league", "date"],
        "publicSportsTeams" | "publicSportsStandings" => &["operation", "league"],
        "publicSportsEvent" => &["operation", "league", "event"],
        "publicLiveDirectoryBrowse" => &[
            "operation",
            "providerId",
            "enabled",
            "freeTVEnabled",
            "country",
            "query",
            "cursor",
        ],
        "publicLiveDirectoryPlan" => &[
            "operation",
            "providerId",
            "enabled",
            "freeTVEnabled",
            "country",
            "channelId",
        ],
        "publicLiveGuide" => &["operation", "channelIds"],
        "publicLiveChannels" => &["operation"],
        "publicLiveChannel" => &["operation", "channelId"],
        _ => return Err("This operation is not a public read"),
    };
    Ok(allowed)
}

/// Validate the exact public operation shape before doing any provider work.
/// Native bridge decorations are not accepted by this network boundary.
fn validate(input: &Value) -> Result<(), &'static str> {
    let fields = input.as_object().ok_or("Use a public operation object")?;
    let operation = input["operation"]
        .as_str()
        .ok_or("Choose a public operation")?;
    let allowed = allowed_fields(operation)?;
    if fields.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err("Public reads do not accept account, relay, media URL or extra fields");
    }
    match operation {
        "freeLibraryResource" | "externalSourceResource" => {
            bluefin_catalog::public_resources::Request::parse(input)?;
        }
        "freeLibrarySources" | "freeLibraryBrowse" | "freeLibraryPlan" => {
            free_libraries::Request::parse(input)?;
        }
        "freeLibraryReadText" => {
            bluefin_catalog::free_books::prepare(input)?;
        }
        "externalSourceInspect" | "externalSourceBrowse" | "externalSourcePlan" => {
            external_sources::prepare(input)?;
        }
        "publicSportsScoreboard"
        | "publicSportsTeams"
        | "publicSportsEvent"
        | "publicSportsStandings"
        | "publicSportsDirectory"
        | "publicSportsCompetitionInfo"
        | "publicSportsCompetition"
        | "publicSportsEventContests"
        | "publicSportsContest" => {
            sports::prepare(input).map_err(|_| "Invalid public sports selection")?;
        }
        "publicLiveGuide" => { bluefin_catalog::public_live_guide::validate(input)?; }
        "publicLiveDirectoryBrowse" | "publicLiveDirectoryPlan" => {
            bluefin_catalog::public_live_directory::Request::parse(input)?;
        }
        _ => {
            public_live::dispatch(input)?;
        }
    }
    Ok(())
}
async fn dispatch(input: &Value) -> Result<Value, String> {
    match input["operation"].as_str().unwrap_or("") {
        "freeLibraryResource" | "externalSourceResource" => {
            bluefin_catalog::public_resources_http::PublicResourceClient::new()
                .read(input)
                .await
                .map_err(str::to_string)
        }
        "freeLibrarySources" | "freeLibraryBrowse" | "freeLibraryPlan" => FreeLibraryClient::new()
            .map_err(|_| "Public catalog transport unavailable".to_string())?
            .dispatch(input)
            .await
            .map_err(str::to_string),
        "freeLibraryReadText" => bluefin_catalog::free_books_http::FreeBookClient::new()
            .read(input)
            .await
            .map_err(str::to_string),
        "externalSourceInspect" | "externalSourceBrowse" | "externalSourcePlan" => {
            ExternalSourceClient::new()
                .dispatch(input)
                .await
                .map_err(str::to_string)
        }
        "publicSportsScoreboard"
        | "publicSportsTeams"
        | "publicSportsEvent"
        | "publicSportsStandings"
        | "publicSportsDirectory"
        | "publicSportsCompetitionInfo"
        | "publicSportsCompetition"
        | "publicSportsEventContests"
        | "publicSportsContest" => bluefin_catalog::sports_http::read(input).await,
        "publicLiveGuide" => bluefin_catalog::public_live_guide_http::dispatch(input).await.map_err(str::to_owned),
        "publicLiveDirectoryBrowse" | "publicLiveDirectoryPlan" => {
            bluefin_catalog::public_live_directory_http::dispatch(input)
                .await
                .map_err(str::to_string)
        }
        _ => public_live::dispatch(input).map_err(str::to_string),
    }
}
pub(super) fn resolved_peer(request: &Request) -> Option<IpAddr> {
    // The existing IP layer resolves forwarded headers only for configured
    // trusted proxies. Raw caller-supplied forwarding headers never select a bucket.
    request
        .extensions()
        .get::<crate::ip_access::ResolvedClientAddress>()
        .map(|value| value.0)
        .or_else(|| {
            request
                .extensions()
                .get::<ConnectInfo<std::net::SocketAddr>>()
                .map(|value| value.0.ip())
        })
}

fn validate_request_headers(request: &Request) -> Result<(), Box<Response>> {
    if request.uri().query().is_some() || credentials(request.headers()) {
        return Err(Box::new(failure(
            StatusCode::BAD_REQUEST,
            "anonymous_only",
            "Public browsing does not accept credentials or query parameters.",
        )));
    }
    if request.headers().contains_key(header::CONTENT_ENCODING) {
        return Err(Box::new(failure(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "encoding",
            "Send an uncompressed JSON request.",
        )));
    }
    if !request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
        })
    {
        return Err(Box::new(failure(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "content_type",
            "Send a JSON public operation.",
        )));
    }
    Ok(())
}

async fn read_input(request: Request) -> Result<Value, Box<Response>> {
    let bytes = match tokio::time::timeout(
        Duration::from_secs(5),
        to_bytes(request.into_body(), MAX_REQUEST),
    )
    .await
    {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => {
            return Err(Box::new(failure(
                StatusCode::PAYLOAD_TOO_LARGE,
                "request_limit",
                "The public request is too large or incomplete.",
            )));
        }
        Err(_) => {
            return Err(Box::new(failure(
                StatusCode::REQUEST_TIMEOUT,
                "request_timeout",
                "The public request took too long.",
            )));
        }
    };
    let input: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => {
            return Err(Box::new(failure(
                StatusCode::BAD_REQUEST,
                "json",
                "Use a valid public JSON operation.",
            )));
        }
    };
    if let Err(message) = validate(&input) {
        return Err(Box::new(failure(
            StatusCode::BAD_REQUEST,
            "selection",
            message,
        )));
    }
    Ok(input)
}

async fn read(State(service): State<Arc<PublicReads>>, request: Request) -> Response {
    if let Err(response) = validate_request_headers(&request) {
        return *response;
    }
    let Some(peer) = resolved_peer(&request) else {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "peer",
            "Public browsing transport is unavailable.",
        );
    };
    match service.admit(peer, Instant::now()) {
        Ok(()) => {}
        Err(AdmissionError::Busy(seconds)) => return busy(seconds),
        Err(AdmissionError::Unavailable) => {
            return failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "admission",
                "Public browsing is unavailable.",
            );
        }
    }
    let Ok(_permit) = service.active.try_acquire() else {
        return busy(2);
    };
    let input = match read_input(request).await {
        Ok(input) => input,
        Err(response) => return *response,
    };
    // No detached task survives cancellation or timeout. The owned permit and
    // shared HTTP future drop together when this request is retired.
    let resource = matches!(
        input["operation"].as_str(),
        Some("freeLibraryResource" | "externalSourceResource")
    );
    let seconds = if resource {
        50
    } else if input["sourceId"] == "gutenberg"
        || matches!(
            input["operation"].as_str(),
            Some("publicLiveGuide" | "publicLiveDirectoryBrowse" | "publicLiveDirectoryPlan")
        )
    {
        35
    } else {
        20
    };
    match tokio::time::timeout(Duration::from_secs(seconds), dispatch(&input)).await {
        Ok(Ok(value)) => response_with_limit(
            StatusCode::OK,
            &value,
            if resource {
                bluefin_catalog::public_resources::MAX_RESPONSE_BYTES
            } else {
                MAX_RESPONSE
            },
        ),
        Ok(Err(_)) => failure(
            StatusCode::BAD_GATEWAY,
            "provider",
            "The public source could not be read. Retry or open its original page.",
        ),
        Err(_) => failure(
            StatusCode::GATEWAY_TIMEOUT,
            "provider_timeout",
            "The public source did not respond in time.",
        ),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn discovered_competitions_preserve_the_anonymous_public_boundary() {
        for input in [
            json!({"operation":"publicSportsDirectory","sport":"soccer"}),
            json!({"operation":"publicSportsCompetitionInfo","competitionId":"espn:tennis:atp"}),
            json!({"operation":"publicSportsCompetition","competitionId":"espn:racing:f1","date":"2026-11-29"}),
            json!({"operation":"publicSportsEventContests","competitionId":"espn:mma:ufc","date":"2026-11-29","eventId":"600062700"}),
            json!({"operation":"publicSportsContest","competitionId":"espn:tennis:atp","date":"2026-11-15","eventId":"339-2026","contestId":"187505","participantIds":["12657","2375"]}),
        ] {
            assert!(validate(&input).is_ok());
            for field in [
                "server",
                "token",
                "cookie",
                "url",
                "relayAllowlist",
                "clientPlatform",
            ] {
                let mut forged = input.clone();
                forged[field] = json!("private");
                assert!(validate(&forged).is_err(), "{field}");
            }
        }
    }

    #[test]
    fn complete_resources_remain_exact_anonymous_catalog_selections() {
        use serde_json::json;
        let input = json!({"operation":"freeLibraryResource","sourceId":"gutenberg","itemId":"ebook-11",
            "country":"US","enabled":true,"freeLibrariesEnabled":true,"action":"read"});
        assert!(super::validate(&input).is_ok());
        for (field, value) in [
            ("url", json!("https://example.org/file")),
            ("token", json!("private")),
            ("clientPlatform", json!("browser")),
            ("action", json!("play")),
            ("enabled", json!(false)),
        ] {
            let mut changed = input.clone();
            changed[field] = value;
            assert!(super::validate(&changed).is_err(), "{field}");
        }
    }

    #[test]
    fn guide_uses_only_public_channel_identities() {
        let input = json!({"operation":"publicLiveGuide","channelIds":["public-live-ebs"]});
        assert!(validate(&input).is_ok());
        for (field, value) in [
            ("channelIds", json!(["hdhr_local"])),
            ("channelIds", json!([])),
            ("clientPlatform", json!("ios")),
            ("sourceUrl", json!("https://example.org/guide.xml")),
            ("token", json!("private")),
        ] {
            let mut invalid = input.clone();
            invalid[field] = value;
            assert!(validate(&invalid).is_err());
        }
    }

    #[test]
    fn live_directory_boundary_rejects_accounts_and_unselected_urls() {
        use serde_json::json;
        let input = json!({"operation":"publicLiveDirectoryBrowse","providerId":"iptv-org",
            "enabled":true,"freeTVEnabled":true,"country":"US","query":"news"});
        assert!(super::validate(&input).is_ok());
        for field in [
            "token",
            "server",
            "streamUrl",
            "relayAllowlist",
            "requestId",
        ] {
            let mut forged = input.clone();
            forged[field] = json!("private");
            assert!(super::validate(&forged).is_err());
        }
        let mut disabled = input;
        disabled["freeTVEnabled"] = json!(false);
        assert!(super::validate(&disabled).is_err());
    }

    use super::*;
    use axum::body::Body;
    use std::net::{Ipv4Addr, SocketAddr};
    use tower::ServiceExt;

    #[test]
    fn public_read_future_is_send_after_admission_success_or_poison() {
        fn require_send<T: Send>(_: T) {}
        let service = Arc::new(PublicReads::new());
        require_send(read(
            State(Arc::clone(&service)),
            request(&json!({"operation":"publicLiveChannels"})),
        ));
        let poisoned = Arc::clone(&service);
        assert!(
            std::thread::spawn(move || {
                let _guard = poisoned.admission.lock().unwrap();
                panic!("synthetic admission poison");
            })
            .join()
            .is_err()
        );
        assert!(matches!(
            service.admit(Ipv4Addr::LOCALHOST.into(), Instant::now()),
            Err(AdmissionError::Unavailable)
        ));
        require_send(read(
            State(service),
            request(&json!({"operation":"publicLiveChannels"})),
        ));
    }

    fn request(value: &Value) -> Request {
        let mut request = Request::builder()
            .method("POST")
            .uri(PATH)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(value.to_string()))
            .unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from((Ipv4Addr::LOCALHOST, 3000))));
        request
    }
    async fn value(response: Response) -> Value {
        serde_json::from_slice(&to_bytes(response.into_body(), MAX_RESPONSE).await.unwrap())
            .unwrap()
    }
    #[tokio::test]
    async fn anonymous_public_reads_keep_country_switches_and_exact_items() {
        let app = router();
        let response = app
            .clone()
            .oneshot(request(
                &json!({"operation":"freeLibrarySources","country":"unselected"}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(response.headers().get(header::SET_COOKIE).is_none());
        let sources = value(response).await;
        let lv = sources["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["id"] == "librivox")
            .unwrap();
        assert_eq!(lv["eligibility"]["eligible"], false);
        let mut input = json!({"operation":"freeLibraryPlan","sourceId":"blender","itemId":"sample-bunny","country":"unselected","enabled":true,"freeLibrariesEnabled":true,"action":"play"});
        let response = app.clone().oneshot(request(&input)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let plan = value(response).await;
        assert_eq!(plan["itemId"], "sample-bunny");
        assert!(plan["streamUrl"].as_str().unwrap().starts_with("https://"));
        input["enabled"] = json!(false);
        assert_eq!(
            app.oneshot(request(&input)).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }
    #[tokio::test]
    async fn public_reads_reject_credentials_extra_fields_and_private_operations() {
        for name in [
            "authorization",
            "proxy-authorization",
            "cookie",
            "x-emby-token",
            "x-mediabrowser-token",
            "x-api-key",
        ] {
            let mut input = request(&json!({"operation":"publicLiveChannels"}));
            input.headers_mut().insert(
                axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                "synthetic".parse().unwrap(),
            );
            assert_eq!(
                router().oneshot(input).await.unwrap().status(),
                StatusCode::BAD_REQUEST
            );
        }
        for field in [
            "token",
            "server",
            "userId",
            "headers",
            "relayAllowlist",
            "clientPlatform",
            "streamUrl",
        ] {
            let mut input = json!({"operation":"freeLibrarySources","country":"US"});
            input[field] = json!("synthetic");
            assert_eq!(
                router().oneshot(request(&input)).await.unwrap().status(),
                StatusCode::BAD_REQUEST
            );
        }
        for operation in [
            "playbackStart",
            "meshDeviceInvite",
            "accountLogin",
            "download",
            "arbitraryFetch",
        ] {
            assert_eq!(
                router()
                    .oneshot(request(&json!({"operation":operation})))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::BAD_REQUEST
            );
        }
        let mut input = request(&json!({"operation":"publicLiveChannels"}));
        *input.uri_mut() = format!("{PATH}?api_key=synthetic").parse().unwrap();
        assert_eq!(
            router().oneshot(input).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }
    #[tokio::test]
    async fn book_text_read_rejects_unreviewed_credentials_urls_and_disabled_sources_before_fetch()
    {
        let valid = json!({"operation":"freeLibraryReadText","sourceId":"gutenberg",
            "itemId":"book-11","country":"US","enabled":true,"freeLibrariesEnabled":true});
        assert!(validate(&valid).is_ok());
        for (field, selection) in [
            ("enabled", json!(false)),
            ("freeLibrariesEnabled", json!(false)),
            ("country", json!("GB")),
            ("itemId", json!("directory")),
            ("itemId", json!("book-12")),
            ("sourceId", json!("librivox")),
            ("streamUrl", json!("https://127.0.0.1/")),
            ("headers", json!({"Authorization":"synthetic"})),
            ("cursor", json!("remote:0")),
            ("action", json!("download")),
        ] {
            let mut input = valid.clone();
            input[field] = selection;
            assert_eq!(
                router().oneshot(request(&input)).await.unwrap().status(),
                StatusCode::BAD_REQUEST,
                "{field}"
            );
        }
        let mut credentialed = request(&valid);
        credentialed
            .headers_mut()
            .insert(header::COOKIE, "synthetic=yes".parse().unwrap());
        assert_eq!(
            router().oneshot(credentialed).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn public_reads_bound_payload_and_reject_private_feed_addresses() {
        let mut oversized = request(&json!({"operation":"publicLiveChannels"}));
        *oversized.body_mut() = Body::from(" ".repeat(MAX_REQUEST + 1));
        assert_eq!(
            router().oneshot(oversized).await.unwrap().status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        for url in [
            "https://127.0.0.1/feed",
            "https://[::1]/feed",
            "https://169.254.169.254/latest",
            "https://user:pass@example.test/feed",
        ] {
            let input = json!({"operation":"externalSourceInspect","source":{"kind":"rss","url":url},"country":"US"});
            assert_eq!(
                router().oneshot(request(&input)).await.unwrap().status(),
                StatusCode::BAD_REQUEST
            );
        }
    }
    #[test]
    fn public_read_admission_has_bounded_peer_global_and_reset_windows() {
        let mut admission = Admission::new();
        let now = Instant::now();
        let peer = IpAddr::V4(Ipv4Addr::LOCALHOST);
        for _ in 0..PEER_PER_MINUTE {
            assert!(admission.admit(peer, now).is_ok());
        }
        assert!(admission.admit(peer, now).is_err());
        assert!(admission.admit(peer, now + MINUTE).is_ok());
        assert_eq!(admission.peers.len(), 1);
        for suffix in 2..=5 {
            let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, suffix));
            for _ in 0..119 {
                assert!(admission.admit(peer, now + MINUTE).is_ok());
            }
        }
        assert_eq!(admission.global.count, 477);
        for suffix in 6..9 {
            assert!(
                admission
                    .admit(IpAddr::V4(Ipv4Addr::new(192, 0, 2, suffix)), now + MINUTE)
                    .is_ok()
            );
        }
        assert!(
            admission
                .admit(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9)), now + MINUTE)
                .is_err()
        );
    }
    #[tokio::test]
    async fn public_read_cancellation_releases_admission() {
        let service = Arc::new(PublicReads::new());
        let mut input = request(&json!({"operation":"publicLiveChannels"}));
        *input.body_mut() = Body::from_stream(futures_util::stream::pending::<
            Result<axum::body::Bytes, std::io::Error>,
        >());
        let task = tokio::spawn(read(State(service.clone()), input));
        tokio::time::timeout(Duration::from_secs(1), async {
            while service.active.available_permits() == MAX_ACTIVE {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(service.active.available_permits(), MAX_ACTIVE - 1);
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(service.active.available_permits(), MAX_ACTIVE);
    }
    #[tokio::test]
    async fn anonymous_public_read_real_http_does_not_require_an_account() {
        struct Server(tokio::task::JoinHandle<()>);
        impl Drop for Server {
            fn drop(&mut self) {
                self.0.abort();
            }
        }
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let app = crate::router::create_router(crate::test_support::fake_state());
        let server = Server(tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        }));
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap();
        let url = format!("http://{address}{PATH}");
        let response = client
            .post(&url)
            .json(&json!({"operation":"publicLiveChannels"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().get(header::SET_COOKIE).is_none());
        assert_eq!(
            response
                .json::<Value>()
                .await
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let rejected = client
            .post(&url)
            .bearer_auth("synthetic-not-an-account")
            .json(&json!({"operation":"publicLiveChannels"}))
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
        server.0.abort();
    }
    #[tokio::test]
    async fn anonymous_public_reads_keep_parent_network_policy_and_trusted_proxy_resolution() {
        use ferrofin_networking::{NetworkConfiguration, NetworkManager};
        use std::sync::RwLock;

        let network = NetworkManager::with_defaults(
            NetworkConfiguration {
                enable_remote_access: false,
                known_proxies: vec!["10.0.0.0/8".to_owned()],
                ..NetworkConfiguration::default()
            },
            "",
        );
        let state = crate::test_support::fake_state().with_network(Arc::new(RwLock::new(network)));
        let app = crate::router::create_router(state);
        for (peer, forwarded, expected) in [
            ("203.0.113.7:3000", None, StatusCode::SERVICE_UNAVAILABLE),
            (
                "203.0.113.7:3000",
                Some("127.0.0.1"),
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            (
                "10.4.0.9:3000",
                Some("203.0.113.7"),
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            // Configured forwarding retains the loopback proxy defaults.
            // Its external forwarded client must still obey remote-access policy.
            (
                "127.0.0.1:3000",
                Some("203.0.113.7"),
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            ("127.0.0.1:3000", None, StatusCode::OK),
            ("10.4.0.9:3000", Some("127.0.0.1"), StatusCode::OK),
        ] {
            let mut input = request(&json!({"operation":"publicLiveChannels"}));
            input
                .extensions_mut()
                .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
            if let Some(forwarded) = forwarded {
                input
                    .headers_mut()
                    .insert("x-forwarded-for", forwarded.parse().unwrap());
            }
            let response = app.clone().oneshot(input).await.unwrap();
            assert_eq!(
                response.status(),
                expected,
                "peer={peer}, forwarded={forwarded:?}"
            );
            assert!(response.headers().get(header::SET_COOKIE).is_none());
        }
    }
}
