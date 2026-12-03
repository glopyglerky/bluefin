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
        "service": request.service(),
        "automaticReturn": request.return_invitation.is_some(),
        "requestHash": super::hex(&request.request_hash().map_err(|_| failed())?),
        "singleUse": false
    }))
}

async fn require_account(
    state: &AppState,
    auth: &ferrofin_traits::options::AuthorizationInfo,
) -> Result<Uuid, ApiError> {
    if auth.is_api_key {
        return Err(failed());
    }
    let user = auth
        .user
        .as_ref()
        .and_then(|user| Uuid::parse_str(&user.id).ok())
        .ok_or_else(failed)?;
    owner(state)?.account_allowed(state, user).await?;
    Ok(user)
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReturnInput {
    device_request: String,
    code: String,
    delivery_id: String,
}
enum ReturnError {
    Api(ApiError),
    Expired,
}
impl From<ApiError> for ReturnError {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}
impl axum::response::IntoResponse for ReturnError {
    fn into_response(self) -> axum::response::Response {
        match self {
            Self::Api(error) => error.into_response(),
            Self::Expired => (
                axum::http::StatusCode::GONE,
                Json(json!({"error":"This device approval has expired or was revoked."})),
            )
                .into_response(),
        }
    }
}
fn invalid_return() -> ReturnError {
    ApiError::BadRequest("This approval does not match the saved device request.".into()).into()
}
fn return_error(error: bluefin_mesh_connect::Error) -> ReturnError {
    match error {
        bluefin_mesh_connect::Error::Expired => ReturnError::Expired,
        _ => invalid_return(),
    }
}
static RETURN_DELIVERIES: Semaphore = Semaphore::const_new(1);
async fn deliver_approval(
    State(state): State<AppState>,
    RequireAuth(auth): RequireAuth,
    Json(input): Json<ReturnInput>,
) -> Result<Json<Value>, ReturnError> {
    let user = require_account(&state, &auth).await?;
    let request = DeviceApprovalRequest::parse(&input.device_request).map_err(return_error)?;
    request
        .validate_at(u64::try_from(now()).map_err(|_| ReturnError::Expired)?)
        .map_err(return_error)?;
    let approval = bluefin_mesh_connect::ConnectInvite::parse(&input.code).map_err(return_error)?;
    if request.return_invitation.is_none() || !super::id_valid(&input.delivery_id) {
        return Err(invalid_return());
    }
    let mut delivery_id = [0; 32];
    for (index, byte) in delivery_id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&input.delivery_id[index * 2..index * 2 + 2], 16)
            .map_err(|_| invalid_return())?;
    }
    if delivery_id == [0; 32] {
        return Err(invalid_return());
    }
    let _permit = RETURN_DELIVERIES.try_acquire().map_err(|_| {
        ApiError::ServiceUnavailable("Please retry approval delivery shortly.".into())
    })?;
    let service = owner(&state)?;
    service
        .validate_approval_return(&state, user, &request, &approval)
        .await?;
    let policy =
        bluefin_mesh_connect::native::RelayPolicy::allowlist(service.address.relay_urls.clone())
            .map_err(|_| invalid_return())?;
    let receipt = bluefin_mesh_connect::native::approval_return::deliver(
        &request,
        &approval,
        &service.approval_return_identity,
        policy,
        delivery_id,
    )
    .await
    .map_err(|error| match error {
        bluefin_mesh_connect::Error::Expired => ReturnError::Expired,
        bluefin_mesh_connect::Error::InvalidFields
        | bluefin_mesh_connect::Error::Authentication => invalid_return(),
        _ => ApiError::ServiceUnavailable(
            "The receiving device is not ready. Retry the same approval.".into(),
        )
        .into(),
    })?;
    Ok(Json(serde_json::to_value(receipt).map_err(storage)?))
}

impl super::Service {
    async fn validate_approval_return(
        &self,
        state: &AppState,
        user: Uuid,
        request: &DeviceApprovalRequest,
        invite: &bluefin_mesh_connect::ConnectInvite,
    ) -> Result<(), ReturnError> {
        use bluefin_mesh_connect::InviteIntent;
        use sqlx::Row;
        let _gate = self.gate.lock().await;
        let _policy_gate = state.account_gate.lock().await;
        self.live().await.map_err(|_| ReturnError::Expired)?;
        self.account_allowed(state, user).await?;
        crate::mesh_transport::require_network(state)?;
        invite
            .validate_at(u64::try_from(now()).map_err(|_| ReturnError::Expired)?)
            .map_err(return_error)?;
        if invite.intent != InviteIntent::DeviceApproval
            || invite.service != super::SERVICE
            || invite.expires_at_unix_ms > request.expires_at_unix_ms
            || invite.authority_id != self.authority
            || invite.authority_generation != self.generation
            || invite.authority_epoch != self.epoch
            || invite.endpoint_id != self.address.endpoint_id
            || invite.server_certificate_sha256 != self.address.server_certificate_sha256
        {
            return Err(invalid_return());
        }
        let code = invite.to_code().map_err(return_error)?;
        let row = sqlx::query(
            "SELECT UserId,State,DeviceApprovalFingerprint,OutcomeId,ClaimedDevice
             FROM BluefinMeshInvites WHERE Id=? AND Epoch=? AND CapsuleHash=? AND Intent='login'
             AND Expires>? AND State IN ('issued','consumed')",
        )
        .bind(invite.invitation_id.to_vec())
        .bind(self.epoch.to_vec())
        .bind(super::digest(code.as_bytes()).to_vec())
        .bind(now())
        .fetch_optional(self.db.pool())
        .await
        .map_err(storage)?
        .ok_or(ReturnError::Expired)?;
        if row.get::<Option<String>, _>("UserId").as_deref() != Some(&super::guid_to_db(user))
            || row
                .get::<Option<Vec<u8>>, _>("DeviceApprovalFingerprint")
                .as_deref()
                != Some(request.recipient_fingerprint.as_slice())
        {
            return Err(invalid_return());
        }
        if row.get::<String, _>("State") == "consumed" {
            let peer: Vec<u8> = row
                .get::<Option<Vec<u8>>, _>("ClaimedDevice")
                .ok_or(ReturnError::Expired)?;
            if super::digest(&peer) != request.recipient_fingerprint {
                return Err(invalid_return());
            }
            let active: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM BluefinMeshSessions
                 WHERE Id=? AND UserId=? AND DevicePublicKey=? AND Revoked=0 AND Expires>?)",
            )
            .bind(row.get::<Option<String>, _>("OutcomeId"))
            .bind(super::guid_to_db(user))
            .bind(peer)
            .bind(now())
            .fetch_one(self.db.pool())
            .await
            .map_err(storage)?;
            if !active {
                return Err(ReturnError::Expired);
            }
        }
        Ok(())
    }
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/Bluefin/Accounts/Mesh/DeviceRequest/Deliver",
            post(deliver_approval).layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/Bluefin/Accounts/Mesh/DeviceRequest/Preview",
            post(preview),
        )
        .route(
            "/Bluefin/Accounts/Mesh/DeviceRequest/Image",
            post(image).layer(DefaultBodyLimit::max(MAX_IMAGE_BYTES)),
        )
}
