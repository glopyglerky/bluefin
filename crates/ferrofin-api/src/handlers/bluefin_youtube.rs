//! Eligibility for the official YouTube embedded player. The two entry points
//! share provider configuration but do not share admission authority.
use crate::{auth::RequireAuth, error::ApiError, extract::Query, state::AppState};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, header},
    response::IntoResponse,
    routing::{get, post},
};
use bluefin_contract::youtube::{
    Availability, Preparation, PrepareRequest, PublicAvailability, PublicBrowseAvailability,
    PublicEligibility, PublicKind, PublicSource, PublicSourceKind, PublicSourcePage,
    valid_public_source_cursor, valid_video_id,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NoQuery {}
impl crate::extract::QueryParameters for NoQuery {
    const COLLECTIONS: &'static [(&'static str, char)] = &[];
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowseQuery {
    cursor: Option<String>,
}
impl crate::extract::QueryParameters for BrowseQuery {
    const COLLECTIONS: &'static [(&'static str, char)] = &[];
}

fn carries_account_authority(headers: &HeaderMap) -> bool {
    headers.keys().any(|name| {
        let name = name.as_str();
        name.contains("authorization")
            || name.contains("cookie")
            || name.contains("token")
            || name.contains("api-key")
    })
}

async fn prepare(
    State(state): State<AppState>,
    RequireAuth(auth): RequireAuth,
    Query(_): Query<NoQuery>,
    Json(request): Json<PrepareRequest>,
) -> Result<axum::response::Response, ApiError> {
    if auth.is_api_key
        || !auth.is_authenticated
        || auth.user_id().is_nil()
        || !auth
            .user_policy
            .as_ref()
            .is_some_and(|p| p.enable_media_playback)
    {
        return Err(ApiError::Forbidden(
            "A current account with media playback access is required".into(),
        ));
    }
    if !valid_video_id(&request.video_id) {
        return Err(ApiError::BadRequest(
            "Invalid YouTube video identity".into(),
        ));
    }
    let value = match state.youtube() {
        Some(service) => service.prepare(auth.user_id(), &request.video_id).await,
        None => Preparation::unavailable(&request.video_id, Availability::NotConfigured),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(value)).into_response())
}

async fn public_prepare(
    State(state): State<AppState>,
    Path((kind, id)): Path<(String, String)>,
    Query(_): Query<NoQuery>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    let kind = match kind.as_str() {
        "video" => PublicKind::Video,
        "playlist" => PublicKind::Playlist,
        _ => {
            return Err(ApiError::BadRequest(
                "Choose a public YouTube video or playlist".into(),
            ));
        }
    };
    if !kind.valid_id(&id) || carries_account_authority(&headers) {
        return Err(ApiError::BadRequest(
            "Public YouTube eligibility accepts only a public identity".into(),
        ));
    }
    let value = match state.youtube() {
        Some(service) => service.prepare_public(kind, &id).await,
        None => PublicEligibility::unavailable(kind, &id, PublicAvailability::NotConfigured),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(value)).into_response())
}

async fn public_catalog(
    State(state): State<AppState>,
    Path((kind, id)): Path<(String, String)>,
    Query(query): Query<BrowseQuery>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    let bad_request =
        || ApiError::BadRequest("Choose a valid public YouTube source and cursor".into());
    let kind = match kind.as_str() {
        "channel" => PublicSourceKind::Channel,
        "handle" => PublicSourceKind::Handle,
        "playlist" => PublicSourceKind::Playlist,
        _ => return Err(bad_request()),
    };
    if carries_account_authority(&headers)
        || query
            .cursor
            .as_deref()
            .is_some_and(|cursor| !valid_public_source_cursor(cursor))
    {
        return Err(bad_request());
    }
    let source = PublicSource::from_identity(kind, &id).ok_or_else(bad_request)?;
    let page = match state.youtube() {
        Some(service) => service.browse_public(source, query.cursor.as_deref()).await,
        None => PublicSourcePage::unavailable(source, PublicBrowseAvailability::NotConfigured),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(page)).into_response())
}

/// Neither endpoint accepts a key or a provider URL from the client.
pub fn register(router: Router<AppState>) -> Router<AppState> {
    router.route(
        "/Bluefin/YouTube/Prepare",
        post(prepare).layer(DefaultBodyLimit::max(1024)),
    )
}

/// Anonymous provider metadata has no account middleware or session activity.
/// The parent router applies the same trusted-client network policy as all
/// public catalog reads before mounting this route.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/Bluefin/Public/YouTube/{kind}/{id}", get(public_prepare))
        .route(
            "/Bluefin/Public/YouTube/Catalog/{kind}/{id}",
            get(public_catalog),
        )
}
