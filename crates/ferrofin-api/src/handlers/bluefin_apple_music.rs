//! Short-lived developer tokens for the official MusicKit web SDK.
//! This endpoint never accepts Apple user credentials or proxies provider media.
use crate::{auth::RequireAuth, state::AppState};
use aws_lc_rs::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair},
};
use axum::{
    Extension, Json, Router,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use base64_022::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const TOKEN_SECONDS: u64 = 24 * 60 * 60;
const REQUESTS_PER_MINUTE: u8 = 8;
const MAX_RATE_USERS: usize = 2048;
const KEY_BYTES: u64 = 16 * 1024;

struct SigningConfig {
    team: String,
    key_id: String,
    origins: HashSet<String>,
    key: EcdsaKeyPair,
}

impl SigningConfig {
    fn load() -> Option<Self> {
        let team = std::env::var("BLUEFIN_APPLE_MUSIC_TEAM_ID").ok()?;
        let key_id = std::env::var("BLUEFIN_APPLE_MUSIC_KEY_ID").ok()?;
        let origins = std::env::var("BLUEFIN_APPLE_MUSIC_ORIGINS").ok()?;
        let file = std::fs::File::open(std::env::var("BLUEFIN_APPLE_MUSIC_PRIVATE_KEY_FILE").ok()?)
            .ok()?;
        let mut pem = String::new();
        file.take(KEY_BYTES + 1).read_to_string(&mut pem).ok()?;
        if pem.len() as u64 > KEY_BYTES {
            return None;
        }
        Self::parse(&team, &key_id, &origins, &pem)
    }

    fn parse(team: &str, key_id: &str, origins: &str, pem: &str) -> Option<Self> {
        fn identifier(value: &str) -> bool {
            value.len() == 10
                && value
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        }
        if !identifier(team) || !identifier(key_id) {
            return None;
        }
        let origins: HashSet<String> = origins
            .split(',')
            .map(str::trim)
            .map(normalized_origin)
            .collect::<Option<_>>()?;
        if origins.is_empty() || origins.len() > 8 {
            return None;
        }
        let body = pem
            .trim()
            .strip_prefix("-----BEGIN PRIVATE KEY-----")?
            .strip_suffix("-----END PRIVATE KEY-----")?;
        // Remove only Base64 whitespace; reject other PEM objects.
        let encoded: String = body.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let der = STANDARD.decode(encoded).ok()?;
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der).ok()?;
        Some(Self {
            team: team.into(),
            key_id: key_id.into(),
            origins,
            key,
        })
    }

    fn sign(&self, origin: &str, now: u64) -> Option<TokenReply> {
        let expires_at = now.checked_add(TOKEN_SECONDS)?;
        let header = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&serde_json::json!({
                "alg": "ES256", "kid": self.key_id
            }))
            .ok()?,
        );
        let claims = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&serde_json::json!({
                "iss": self.team, "iat": now, "exp": expires_at, "origin": [origin]
            }))
            .ok()?,
        );
        let input = format!("{header}.{claims}");
        let signature = self.key.sign(&SystemRandom::new(), input.as_bytes()).ok()?;
        Some(TokenReply {
            developer_token: format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.as_ref())),
            expires_at,
        })
    }
}

fn normalized_origin(value: &str) -> Option<String> {
    let url = url::Url::parse(value).ok()?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.path(), "" | "/")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let origin = url.origin().ascii_serialization();
    // Canonical, exact origins keep proxy Host/Forwarded headers out of the trust decision.
    (value == origin).then_some(origin)
}

#[derive(Default)]
struct RateLimit(Mutex<HashMap<Uuid, (Instant, u8)>>);
impl RateLimit {
    fn reserve(&self, user: Uuid, now: Instant) -> bool {
        let Ok(mut entries) = self.0.lock() else {
            return false;
        };
        entries.retain(|_, (start, _)| {
            now.saturating_duration_since(*start) < Duration::from_secs(60)
        });
        if let Some((_, count)) = entries.get_mut(&user) {
            if *count >= REQUESTS_PER_MINUTE {
                return false;
            }
            *count += 1;
        } else {
            if entries.len() >= MAX_RATE_USERS {
                return false;
            }
            entries.insert(user, (now, 1));
        }
        true
    }
}

struct TokenService {
    config: Option<SigningConfig>,
    rate: RateLimit,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TokenReply {
    developer_token: String,
    expires_at: u64,
}

fn reply(status: StatusCode, value: impl Serialize) -> Response {
    let mut response = (status, Json(value)).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        "private, no-store".parse().expect("static header"),
    );
    response
        .headers_mut()
        .insert(header::PRAGMA, "no-cache".parse().expect("static header"));
    response.headers_mut().insert(
        header::VARY,
        "Authorization, Origin".parse().expect("static header"),
    );
    response
}

async fn token(
    RequireAuth(auth): RequireAuth,
    Extension(service): Extension<Arc<TokenService>>,
    headers: HeaderMap,
) -> Response {
    if auth.is_api_key || !auth.is_authenticated || auth.user_id().is_nil() || auth.user.is_none() {
        return reply(
            StatusCode::FORBIDDEN,
            serde_json::json!({"code":"user_session_required"}),
        );
    }
    if !auth
        .user_policy
        .as_deref()
        .is_some_and(|policy| policy.enable_media_playback)
    {
        return reply(
            StatusCode::FORBIDDEN,
            serde_json::json!({"code":"media_playback_not_permitted"}),
        );
    }
    let Some(config) = &service.config else {
        return reply(
            StatusCode::SERVICE_UNAVAILABLE,
            serde_json::json!({"code":"apple_music_web_not_configured"}),
        );
    };
    let origins: Vec<_> = headers.get_all(header::ORIGIN).iter().collect();
    let origin = origins.first().and_then(|v| v.to_str().ok());
    if origins.len() != 1
        || !origin.is_some_and(|value| config.origins.contains(value))
        || headers
            .get("sec-fetch-site")
            .is_some_and(|value| value != "same-origin")
    {
        return reply(
            StatusCode::FORBIDDEN,
            serde_json::json!({"code":"apple_music_origin_not_allowed"}),
        );
    }
    if !service.rate.reserve(auth.user_id(), Instant::now()) {
        let mut response = reply(
            StatusCode::TOO_MANY_REQUESTS,
            serde_json::json!({"code":"apple_music_token_rate_limit"}),
        );
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, "60".parse().expect("static header"));
        return response;
    }
    let value = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|now| config.sign(origin.unwrap_or_default(), now.as_secs()));
    match value {
        Some(value) => reply(StatusCode::OK, value),
        None => reply(
            StatusCode::SERVICE_UNAVAILABLE,
            serde_json::json!({"code":"apple_music_token_unavailable"}),
        ),
    }
}

/// Registers the Apple Music developer-token endpoint using runtime signing settings.
pub fn register(router: Router<AppState>) -> Router<AppState> {
    register_service(
        router,
        Arc::new(TokenService {
            config: SigningConfig::load(),
            rate: RateLimit::default(),
        }),
    )
}
fn register_service(router: Router<AppState>, service: Arc<TokenService>) -> Router<AppState> {
    router.route(
        "/Bluefin/AppleMusic/Token",
        post(token).layer(Extension(service)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, KeyPair, UnparsedPublicKey};
    use axum::{
        body::{Body, to_bytes},
        http::Request,
        middleware,
    };
    use tower::ServiceExt;

    fn config() -> SigningConfig {
        let key =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .unwrap();
        let pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----",
            STANDARD.encode(key.as_ref())
        );
        SigningConfig::parse("ABCDEFGHIJ", "0123456789", "https://bluefin.example", &pem).unwrap()
    }
    #[test]
    fn signed_token_has_bounded_expiry_exact_origin_and_valid_es256_signature() {
        let config = config();
        let reply = config
            .sign("https://bluefin.example", 1_800_000_000)
            .unwrap();
        let parts: Vec<_> = reply.developer_token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let claims: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["iss"], "ABCDEFGHIJ");
        assert_eq!(
            claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap(),
            TOKEN_SECONDS
        );
        assert_eq!(
            claims["origin"],
            serde_json::json!(["https://bluefin.example"])
        );
        let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        assert_eq!(signature.len(), 64);
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, config.key.public_key().as_ref())
            .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
            .unwrap();
    }
    #[test]
    fn noncanonical_or_insecure_origins_fail_closed() {
        for origin in [
            "http://bluefin.example",
            "https://user@bluefin.example",
            "https://bluefin.example/path",
            "https://bluefin.example?token=x",
            "https://bluefin.example/#fragment",
            "https://bluefin.example/",
            "https://bluefin.example:443",
            "*",
            "null",
        ] {
            assert!(normalized_origin(origin).is_none(), "{origin}");
        }
        assert_eq!(
            normalized_origin("https://bluefin.example:8443").as_deref(),
            Some("https://bluefin.example:8443")
        );
    }
    #[test]
    fn issuance_is_bounded_per_user_and_recovers_after_window() {
        let rate = RateLimit::default();
        let user = Uuid::new_v4();
        let now = Instant::now();
        for _ in 0..REQUESTS_PER_MINUTE {
            assert!(rate.reserve(user, now));
        }
        assert!(!rate.reserve(user, now));
        assert!(rate.reserve(Uuid::new_v4(), now));
        assert!(rate.reserve(user, now + Duration::from_secs(60)));
    }
    fn test_router(state: AppState, config: Option<SigningConfig>) -> Router {
        register_service(
            Router::new(),
            Arc::new(TokenService {
                config,
                rate: RateLimit::default(),
            }),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::auth::auth_context_layer,
        ))
        .with_state(state)
    }
    fn playback_allowed_state() -> AppState {
        crate::test_support::authed_fake_state_with_policy(ferrofin_model::users::UserPolicy {
            enable_media_playback: true,
            enable_remote_access: true,
            ..Default::default()
        })
    }
    fn request(origin: Option<&str>) -> Request<Body> {
        let mut request = Request::builder()
            .method("POST")
            .uri("/Bluefin/AppleMusic/Token");
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        request.body(Body::empty()).unwrap()
    }
    #[tokio::test]
    async fn anonymous_and_api_key_callers_cannot_mint_developer_tokens() {
        for state in [
            crate::test_support::fake_state(),
            crate::test_support::elevated_fake_state(),
        ] {
            let response = test_router(state, Some(config()))
                .oneshot(request(Some("https://bluefin.example")))
                .await
                .unwrap();
            assert!(matches!(
                response.status(),
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
            ));
        }
    }
    #[tokio::test]
    async fn current_user_needs_exact_origin_and_gets_noncacheable_short_token() {
        let router = test_router(playback_allowed_state(), Some(config()));
        for origin in [None, Some("null"), Some("https://other.example")] {
            assert_eq!(
                router
                    .clone()
                    .oneshot(request(origin))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::FORBIDDEN
            );
        }
        let response = router
            .oneshot(request(Some("https://bluefin.example")))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
        let value: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap();
        assert_eq!(
            value["developerToken"].as_str().unwrap().split('.').count(),
            3
        );
        assert!(value["expiresAt"].as_u64().is_some());
    }
    #[tokio::test]
    async fn current_user_without_media_playback_permission_cannot_mint_tokens() {
        let policy = ferrofin_model::users::UserPolicy {
            enable_media_playback: false,
            enable_remote_access: true,
            ..Default::default()
        };
        let response = test_router(
            crate::test_support::authed_fake_state_with_policy(policy),
            Some(config()),
        )
        .oneshot(request(Some("https://bluefin.example")))
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({"code":"media_playback_not_permitted"})
        );
    }
    #[tokio::test]
    async fn missing_key_is_an_explicit_configuration_state_without_secrets() {
        let response = test_router(playback_allowed_state(), None)
            .oneshot(request(Some("https://bluefin.example")))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({"code":"apple_music_web_not_configured"})
        );
    }
}
