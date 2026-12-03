//! Browser WebAuthn adapter for relying parties outside a native app's signed
//! associated domains. Browser success stores a proof; only the original mTLS
//! device can finish the invitation and obtain its device-bound descriptor.
use super::{
    Ceremony, Pending, Service, credential_state, digest, failed, id_valid, now, owner, storage,
    used,
};
use crate::{error::ApiError, state::AppState};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{StatusCode, header, request::Parts},
    response::{Html, IntoResponse, Response as HttpResponse},
    routing::{get, post},
};
use ferrofin_model::secret::Secret;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;
use webauthn_rs::prelude::Passkey;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserOptions {
    challenge: String,
    secret: String,
    // Used only for the first credential of the invitation's existing account.
    // Secret redacts diagnostics; the password never enters the pending record.
    password: Option<Secret>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserFinish {
    challenge: String,
    secret: String,
    credential: Value,
}
fn browser_origin(service: &Service, parts: &Parts) -> Result<(), ApiError> {
    service.ceremony_owner(false)?;
    if parts
        .headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        != Some(service.origin.as_str())
    {
        return Err(failed());
    }
    Ok(())
}
fn permits_capability(pending: &Pending, secret: &str) -> bool {
    if pending.native || !id_valid(secret) || pending.expires <= now() {
        return false;
    }
    let candidate = digest(secret.as_bytes());
    candidate
        .iter()
        .zip(pending.browser_secret_hash.iter())
        .fold(0u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}
fn permits(pending: &Pending, secret: &str) -> bool {
    !pending.browser_used && permits_capability(pending, secret)
}
pub(super) async fn live_browser_claim(
    service: &Service,
    request: &Pending,
) -> Result<(), ApiError> {
    let claim = service.invite_row(&request.invite).await?;
    if claim.get::<String, _>("State") != "claimed"
        || claim.get::<Option<Vec<u8>>, _>("ClaimedDevice").as_deref()
            != Some(request.peer.as_slice())
        || claim.get::<Option<Vec<u8>>, _>("ClaimRequestId").as_deref()
            != Some(request.begin_id.as_slice())
        || claim
            .get::<Option<Vec<u8>>, _>("ClaimRequestHash")
            .as_deref()
            != Some(request.begin_hash.as_slice())
    {
        return Err(used());
    }
    Ok(())
}
async fn verified_status(
    service: &Service,
    state: &AppState,
    request: &Pending,
) -> Result<Json<Value>, ApiError> {
    if request.browser_response.is_none() {
        return Err(failed());
    }
    match &request.ceremony {
        Ceremony::Login { user, .. } | Ceremony::EnrollLogin { user, .. } => {
            service.account_allowed(state, *user).await?;
        }
        Ceremony::Signup { .. } => {
            if !service.policy(state).await?.allow_signups {
                return Err(failed());
            }
        }
        Ceremony::VerifyAccount { .. } => return Err(failed()),
    }
    // Reconcile a lost Verify reply without releasing its stored credential.
    // Only the original device's signed Finish can issue the account session.
    Ok(Json(json!({"kind":"verified"})))
}
fn use_existing_passkey(
    service: &Service,
    request: &mut Pending,
    user: Uuid,
    keys: &[Passkey],
) -> Result<Json<Value>, ApiError> {
    let (public, private) = service
        .ceremony_owner(false)?
        .start_passkey_authentication(keys)
        .map_err(|_| failed())?;
    request.replace_ceremony(
        Ceremony::Login {
            user,
            state: private,
        },
        "assertion",
        &serde_json::to_value(public).map_err(storage)?,
    );
    Ok(Json(request.browser_options.clone()))
}
async fn options(
    State(state): State<AppState>,
    parts: Parts,
    Json(input): Json<BrowserOptions>,
) -> Result<Json<Value>, ApiError> {
    let service = owner(&state)?;
    browser_origin(service, &parts)?;
    if !id_valid(&input.challenge) {
        return Err(failed());
    }
    let _permit = service
        .operations
        .try_acquire()
        .map_err(|_| ApiError::ServiceUnavailable("Please retry shortly.".into()))?;
    let (user, account) = {
        let _gate = service.gate.lock().await;
        service.live().await?;
        let mut pending = service.pending.lock().await;
        let request = pending
            .get_mut(&input.challenge)
            .filter(|p| permits_capability(p, &input.secret))
            .ok_or_else(failed)?;
        live_browser_claim(service, request).await?;
        if request.browser_used {
            return verified_status(service, &state, request).await;
        }
        let Ceremony::VerifyAccount { user } = request.ceremony else {
            return Ok(Json(request.browser_options.clone()));
        };
        service.account_allowed(&state, user).await?;
        let keys = service.credentials(user).await?;
        if !keys.is_empty() {
            return use_existing_passkey(service, request, user, &keys);
        }
        let account = state.users.get_user_by_id(user).await?.ok_or_else(failed)?;
        if input.password.is_none() {
            return Ok(Json(json!({
                "kind":"account_verification",
                "username":account.username,
                "publicKey":null,
            })));
        }
        (user, account)
    };
    let password = input.password.ok_or_else(failed)?;
    if password.expose().is_empty() || password.expose().len() > 512 {
        return Err(failed());
    }
    // Use the account owner's providers, lockout, backoff and remote policy.
    // Its per-user authentication lock must not hold the mesh service gate.
    let verified = state
        .users
        .authenticate_user(
            &account.username,
            password.expose(),
            &state.client_address(&parts).to_string(),
            true,
        )
        .await?
        .ok_or_else(failed)?;
    drop(password);
    if Uuid::parse_str(&verified.id).map_err(|_| failed())? != user {
        return Err(failed());
    }
    let verified_state = credential_state(
        &verified.username,
        &verified.authentication_provider_id,
        verified.password.as_deref(),
    );
    finish_account_verification(
        service,
        &state,
        &input.challenge,
        &input.secret,
        user,
        verified_state,
    )
    .await
}
async fn finish_account_verification(
    service: &Service,
    state: &AppState,
    challenge: &str,
    secret: &str,
    user: Uuid,
    verified_state: [u8; 32],
) -> Result<Json<Value>, ApiError> {
    let _gate = service.gate.lock().await;
    service.live().await?;
    let mut pending = service.pending.lock().await;
    let request = pending
        .get_mut(challenge)
        .filter(|p| permits(p, secret))
        .ok_or_else(failed)?;
    live_browser_claim(service, request).await?;
    if !matches!(request.ceremony, Ceremony::VerifyAccount { user: current } if current == user) {
        // Another successful request may have prepared this same ceremony.
        return Ok(Json(request.browser_options.clone()));
    }
    service.account_allowed(state, user).await?;
    let current = state.users.get_user_by_id(user).await?.ok_or_else(failed)?;
    if credential_state(
        &current.username,
        &current.authentication_provider_id,
        current.password.as_deref(),
    ) != verified_state
    {
        return Err(failed());
    }
    let keys = service.credentials(user).await?;
    if !keys.is_empty() {
        return use_existing_passkey(service, request, user, &keys);
    }
    let (public, private) = service
        .ceremony_owner(false)?
        .start_passkey_registration(user, &current.username, &current.username, None)
        .map_err(|_| failed())?;
    request.replace_ceremony(
        Ceremony::EnrollLogin {
            user,
            credential_state: verified_state,
            state: private,
        },
        "registration",
        &serde_json::to_value(public).map_err(storage)?,
    );
    Ok(Json(request.browser_options.clone()))
}
async fn verify(
    State(state): State<AppState>,
    parts: Parts,
    Json(input): Json<BrowserFinish>,
) -> Result<StatusCode, ApiError> {
    let service = owner(&state)?;
    browser_origin(service, &parts)?;
    let _permit = service
        .operations
        .try_acquire()
        .map_err(|_| ApiError::ServiceUnavailable("Please retry shortly.".into()))?;
    let _gate = service.gate.lock().await;
    service.live().await?;
    if !id_valid(&input.challenge) {
        return Err(failed());
    }
    let mut pending = service.pending.lock().await;
    let request = pending
        .get_mut(&input.challenge)
        .filter(|p| permits(p, &input.secret))
        .ok_or_else(failed)?;
    live_browser_claim(service, request).await?;
    match &request.ceremony {
        Ceremony::VerifyAccount { .. } => return Err(failed()),
        Ceremony::EnrollLogin {
            user,
            state: ceremony,
            ..
        } => {
            service.account_allowed(&state, *user).await?;
            let credential =
                serde_json::from_value(input.credential.clone()).map_err(|_| failed())?;
            service
                .ceremony_owner(false)?
                .finish_passkey_registration(&credential, ceremony)
                .map_err(|_| failed())?;
        }
        Ceremony::Login {
            state: ceremony, ..
        } => {
            let credential =
                serde_json::from_value(input.credential.clone()).map_err(|_| failed())?;
            service
                .ceremony_owner(false)?
                .finish_passkey_authentication(&credential, ceremony)
                .map_err(|_| failed())?;
        }
        Ceremony::Signup {
            state: ceremony, ..
        } => {
            let credential =
                serde_json::from_value(input.credential.clone()).map_err(|_| failed())?;
            service
                .ceremony_owner(false)?
                .finish_passkey_registration(&credential, ceremony)
                .map_err(|_| failed())?;
        }
    }
    request.browser_response = Some(input.credential);
    request.browser_used = true;
    Ok(StatusCode::NO_CONTENT)
}
async fn page(State(state): State<AppState>) -> Result<HttpResponse, ApiError> {
    owner(&state)?.ceremony_owner(false)?;
    Ok(([
        (header::CONTENT_SECURITY_POLICY,"default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"),
        (header::REFERRER_POLICY,"no-referrer"),
    ],Html(include_str!("bluefin_account_web/mesh-passkey.html"))).into_response())
}
async fn script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("bluefin_account_web/mesh-passkey.js"),
    )
}
pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/Bluefin/Accounts/Mesh/Passkey", get(page))
        .route("/Bluefin/Accounts/Mesh/Passkey/client.js", get(script))
        .route("/Bluefin/Accounts/Mesh/Passkey/Options", post(options))
        .route("/Bluefin/Accounts/Mesh/Passkey/Verify", post(verify))
        .layer(DefaultBodyLimit::max(32768))
}
