//! Public provider application configuration and pure metadata comparisons.
//! No provider token, client secret, media bytes or account state is stored here.
use crate::{auth::RequireAuth, extract::Query, state::AppState};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Request},
    http::{StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use bluefin_contract::music_services::{
    AdditionsRequest, ImportRequest, MAX_REQUEST_BYTES, MatchRequest, additions, import_playlist,
    match_track,
};
use ferrofin_traits::options::AuthorizationInfo;
use serde::Serialize;
use std::sync::Arc;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NoQuery {}
impl crate::extract::QueryParameters for NoQuery {
    const COLLECTIONS: &'static [(&'static str, char)] = &[];
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SpotifyConfiguration {
    configured: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    redirect_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_redirect_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
}

#[derive(Clone, Serialize)]
struct Configuration {
    spotify: SpotifyConfiguration,
}

fn exact_redirect(value: &str) -> bool {
    if value.is_empty()
        || value.len() > 2048
        || value.chars().any(char::is_control)
        || value.contains('\\')
    {
        return false;
    }
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.as_str() == value
}

impl Configuration {
    fn parse(client: Option<&str>, web: Option<&str>, native: Option<&str>) -> Self {
        let absent = client.is_none() && web.is_none() && native.is_none();
        let valid = client.is_some_and(|value| {
            value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
        }) && web.is_some_and(exact_redirect)
            && native.is_none_or(exact_redirect);
        if valid {
            Self {
                spotify: SpotifyConfiguration {
                    configured: true,
                    client_id: client.map(str::to_owned),
                    redirect_uri: web.map(str::to_owned),
                    native_redirect_uri: native.map(str::to_owned),
                    code: None,
                },
            }
        } else {
            Self {
                spotify: SpotifyConfiguration {
                    configured: false,
                    client_id: None,
                    redirect_uri: None,
                    native_redirect_uri: None,
                    code: Some(if absent {
                        "spotify_not_configured"
                    } else {
                        "spotify_configuration_invalid"
                    }),
                },
            }
        }
    }

    fn load() -> Self {
        Self::parse(
            std::env::var("BLUEFIN_SPOTIFY_CLIENT_ID").ok().as_deref(),
            std::env::var("BLUEFIN_SPOTIFY_REDIRECT_URI")
                .ok()
                .as_deref(),
            std::env::var("BLUEFIN_SPOTIFY_NATIVE_REDIRECT_URI")
                .ok()
                .as_deref(),
        )
    }
}

fn current_user(auth: &AuthorizationInfo) -> bool {
    auth.is_authenticated && !auth.is_api_key && !auth.user_id().is_nil() && auth.user.is_some()
}

fn failure(status: StatusCode, code: &str) -> Response {
    (status, Json(serde_json::json!({ "code": code }))).into_response()
}

struct UserSession;
impl FromRequestParts<AppState> for UserSession {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let RequireAuth(auth) = RequireAuth::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        if !current_user(&auth) {
            return Err(failure(StatusCode::FORBIDDEN, "user_session_required"));
        }
        Ok(Self)
    }
}

async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        "private, no-store".parse().expect("static header"),
    );
    response
        .headers_mut()
        .insert(header::PRAGMA, "no-cache".parse().expect("static header"));
    response.headers_mut().insert(
        header::VARY,
        "Authorization".parse().expect("static header"),
    );
    response
}

async fn configuration(
    _: UserSession,
    Query(_): Query<NoQuery>,
    Extension(configuration): Extension<Arc<Configuration>>,
) -> Response {
    Json(configuration.as_ref()).into_response()
}

async fn match_metadata(
    _: UserSession,
    Query(_): Query<NoQuery>,
    Json(request): Json<MatchRequest>,
) -> Response {
    match match_track(&request) {
        Ok(result) => Json(result).into_response(),
        Err(_) => failure(StatusCode::BAD_REQUEST, "invalid_music_match_request"),
    }
}

async fn playlist_additions(
    _: UserSession,
    Query(_): Query<NoQuery>,
    Json(request): Json<AdditionsRequest>,
) -> Response {
    match additions(&request) {
        Ok(result) => Json(result).into_response(),
        Err(_) => failure(
            StatusCode::BAD_REQUEST,
            "invalid_playlist_additions_request",
        ),
    }
}

async fn playlist_import(
    _: UserSession,
    Query(_): Query<NoQuery>,
    Json(request): Json<ImportRequest>,
) -> Response {
    match import_playlist(&request) {
        Ok(result) => Json(result).into_response(),
        Err(_) => failure(StatusCode::BAD_REQUEST, "invalid_playlist_import_request"),
    }
}

/// Registers music-service configuration, metadata matching, and playlist helper routes.
pub fn register(router: Router<AppState>) -> Router<AppState> {
    register_configuration(router, Configuration::load())
}

fn register_configuration(
    router: Router<AppState>,
    configuration: Configuration,
) -> Router<AppState> {
    let endpoints = Router::new()
        .route(
            "/Bluefin/MusicServices/Configuration",
            get(self::configuration),
        )
        .route("/Bluefin/MusicServices/Match", post(match_metadata))
        .route("/Bluefin/MusicServices/Additions", post(playlist_additions))
        .route("/Bluefin/MusicServices/Import", post(playlist_import))
        .layer(Extension(Arc::new(configuration)))
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        .layer(middleware::from_fn(no_store));
    router.merge(endpoints)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use ferrofin_model::users::UserPolicy;
    use tower::ServiceExt;

    fn config() -> Configuration {
        Configuration::parse(
            Some("0123456789abcdef0123456789abcdef"),
            Some("https://bluefin.example/music/callback"),
            Some("https://bluefin.example/native/music/callback"),
        )
    }

    fn router(state: AppState) -> Router {
        register_configuration(Router::new(), config())
            .layer(middleware::from_fn_with_state(
                state.clone(),
                crate::auth::auth_context_layer,
            ))
            .with_state(state)
    }

    fn request(method: &str, path: &str, body: &str) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap()
    }

    #[test]
    fn configuration_exposes_only_explicit_valid_public_application_fields() {
        let value = serde_json::to_value(config()).unwrap();
        assert_eq!(value["spotify"]["configured"], true);
        assert_eq!(value["spotify"].as_object().unwrap().len(), 4);
        assert_eq!(
            value["spotify"]["nativeRedirectUri"],
            "https://bluefin.example/native/music/callback"
        );
        let absent = serde_json::to_value(Configuration::parse(None, None, None)).unwrap();
        assert_eq!(
            absent["spotify"],
            serde_json::json!({
                "configured": false, "code": "spotify_not_configured"
            })
        );
    }

    #[test]
    fn insecure_noncanonical_and_credential_redirects_fail_closed() {
        for uri in [
            "http://bluefin.example/callback",
            "bluefin://callback",
            "https://user@bluefin.example/callback",
            "https://bluefin.example/callback?token=x",
            "https://bluefin.example/callback#code",
            "https://bluefin.example:443/callback",
            "https://bluefin.example/../callback",
            "https://bluefin.example\\callback",
            "https://bluefin.example/callback\n",
        ] {
            assert!(!exact_redirect(uri), "{uri:?}");
            assert!(
                !Configuration::parse(Some("0123456789abcdef0123456789abcdef"), Some(uri), None)
                    .spotify
                    .configured
            );
        }
        assert!(exact_redirect("https://bluefin.example:8443/callback"));
        assert!(
            !Configuration::parse(
                Some("not-a-client-id"),
                Some("https://bluefin.example/callback"),
                None
            )
            .spotify
            .configured
        );
    }

    #[tokio::test]
    async fn anonymous_and_api_keys_cannot_read_configuration_or_compare_libraries() {
        for state in [
            crate::test_support::fake_state(),
            crate::test_support::elevated_fake_state(),
        ] {
            let router = router(state);
            for (method, path, body) in [
                ("GET", "/Bluefin/MusicServices/Configuration", ""),
                ("POST", "/Bluefin/MusicServices/Match", "{}"),
                (
                    "POST",
                    "/Bluefin/MusicServices/Additions",
                    r#"{"previous":[],"current":[]}"#,
                ),
                (
                    "POST",
                    "/Bluefin/MusicServices/Import",
                    r#"{"format":"json","text":"{}"}"#,
                ),
            ] {
                let response = router
                    .clone()
                    .oneshot(request(method, path, body))
                    .await
                    .unwrap();
                assert!(matches!(
                    response.status(),
                    StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
                ));
                assert_eq!(
                    response.headers()[header::CACHE_CONTROL],
                    "private, no-store"
                );
            }
        }
    }

    #[tokio::test]
    async fn authenticated_additions_use_shared_duplicate_semantics_and_do_not_cache() {
        let router = router(crate::test_support::authed_fake_state_with_policy(
            UserPolicy::default(),
        ));
        let response = router
            .oneshot(request(
                "POST",
                "/Bluefin/MusicServices/Additions",
                r#"{"previous":["a","a"],"current":["a","b","a","a"]}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
        let value: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap();
        assert_eq!(value, serde_json::json!({"indices":[1,3]}));
    }

    #[tokio::test]
    async fn authenticated_configuration_and_invalid_request_keep_account_boundary() {
        let router = router(crate::test_support::authed_fake_state_with_policy(
            UserPolicy::default(),
        ));
        let response = router
            .clone()
            .oneshot(request("GET", "/Bluefin/MusicServices/Configuration", ""))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let value: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap();
        assert_eq!(value["spotify"]["configured"], true);
        let response = router
            .clone()
            .oneshot(request(
                "POST",
                "/Bluefin/MusicServices/Additions",
                r#"{"previous":[],"current":["../invalid"]}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
        let response = router
            .oneshot(request(
                "POST",
                "/Bluefin/MusicServices/Additions",
                &format!(
                    r#"{{"previous":[],"current":[],"padding":"{}"}}"#,
                    "a".repeat(MAX_REQUEST_BYTES)
                ),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
    }
    #[tokio::test]
    async fn authenticated_match_returns_the_shared_conservative_decision() {
        let router = router(crate::test_support::authed_fake_state_with_policy(
            UserPolicy::default(),
        ));
        let body = serde_json::json!({
            "source":{"id":"source","title":"Song","artists":["Singer"],"isrc":"USAAA2600001"},
            "candidates":[{"id":"destination","title":"Song","artists":["Singer"],"isrc":"USAAA2600001","playable":true}]
        }).to_string();
        let response = router
            .oneshot(request("POST", "/Bluefin/MusicServices/Match", &body))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let value: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap();
        assert_eq!(value["kind"], "matched");
        assert_eq!(value["selectedId"], "destination");
    }

    #[tokio::test]
    async fn authenticated_import_returns_tracks_without_provider_credentials() {
        let router = router(crate::test_support::authed_fake_state_with_policy(
            UserPolicy::default(),
        ));
        let body =
            serde_json::json!({"format":"csv","text":"Title,Artist\n夜,Björk\n"}).to_string();
        let response = router
            .oneshot(request("POST", "/Bluefin/MusicServices/Import", &body))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let value: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap();
        assert_eq!(value["tracks"][0]["id"], "import-0");
        assert_eq!(value["tracks"][0]["title"], "夜");
        assert_eq!(value["tracks"][0]["artists"], serde_json::json!(["Björk"]));
    }
}
