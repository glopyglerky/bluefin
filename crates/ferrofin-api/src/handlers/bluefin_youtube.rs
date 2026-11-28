//! Authenticated, read-only eligibility for the official YouTube embedded player.
use crate::{auth::RequireAuth, error::ApiError, extract::Query, state::AppState};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::header,
    response::IntoResponse,
    routing::post,
};
use bluefin_contract::youtube::{Availability, Preparation, PrepareRequest, valid_video_id};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NoQuery {}
impl crate::extract::QueryParameters for NoQuery {
    const COLLECTIONS: &'static [(&'static str, char)] = &[];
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

/// Registers the user-session endpoint. It accepts no key, provider URL or account ID.
pub fn register(router: Router<AppState>) -> Router<AppState> {
    router.route(
        "/Bluefin/YouTube/Prepare",
        post(prepare).layer(DefaultBodyLimit::max(1024)),
    )
}
