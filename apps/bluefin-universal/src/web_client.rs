//! Narrow Rust protocol adapter for the progressive native-style web view.
//! DOM events never receive device seeds or perform a cryptographic fallback.
use crate::{
    mesh,
    playback::Selection,
    protocol::{Item, Session},
    service::{Command, Service},
};
use serde_json::{Value, json};
use std::{cell::RefCell, time::Duration};
use wasm_bindgen::prelude::*;

thread_local! { static PLAYER: RefCell<Option<(String, Service)>> = const { RefCell::new(None) }; }
fn error(value: String) -> JsValue {
    JsValue::from_str(&value)
}
fn serialize(value: Value) -> String {
    value.to_string()
}
fn progress(value: mesh::Progress) -> String {
    serialize(match value {
        mesh::Progress::Empty => json!({"kind":"empty"}),
        mesh::Progress::AccountUnavailable => {
            json!({"kind":"empty","reason":"account_unavailable"})
        }
        mesh::Progress::ClaimExpired => json!({"kind":"empty","reason":"claim_expired"}),
        mesh::Progress::Pairing(step) => {
            json!({"kind":"pairing","awaitingPassword":step.awaiting_password,"accountName":step.account_name,
            "awaitingApproval":step.awaiting_approval,"needsBeginRetry":step.needs_begin_retry,
            "needsFinishRetry":step.needs_finish_retry,"deviceEnrollment":step.device_enrollment,
            "needsFreshCode":step.needs_fresh_code,"awaitingDeviceApproval":step.awaiting_device_approval})
        }
        mesh::Progress::Connected(session) => json!({"kind":"connected","handle":session.token,
            "origin":session.base,"user":session.user}),
    })
}
/// Read-only fixed public metadata. No account or media proxy is constructed.
#[wasm_bindgen(js_name = webPublicLiveChannels)]
pub fn public_live_channels() -> Result<String, JsValue> {
    bluefin_catalog::public_live::dispatch(&json!({"operation": "publicLiveChannels"}))
        .map(serialize)
        .map_err(|message| JsValue::from_str(message))
}
#[wasm_bindgen(js_name = webPublicLiveChannel)]
pub fn public_live_channel(id: String) -> Result<String, JsValue> {
    bluefin_catalog::public_live::dispatch(
        &json!({"operation": "publicLiveChannel", "channelId": id}),
    )
    .map(serialize)
    .map_err(|message| JsValue::from_str(message))
}

/// Free-library transports receive only fixed provider URLs from portable policy.
#[wasm_bindgen(js_name = webFreeLibraryPrepare)]
pub fn free_library_prepare(input: String) -> Result<String, JsValue> {
    if input.len() > 16384 {
        return Err(JsValue::from_str("Free library request limit"));
    }
    let value: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid free library request"))?;
    let request =
        bluefin_catalog::free_libraries::Request::parse(&value).map_err(JsValue::from_str)?;
    if let Some(response) =
        bluefin_catalog::free_libraries::local_response(&request).map_err(JsValue::from_str)?
    {
        return Ok(json!({"response":response}).to_string());
    }
    let url = bluefin_catalog::free_libraries::provider_url(&request).map_err(JsValue::from_str)?;
    Ok(
        json!({"url":url.as_str(),"maxBytes":bluefin_catalog::free_libraries::MAX_BODY_BYTES,
        "sourceId":request.source_id})
        .to_string(),
    )
}
#[wasm_bindgen(js_name = webFreeLibraryComplete)]
pub fn free_library_complete(input: String, body: String) -> Result<String, JsValue> {
    if input.len() > 16384 || body.len() > bluefin_catalog::free_libraries::MAX_BODY_BYTES {
        return Err(JsValue::from_str("Free library response limit"));
    }
    let value: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid free library request"))?;
    let request =
        bluefin_catalog::free_libraries::Request::parse(&value).map_err(JsValue::from_str)?;
    let body: Value = if request.source().map_err(JsValue::from_str)? == "dvids" {
        Value::String(body)
    } else {
        serde_json::from_str(&body)
            .map_err(|_| JsValue::from_str("Invalid free library response"))?
    };
    bluefin_catalog::free_libraries::remote_response(&request, &body)
        .map(serialize)
        .map_err(JsValue::from_str)
}

/// Full text is fetched through the bounded anonymous service because the
/// reviewed publisher mirror does not grant browser CORS access.
#[wasm_bindgen(js_name = webFreeBookPrepare)]
pub fn free_book_prepare(input: String) -> Result<String, JsValue> {
    if input.len() > 4096 {
        return Err(JsValue::from_str("Book request limit"));
    }
    let input: Value =
        serde_json::from_str(&input).map_err(|_| JsValue::from_str("Invalid book selection"))?;
    bluefin_catalog::free_books::prepare(&input)
        .map(|selection| selection.descriptor().to_string())
        .map_err(JsValue::from_str)
}
#[wasm_bindgen(js_name = webFreeBookComplete)]
pub fn free_book_complete(input: String, response: String) -> Result<String, JsValue> {
    if input.len() > 4096 || response.len() > 2 * 1024 * 1024 {
        return Err(JsValue::from_str("Book response limit"));
    }
    let input: Value =
        serde_json::from_str(&input).map_err(|_| JsValue::from_str("Invalid book selection"))?;
    let response: Value = serde_json::from_str(&response)
        .map_err(|_| JsValue::from_str("Invalid complete book response"))?;
    bluefin_catalog::free_books::complete_response(&input, &response)
        .map(serialize)
        .map_err(JsValue::from_str)
}

/// Complete document/image reads use the anonymous service and remain bound to a canonical item.
#[wasm_bindgen(js_name = webPublicResourcePrepare)]
pub fn public_resource_prepare(input: String) -> Result<String, JsValue> {
    if input.len() > 16384 {
        return Err(JsValue::from_str("Public resource request limit"));
    }
    let input: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid resource selection"))?;
    bluefin_catalog::public_resources::prepare(&input)
        .map(serialize)
        .map_err(JsValue::from_str)
}
#[wasm_bindgen(js_name = webPublicResourceComplete)]
pub fn public_resource_complete(input: String, response: String) -> Result<String, JsValue> {
    if input.len() > 16384 || response.len() > bluefin_catalog::public_resources::MAX_RESPONSE_BYTES
    {
        return Err(JsValue::from_str("Public resource response limit"));
    }
    let input: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid resource selection"))?;
    let response: Value = serde_json::from_str(&response)
        .map_err(|_| JsValue::from_str("Invalid resource response"))?;
    bluefin_catalog::public_resources::complete_response(&input, &response)
        .map(serialize)
        .map_err(JsValue::from_str)
}

/// Portable public-feed requests never receive account credentials.
#[wasm_bindgen(js_name = webExternalSourcePrepare)]
pub fn external_source_prepare(input: String) -> Result<String, JsValue> {
    if input.len() > 16384 {
        return Err(JsValue::from_str("Public source request limit"));
    }
    let value: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid public source request"))?;
    bluefin_catalog::external_sources::prepare(&value)
        .map(serialize)
        .map_err(JsValue::from_str)
}
#[wasm_bindgen(js_name = webExternalSourceComplete)]
pub fn external_source_complete(input: String, body: String) -> Result<String, JsValue> {
    if input.len() > 16384 || body.len() > 8 * 1024 * 1024 {
        return Err(JsValue::from_str("Public source response limit"));
    }
    let value: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid public source request"))?;
    bluefin_catalog::external_sources::complete(&value, &body)
        .map(serialize)
        .map_err(JsValue::from_str)
}

/// Public sports host transport receives only an exact fixed route from Rust.
#[wasm_bindgen(js_name = webPublicSportsPrepare)]
pub fn public_sports_prepare(input: String) -> Result<String, JsValue> {
    if input.len() > 16384 {
        return Err(JsValue::from_str("Public sports request limit"));
    }
    let value: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid public sports request"))?;
    bluefin_catalog::sports::prepare(&value)
        .map(serialize)
        .map_err(error)
}
#[wasm_bindgen(js_name = webPublicSportsComplete)]
pub fn public_sports_complete(input: String, body: String) -> Result<String, JsValue> {
    if input.len() > 16384 || body.len() as u64 > bluefin_catalog::sports::MAX_RESPONSE_BYTES {
        return Err(JsValue::from_str("Public sports response limit"));
    }
    let value: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid public sports request"))?;
    let now = js_sys::Date::now();
    if !now.is_finite() || now < 0.0 {
        return Err(JsValue::from_str("The device clock is unavailable"));
    }
    bluefin_catalog::sports::complete(&value, body.as_bytes(), (now / 1000.0) as u64)
        .map(serialize)
        .map_err(error)
}

/// Public YouTube parsing and eligibility share the native contract. No account,
/// provider credential or media URL is accepted by this browser boundary.
#[wasm_bindgen(js_name = webPublicYouTubePrepare)]
pub fn public_youtube_prepare(input: String) -> Result<String, JsValue> {
    if input.len() > 4096 {
        return Err(JsValue::from_str("Public YouTube request limit"));
    }
    let request: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid public YouTube request"))?;
    let selection =
        bluefin_contract::youtube::public_prepare(&request).map_err(JsValue::from_str)?;
    serde_json::to_string(&selection).map_err(|_| JsValue::from_str("Invalid YouTube selection"))
}

#[wasm_bindgen(js_name = webPublicYouTubeComplete)]
pub fn public_youtube_complete(input: String, body: String) -> Result<String, JsValue> {
    if input.len() > 4096 || body.len() > 65536 {
        return Err(JsValue::from_str("Public YouTube response limit"));
    }
    let request: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid public YouTube request"))?;
    let selection =
        bluefin_contract::youtube::public_prepare(&request).map_err(JsValue::from_str)?;
    let eligibility: bluefin_contract::youtube::PublicEligibility = serde_json::from_str(&body)
        .map_err(|_| JsValue::from_str("Invalid public YouTube eligibility"))?;
    if eligibility.schema_version != 1
        || eligibility.kind != selection.kind
        || eligibility.id != selection.id
        || eligibility.videos.len() > bluefin_contract::youtube::MAX_PUBLIC_PLAYLIST_ITEMS
    {
        return Err(JsValue::from_str("YouTube selection changed"));
    }
    let now = js_sys::Date::now();
    if !now.is_finite() || now < 0.0 {
        return Err(JsValue::from_str("The device clock is unavailable"));
    }
    Ok(json!({
        "allowed": eligibility.allows_player(&selection, (now / 1000.0) as u64),
        "eligibility": eligibility
    })
    .to_string())
}

/// Catalog identities and pages use the same checked source contract on every
/// client. The browser may supply neither provider URLs nor private authority.
#[wasm_bindgen(js_name = webPublicYouTubeSourcePrepare)]
pub fn public_youtube_source_prepare(input: String) -> Result<String, JsValue> {
    if input.len() > 4096 {
        return Err(JsValue::from_str("Public YouTube source request limit"));
    }
    let request: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid public YouTube source request"))?;
    let source =
        bluefin_contract::youtube::public_source_prepare(&request).map_err(JsValue::from_str)?;
    serde_json::to_string(&source).map_err(|_| JsValue::from_str("Invalid YouTube source"))
}

#[wasm_bindgen(js_name = webPublicYouTubeSourceComplete)]
pub fn public_youtube_source_complete(input: String, body: String) -> Result<String, JsValue> {
    if input.len() > 4096 || body.len() > 65536 {
        return Err(JsValue::from_str("Public YouTube catalog response limit"));
    }
    let request: Value = serde_json::from_str(&input)
        .map_err(|_| JsValue::from_str("Invalid public YouTube source request"))?;
    let source =
        bluefin_contract::youtube::public_source_prepare(&request).map_err(JsValue::from_str)?;
    let page: bluefin_contract::youtube::PublicSourcePage = serde_json::from_str(&body)
        .map_err(|_| JsValue::from_str("Invalid public YouTube catalog page"))?;
    let now = js_sys::Date::now();
    if !now.is_finite() || now < 0.0 {
        return Err(JsValue::from_str("The device clock is unavailable"));
    }
    if !page.matches(&source, (now / 1000.0) as u64) {
        return Err(JsValue::from_str(
            "The YouTube catalog returned a different, incomplete or expired page",
        ));
    }
    serde_json::to_string(&page).map_err(|_| JsValue::from_str("Invalid YouTube catalog page"))
}

/// Validate an invitation without selecting storage or beginning its device claim.
#[wasm_bindgen(js_name = webMeshCheckInvitation)]
pub fn check_invitation(code: String) -> Result<(), JsValue> {
    mesh::check_invitation(&code).map_err(error)
}
#[wasm_bindgen(js_name = webMeshBegin)]
pub async fn begin(code: String, name: String, remember: bool) -> Result<String, JsValue> {
    mesh::begin(code, name, remember)
        .await
        .map(progress)
        .map_err(error)
}
#[wasm_bindgen(js_name = webMeshResume)]
pub async fn resume(remembered: bool) -> Result<String, JsValue> {
    (if remembered {
        mesh::resume_remembered().await
    } else {
        mesh::resume().await
    })
    .map(progress)
    .map_err(error)
}
#[wasm_bindgen(js_name = webMeshProceed)]
pub async fn proceed(password: Option<String>) -> Result<String, JsValue> {
    mesh::proceed_with_password(password)
        .await
        .map(progress)
        .map_err(error)
}

#[wasm_bindgen(js_name = webMeshDiscard)]
pub async fn discard() -> Result<String, JsValue> {
    mesh::discard().await.map(progress).map_err(error)
}
#[wasm_bindgen(js_name = webMeshRequestAccess)]
pub async fn request_access(remember: bool) -> Result<String, JsValue> {
    mesh::request_access(remember)
        .await
        .map(serialize)
        .map_err(error)
}
#[wasm_bindgen(js_name = webMeshApprovalStatus)]
pub async fn approval_status() -> Result<String, JsValue> {
    mesh::request_status().await.map(serialize).map_err(error)
}
#[wasm_bindgen(js_name = webMeshApprovalDeliver)]
pub async fn approval_deliver(request_code: String, code: String) -> Result<String, JsValue> {
    if request_code.len() > 2048 || code.len() > 3072 {
        return Err(JsValue::from_str("Device approval size limit."));
    }
    mesh::deliver_approval(request_code, code)
        .await
        .map(serialize)
        .map_err(error)
}
#[wasm_bindgen(js_name = webMeshApprovalDeliveryResume)]
pub async fn approval_delivery_resume() -> Result<String, JsValue> {
    mesh::resume_delivery().await.map(serialize).map_err(error)
}

#[wasm_bindgen(js_name = webMeshApprovalSuspend)]
pub fn approval_suspend() {
    mesh::suspend_approval();
}

#[wasm_bindgen(js_name = webMeshCancelPasskey)]
pub fn cancel_passkey() {
    mesh::cancel_passkey();
}
#[wasm_bindgen(js_name = webMeshImage)]
pub fn decode_image(bytes: &[u8]) -> Result<String, JsValue> {
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(JsValue::from_str(
            "Choose a PNG or JPEG smaller than 8 MiB.",
        ));
    }
    mesh::image_code(bytes).map_err(error)
}
#[wasm_bindgen(js_name = webMeshRequest)]
pub async fn request(
    handle: String,
    method: String,
    path: String,
    query: String,
    body: Option<String>,
) -> Result<String, JsValue> {
    if query.len() > 8192 {
        return Err(JsValue::from_str("Request limit."));
    }
    let query: Vec<(String, String)> =
        serde_json::from_str(&query).map_err(|_| JsValue::from_str("Invalid query."))?;
    let body_limit = crate::web_request::body_limit(&method, &path, query.is_empty());
    if body.as_ref().is_some_and(|body| body.len() > body_limit) {
        return Err(JsValue::from_str("Request limit."));
    }
    let session = mesh::restored_session(&handle).map_err(error)?;
    let refs: Vec<_> = query
        .iter()
        .map(|(key, value)| (key.as_str(), value.clone()))
        .collect();
    let body: Option<Value> = body
        .map(|value| serde_json::from_str(&value))
        .transpose()
        .map_err(|_| JsValue::from_str("Invalid request."))?;
    mesh::request(&session.base, &handle, &method, &path, &refs, body)
        .await
        .map(serialize)
        .map_err(error)
}
/// Room controls use the same device-bound account and protocol as playback.
#[wasm_bindgen(js_name = webMeshRoom)]
pub async fn room(handle: String, request: String) -> Result<String, JsValue> {
    if request.len() > 4096 {
        return Err(JsValue::from_str("Room request limit."));
    }
    let session = mesh::restored_session(&handle).map_err(error)?;
    let operation =
        serde_json::from_str(&request).map_err(|_| JsValue::from_str("Invalid room request."))?;
    crate::sync_play::request(&session, operation)
        .await
        .map(serialize)
        .map_err(error)
}
#[wasm_bindgen(js_name = webMeshArtwork)]
pub async fn artwork(handle: String, item: String, backdrop: bool) -> Result<Vec<u8>, JsValue> {
    mesh::artwork(&handle, &item, backdrop).await.map_err(error)
}
#[wasm_bindgen(js_name = webMeshSportsPreferences)]
pub async fn sports_preferences(
    handle: String,
    version: String,
    body: String,
) -> Result<String, JsValue> {
    mesh::sports_preferences(&handle, &version, &body)
        .await
        .map(serialize)
        .map_err(error)
}

#[wasm_bindgen(js_name = webMeshKaraokeStem)]
pub async fn karaoke_stem(
    handle: String,
    item: String,
    source: String,
    revision: String,
    role: String,
    expected_bytes: u32,
) -> Result<Vec<u8>, JsValue> {
    mesh::karaoke_stem(&handle, &item, &source, &revision, &role, expected_bytes)
        .await
        .map_err(error)
}
#[wasm_bindgen(js_name = webMeshSportsLogo)]
pub async fn sports_logo(handle: String, asset: String) -> Result<Vec<u8>, JsValue> {
    mesh::sports_logo(&handle, &asset).await.map_err(error)
}

#[wasm_bindgen(js_name = webMeshInvitation)]
pub fn invitation(serialized: String, appearance: Option<String>) -> Result<String, JsValue> {
    issued_invitation(serialized, appearance, false)
}
#[wasm_bindgen(js_name = webMeshApprovedInvitation)]
pub fn approved_invitation(
    serialized: String,
    appearance: Option<String>,
) -> Result<String, JsValue> {
    issued_invitation(serialized, appearance, true)
}
fn issued_invitation(
    serialized: String,
    appearance: Option<String>,
    approved: bool,
) -> Result<String, JsValue> {
    if serialized.len() > 65536 {
        return Err(JsValue::from_str("Invitation response limit."));
    }
    let value = serde_json::from_str(&serialized)
        .map_err(|_| JsValue::from_str("Invalid invitation response."))?;
    let appearance = qr_appearance(appearance.as_deref().unwrap_or("light"))?;
    let invite = if approved {
        mesh::IssuedInvite::approved_response_with_appearance(value, appearance, "svg")
    } else {
        mesh::IssuedInvite::from_response_with_appearance(value, appearance, "svg")
    }
    .map_err(error)?;
    Ok(serialize(
        json!({"code":invite.code,"webLink":invite.link,"image":invite.image,"handle":invite.handle,"expiresAtUnixMs":invite.expires}),
    ))
}
#[wasm_bindgen(js_name = webDeviceApprovalRequestDecode)]
pub fn approval_request(code: String) -> Result<String, JsValue> {
    mesh::approval_request(&code).map(serialize).map_err(error)
}
#[wasm_bindgen(js_name = webDeviceApprovalRequestImage)]
pub fn approval_request_image(bytes: &[u8]) -> Result<String, JsValue> {
    mesh::approval_request_image(bytes)
        .map(serialize)
        .map_err(error)
}
fn qr_appearance(value: &str) -> Result<mesh_connect::QrAppearance, JsValue> {
    match value {
        "light" => Ok(mesh_connect::QrAppearance::Light),
        "dark" => Ok(mesh_connect::QrAppearance::Dark),
        _ => Err(JsValue::from_str("Choose light or dark QR appearance.")),
    }
}
/// Repaint an existing payload locally. This never issues or exchanges an invitation.
#[wasm_bindgen(js_name = webQrImage)]
pub fn qr_image(text: String, appearance: String, format: String) -> Result<String, JsValue> {
    mesh::qr_image(&text, qr_appearance(&appearance)?, &format).map_err(error)
}
fn player(handle: &str) -> Result<(), JsValue> {
    let session: Session = mesh::restored_session(handle).map_err(error)?;
    PLAYER.with(|player| {
        let mut player = player.borrow_mut();
        if player
            .as_ref()
            .is_some_and(|(current, _)| current != handle)
        {
            return Err(JsValue::from_str(
                "Sign out before changing playback accounts.",
            ));
        }
        if player.is_none() {
            *player = Some((handle.to_owned(), Service::start(session, false, None)));
        }
        Ok(())
    })
}
#[wasm_bindgen(js_name = webMeshPlay)]
pub fn play(handle: String, serialized: String, start_paused: Option<bool>) -> Result<(), JsValue> {
    if serialized.len() > 128 * 1024 {
        return Err(JsValue::from_str("Item limit."));
    }
    let value: Value = serde_json::from_str(&serialized)
        .map_err(|_| JsValue::from_str("Invalid library item."))?;
    let item: Item = serde_json::from_value(value.clone())
        .map_err(|_| JsValue::from_str("Invalid library item."))?;
    let position = value["UserData"]["PlaybackPositionTicks"]
        .as_u64()
        .filter(|position| {
            *position <= 9_007_199_254_740_991
                && value["RunTimeTicks"]
                    .as_u64()
                    .is_some_and(|duration| *position < duration)
        })
        .map_or(0.0, |ticks| ticks as f64 / 10_000_000.0);
    if item.id.is_nil() || !item.playable() {
        return Err(JsValue::from_str("Choose a playable item."));
    }
    player(&handle)?;
    PLAYER.with(|player| {
        if let Some((_, service)) = player.borrow().as_ref() {
            service.send(Command::Play(
                Box::new(item),
                Selection {
                    position,
                    start_paused: start_paused.unwrap_or(false),
                    ..Selection::default()
                },
                None,
            ));
        }
    });
    Ok(())
}
#[wasm_bindgen(js_name = webMeshPlayback)]
pub fn playback(handle: String) -> Result<String, JsValue> {
    PLAYER.with(|player| {
        let player = player.borrow();
        let Some((current,service))=player.as_ref() else {return Ok("null".into());};
        if current != &handle {return Err(JsValue::from_str("Playback account mismatch."));}
        let state=service.snapshot();
        let media_source_id = state.plan.as_ref().map(|plan| plan.media_source.clone());
        Ok(serialize(json!({"plan":state.plan,"mediaSourceId":media_source_id,"position":state.position,"duration":state.duration,
            "paused":state.paused,"busy":state.busy,"finished":state.finished,"message":state.message,
            "cleanupAcknowledged":state.cleanup_acknowledged,"revoked":state.revoked})))
    })
}
#[wasm_bindgen(js_name = webMeshControl)]
pub fn control(handle: String, command: String, value: f64) -> Result<(), JsValue> {
    let command = match command.as_str() {
        "stop" => Command::Stop,
        "pause" => Command::Pause(value != 0.0),
        "seek" if value.is_finite() && value >= 0.0 => Command::Seek(value),
        "volume" if value.is_finite() && (0.0..=100.0).contains(&value) => Command::Volume(value),
        _ => return Err(JsValue::from_str("Invalid playback command.")),
    };
    PLAYER.with(|player| {
        let player = player.borrow();
        if let Some((current, service)) = player.as_ref() {
            if current != &handle {
                return Err(JsValue::from_str("Playback account mismatch."));
            }
            service.send(command);
        }
        Ok(())
    })
}
#[wasm_bindgen(js_name = webMeshStop)]
pub async fn stop(handle: String) -> Result<(), JsValue> {
    let receipt = PLAYER.with(|player| {
        let player = player.borrow();
        let Some((current, service)) = player.as_ref() else { return Ok(None); };
        if current != &handle { return Err(JsValue::from_str("Playback account mismatch.")); }
        let status = service.snapshot();
        if status.finished {
            return if status.cleanup_acknowledged { Ok(None) }
                else { Err(JsValue::from_str("Playback retired without confirmed remote cleanup. Reload before starting another source.")) };
        }
        let (tx, rx) = std::sync::mpsc::channel();
        service.send(Command::StopReceipt(tx));
        Ok(Some(rx))
    })?;
    let Some(receipt) = receipt else {
        return Ok(());
    };
    n0_future::time::timeout(Duration::from_secs(45), async {
        loop {
            match receipt.try_recv() {
                Ok(result) => return result.map_err(error),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(JsValue::from_str(
                        "The playback retirement receipt was lost.",
                    ));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    n0_future::time::sleep(Duration::from_millis(50)).await
                }
            }
        }
    })
    .await
    .map_err(|_| {
        JsValue::from_str(
            "Playback retirement is still pending. Reload before starting another source.",
        )
    })?
}
#[wasm_bindgen(js_name = webMeshLogout)]
pub async fn logout(handle: String) -> Result<(), JsValue> {
    // Keep the service owned until it has finished. A timeout must not drop it
    // and permit a second service while delayed cleanup can still run.
    let playback = PLAYER.with(|player| {
        let player = player.borrow();
        player
            .as_ref()
            .filter(|(current, _)| current == &handle)
            .map(|(_, service)| {
                service.send(Command::Logout);
                service.status.clone()
            })
    });
    if let Some(status) = playback {
        let result = n0_future::time::timeout(Duration::from_secs(45), async {
            loop {
                let state = status.lock().unwrap().clone();
                if state.finished {
                    break if state.revoked {
                        Ok(())
                    } else {
                        Err(JsValue::from_str(&state.message))
                    };
                }
                n0_future::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .map_err(|_| {
            JsValue::from_str("Local playback stopped. Remote sign-out is not confirmed.")
        })?;
        PLAYER.with(|player| {
            let mut player = player.borrow_mut();
            if player
                .as_ref()
                .is_some_and(|(current, service)| current == &handle && service.snapshot().finished)
            {
                player.take();
            }
        });
        result
    } else {
        mesh::logout(&handle).await.map_err(error)
    }
}
#[wasm_bindgen(js_name = webMeshSuspend)]
pub async fn suspend(handle: String) -> Result<(), JsValue> {
    mesh::suspend(&handle).await.map_err(error)
}
#[wasm_bindgen(js_name = webMeshPageExit)]
pub fn page_exit() {
    PLAYER.with(|player| {
        if let Some((_, service)) = player.borrow().as_ref() {
            service.send(Command::Stop);
        }
    });
    mesh::retire_page();
}

/// Keeps ordinary HTTPS room traffic inside the existing same-origin account
/// adapter, including its per-tab device identity and cancellation checks.
#[wasm_bindgen(js_name = webRoomHttp)]
pub async fn room_http(adapter: js_sys::Function, request: String) -> Result<String, JsValue> {
    if request.len() > 4096 {
        return Err(JsValue::from_str("Room request limit."));
    }
    let operation =
        serde_json::from_str(&request).map_err(|_| JsValue::from_str("Invalid room request."))?;
    crate::sync_play::request_using(operation, &mut move |method, path, body| {
        let adapter = adapter.clone();
        Box::pin(async move {
            let result = adapter
                .call3(
                    &JsValue::UNDEFINED,
                    &JsValue::from_str(method),
                    &JsValue::from_str(&path),
                    &body.map_or(JsValue::UNDEFINED, |body| {
                        JsValue::from_str(&body.to_string())
                    }),
                )
                .map_err(|value| {
                    value
                        .as_string()
                        .unwrap_or_else(|| "Room request failed.".into())
                })?;
            let result = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(&result))
                .await
                .map_err(|value| {
                    value
                        .as_string()
                        .unwrap_or_else(|| "Room connection failed.".into())
                })?;
            serde_json::from_str(&result.as_string().ok_or("Invalid room response.")?)
                .map_err(|_| "Invalid room response.".into())
        })
    })
    .await
    .map(serialize)
    .map_err(error)
}

#[wasm_bindgen(js_name = webRoomProjection)]
pub fn room_projection(observation: &str) -> Result<String, JsValue> {
    use bluefin_sync_play::{ClockExchange, RoomClock, TimelineState};
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Observation {
        local_sent: u64,
        local_received: u64,
        server_received: i64,
        server_sent: i64,
        local_now: u64,
        anchor_ms: i64,
        position_ticks: u64,
        player_ticks: u64,
        playing: bool,
    }
    if observation.len() > 1024 {
        return Err(JsValue::from_str("Room observation limit."));
    }
    let input: Observation = serde_json::from_str(observation)
        .map_err(|_| JsValue::from_str("Invalid room clock observation."))?;
    let target = RoomClock::measure(ClockExchange {
        local_sent: input.local_sent,
        local_received: input.local_received,
        server_received: input.server_received,
        server_sent: input.server_sent,
    })
    .and_then(|clock| {
        TimelineState {
            position_ticks: input.position_ticks,
            anchor_ms: input.anchor_ms,
            playing: input.playing,
        }
        .target(clock, input.local_now, input.player_ticks)
    });
    let target =
        target.ok_or_else(|| JsValue::from_str("The room clock could not be synchronized."))?;
    Ok(serialize(json!({
        "positionTicks":target.position_ticks, "serverNowMs":target.server_now_ms,
        "paused":target.paused, "seek":target.seek,
    })))
}

/// Pure metadata matching works before any account, player or GPU initialization.
#[wasm_bindgen(js_name = webMusicServicesMatch)]
pub fn music_services_match(request: &str) -> Result<String, JsValue> {
    if request.len() > bluefin_contract::music_services::MAX_REQUEST_BYTES {
        return Err(JsValue::from_str("Music request limit exceeded."));
    }
    let request = serde_json::from_str(request)
        .map_err(|_| JsValue::from_str("Invalid music match request."))?;
    let result =
        bluefin_contract::music_services::match_track(&request).map_err(JsValue::from_str)?;
    serde_json::to_string(&result).map_err(|_| JsValue::from_str("Could not encode music match."))
}

/// Compares complete source order to retained successful occurrence high-water history.
#[wasm_bindgen(js_name = webMusicServicesAdditions)]
pub fn music_services_additions(request: &str) -> Result<String, JsValue> {
    if request.len() > bluefin_contract::music_services::MAX_REQUEST_BYTES {
        return Err(JsValue::from_str("Music request limit exceeded."));
    }
    let request = serde_json::from_str(request)
        .map_err(|_| JsValue::from_str("Invalid playlist additions request."))?;
    let result =
        bluefin_contract::music_services::additions(&request).map_err(JsValue::from_str)?;
    serde_json::to_string(&result)
        .map_err(|_| JsValue::from_str("Could not encode playlist additions."))
}

/// Parses a bounded user-selected export without a service or filesystem request.
#[wasm_bindgen(js_name = webMusicServicesImport)]
pub fn music_services_import(request: &str) -> Result<String, JsValue> {
    if request.len() > bluefin_contract::music_services::MAX_REQUEST_BYTES {
        return Err(JsValue::from_str("Music request limit exceeded."));
    }
    let request = serde_json::from_str(request)
        .map_err(|_| JsValue::from_str("Invalid playlist import request."))?;
    let result =
        bluefin_contract::music_services::import_playlist(&request).map_err(JsValue::from_str)?;
    serde_json::to_string(&result)
        .map_err(|_| JsValue::from_str("Could not encode imported playlist."))
}

// This cache is independent of the renderer/player and never reaches the server.
thread_local! {
    static MUSIC_LIBRARY: RefCell<bluefin_contract::unified_music::LibraryCache> =
        RefCell::new(bluefin_contract::unified_music::LibraryCache::default());
}
fn music_library_call(operation: &str, request: &str) -> Result<String, JsValue> {
    MUSIC_LIBRARY.with(|cell| {
        let mut cache = cell
            .try_borrow_mut()
            .map_err(|_| JsValue::from_str("Local library is busy."))?;
        cache.execute(operation, request).map_err(JsValue::from_str)
    })
}
#[wasm_bindgen(js_name = webMusicLibraryReplace)]
pub fn music_library_replace(request: &str) -> Result<String, JsValue> {
    music_library_call("musicLibraryReplace", request)
}
#[wasm_bindgen(js_name = webMusicLibraryPage)]
pub fn music_library_page(request: &str) -> Result<String, JsValue> {
    music_library_call("musicLibraryPage", request)
}
#[wasm_bindgen(js_name = webMusicLibrarySearch)]
pub fn music_library_search(request: &str) -> Result<String, JsValue> {
    music_library_call("musicLibrarySearch", request)
}
#[wasm_bindgen(js_name = webMusicLibraryRecommend)]
pub fn music_library_recommend(request: &str) -> Result<String, JsValue> {
    music_library_call("musicLibraryRecommend", request)
}
#[wasm_bindgen(js_name = webMusicLibraryClear)]
pub fn music_library_clear(request: &str) -> Result<String, JsValue> {
    music_library_call("musicLibraryClear", request)
}

/// Standalone installation linking never creates an account session.
#[wasm_bindgen(js_name=webDeviceLinks)]
pub async fn device_links(input: String, remember: bool) -> Result<String, JsValue> {
    crate::web_device_links::dispatch(&input, remember)
        .await
        .map(serialize)
        .map_err(error)
}
#[wasm_bindgen(js_name=webDeviceLinkImage)]
pub fn device_link_image(bytes: &[u8]) -> Result<String, JsValue> {
    crate::web_device_links::image(bytes).map_err(error)
}
#[wasm_bindgen(js_name=webDeviceLinkCheck)]
pub fn device_link_check(code: String) -> Result<(), JsValue> {
    crate::web_device_links::preview(&code)
        .map(|_| ())
        .map_err(error)
}
#[wasm_bindgen(js_name=webDeviceLinkPageExit)]
pub async fn device_link_page_exit() {
    crate::web_device_links::page_exit().await;
}

/// A real platform File is the only import input; no catalog URL is accepted.
#[wasm_bindgen(js_name = webPeerAudioShare)]
pub async fn peer_audio_share(
    peer: String,
    file: JsValue,
    remember: bool,
) -> Result<String, JsValue> {
    crate::web_device_links::share_file(peer, file, remember)
        .await
        .map(serialize)
        .map_err(error)
}
#[wasm_bindgen(js_name = webPeerAudioCancelPending)]
pub fn peer_audio_cancel_pending() {
    crate::web_peer_audio::cancel_pending();
}
#[wasm_bindgen(js_name = webPeerAudioClose)]
pub async fn peer_audio_close(handle: String) -> Result<(), JsValue> {
    crate::web_device_links::close_media(&handle)
        .await
        .map_err(error)
}

#[wasm_bindgen(module = "/web-player.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = registerPeerMedia)]
    async fn register_peer_media(handle: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = clearPeerMedia)]
    async fn clear_peer_media(generation: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = renewPeerMedia)]
    async fn renew_peer_media(generation: &str) -> Result<JsValue, JsValue>;
}
#[wasm_bindgen(js_name = webPeerAudioRegister)]
pub async fn peer_audio_register(handle: String) -> Result<String, JsValue> {
    let result = register_peer_media(&handle).await?;
    js_sys::JSON::stringify(&result)?
        .as_string()
        .ok_or_else(|| error("Invalid media worker response.".into()))
}
#[wasm_bindgen(js_name = webPeerAudioClear)]
pub async fn peer_audio_clear(generation: String) -> Result<(), JsValue> {
    clear_peer_media(&generation).await.map(|_| ())
}
#[wasm_bindgen(js_name = webPeerAudioRenew)]
pub async fn peer_audio_renew(generation: String) -> Result<(), JsValue> {
    renew_peer_media(&generation).await.map(|_| ())
}
