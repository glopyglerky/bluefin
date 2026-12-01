//! Authenticated preview only. Issuance remains a separate explicit account action.
use super::{
    ApiError, AppState, Deserialize, Json, RequireAuth, Router, Semaphore, State, Uuid, Value,
    failed, json, now, owner, post, storage,
};
use axum::{body::Bytes, extract::DefaultBodyLimit};
use bluefin_mesh_connect::{ConnectCode, DeviceApprovalRequest, decode_connect_qr_image};

const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
static IMAGE_DECODERS: Semaphore = Semaphore::const_new(2);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    code: String,
}

pub(super) fn parse(code: &str) -> Result<DeviceApprovalRequest, ApiError> {
    let invalid = || {
        ApiError::BadRequest(
            "This Bluefin device request is invalid or expired. Ask the device for a new one."
                .into(),
        )
    };
    let at = u64::try_from(now()).map_err(|_| invalid())?;
    DeviceApprovalRequest::parse_at(code, at).map_err(|_| invalid())
}

fn describe(request: &DeviceApprovalRequest) -> Result<Value, ApiError> {
    request
        .validate_at(u64::try_from(now()).map_err(|_| failed())?)
        .map_err(|_| failed())?;
    Ok(json!({
        "code": request.to_code().map_err(|_| failed())?,
        "deviceLabel": request.device_label,
        "expiresAtUnixMs": request.expires_at_unix_ms,
        "intent": "device_request",
        "service": bluefin_mesh_connect::approval_request::SERVICE,
        "singleUse": false
    }))
}

async fn require_account(
    state: &AppState,
    auth: &ferrofin_traits::options::AuthorizationInfo,
) -> Result<(), ApiError> {
    if auth.is_api_key {
        return Err(failed());
    }
    let user = auth
        .user
        .as_ref()
        .and_then(|user| Uuid::parse_str(&user.id).ok())
        .ok_or_else(failed)?;
    owner(state)?.account_allowed(state, user).await
}

async fn preview(
    State(state): State<AppState>,
    RequireAuth(auth): RequireAuth,
    Json(input): Json<Input>,
) -> Result<Json<Value>, ApiError> {
    require_account(&state, &auth).await?;
    Ok(Json(describe(&parse(&input.code)?)?))
}

async fn image(
    State(state): State<AppState>,
    RequireAuth(auth): RequireAuth,
    bytes: Bytes,
) -> Result<Json<Value>, ApiError> {
    require_account(&state, &auth).await?;
    let permit = IMAGE_DECODERS
        .try_acquire()
        .map_err(|_| ApiError::ServiceUnavailable("Please retry the QR image shortly.".into()))?;
    let request = tokio::task::spawn_blocking(move || {
        // The permit follows the blocking decoder even if its caller disconnects.
        let _permit = permit;
        match decode_connect_qr_image(&bytes)? {
            ConnectCode::DeviceRequest(request) => Ok(request),
            ConnectCode::Invitation(_) => Err(bluefin_mesh_connect::Error::InvalidFields),
        }
    })
    .await
    .map_err(storage)?
    .map_err(|_| {
        ApiError::BadRequest(
            "Choose an image containing exactly one Bluefin device request QR code.".into(),
        )
    })?;
    Ok(Json(describe(&request)?))
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/Bluefin/Accounts/Mesh/DeviceRequest/Preview",
            post(preview),
        )
        .route(
            "/Bluefin/Accounts/Mesh/DeviceRequest/Image",
            post(image).layer(DefaultBodyLimit::max(MAX_IMAGE_BYTES)),
        )
}
