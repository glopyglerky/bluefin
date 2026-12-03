//! Narrow TV exports for the existing standalone device and peer-media owner.
use crate::tv_account_owner::Owner;
use crate::{
    mesh,
    tv_account::{self, Command},
};
use futures_util::{
    FutureExt,
    future::{LocalBoxFuture, Shared},
};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::prelude::*;
type Retirement = Shared<LocalBoxFuture<'static, crate::protocol::Result<Value>>>;
thread_local! {
    static ACCOUNT: Rc<Owner> = Rc::default();
    static RETIREMENT: RefCell<Option<Retirement>> = const { RefCell::new(None) };
}
fn error(value: String) -> JsValue {
    JsValue::from_str(&value)
}
#[wasm_bindgen(js_name = webDeviceLinks)]
pub async fn device_links(input: String, remember: bool) -> Result<String, JsValue> {
    crate::web_device_links::dispatch(&input, remember)
        .await
        .map(|value| value.to_string())
        .map_err(error)
}
#[wasm_bindgen(js_name = webDeviceLinkImage)]
pub fn device_link_image(bytes: &[u8]) -> Result<String, JsValue> {
    crate::web_device_links::image(bytes).map_err(error)
}
#[wasm_bindgen(js_name = webDeviceLinkCheck)]
pub fn device_link_check(code: String) -> Result<(), JsValue> {
    crate::web_device_links::preview(&code)
        .map(|_| ())
        .map_err(error)
}
#[wasm_bindgen(js_name = webDeviceLinkPageExit)]
pub async fn device_link_page_exit() {
    crate::web_device_links::page_exit().await;
}
#[wasm_bindgen(js_name = webPeerAudioShare)]
pub async fn peer_audio_share(
    peer: String,
    file: JsValue,
    remember: bool,
) -> Result<String, JsValue> {
    crate::web_device_links::share_file(peer, file, remember)
        .await
        .map(|value| value.to_string())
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
/// The opaque handle is bound to the current directly linked sender and grant.
/// Each next() reads at most 8192 bytes; the shared runtime checks expiry/revoke.
#[wasm_bindgen(js_name = webTVPeerAudioStream)]
pub fn peer_audio_stream(
    handle: String,
    method: String,
    range: String,
) -> Result<crate::web_peer_audio::PeerAudioStream, JsValue> {
    crate::web_peer_audio::open_stream(&handle, &method, &range).map_err(error)
}
#[wasm_bindgen(module = "/tv-device-links-platform.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = tvDeviceContext)]
    fn tv_context() -> Result<String, JsValue>;
}
#[wasm_bindgen(js_name = webTVDeviceContext)]
pub fn context() -> Result<String, JsValue> {
    tv_context()
}
#[wasm_bindgen(module = "/tv-media-platform.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = registerPeerMedia)]
    async fn register_media(handle: &str) -> Result<String, JsValue>;
    #[wasm_bindgen(catch, js_name = clearPeerMedia)]
    async fn clear_media(generation: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_name = renewPeerMedia)]
    async fn renew_media(generation: &str) -> Result<(), JsValue>;
}
#[wasm_bindgen(js_name = webPeerAudioRegister)]
pub async fn peer_audio_register(handle: String) -> Result<String, JsValue> {
    register_media(&handle).await
}
#[wasm_bindgen(js_name = webPeerAudioClear)]
pub async fn peer_audio_clear(generation: String) -> Result<(), JsValue> {
    clear_media(&generation).await
}
#[wasm_bindgen(js_name = webPeerAudioRenew)]
pub async fn peer_audio_renew(generation: String) -> Result<(), JsValue> {
    renew_media(&generation).await
}
/// The original shared fin renderer; repainting never issues another invitation.
#[wasm_bindgen(js_name = webQrImage)]
pub fn qr_image(text: String, appearance: String, format: String) -> Result<String, JsValue> {
    let theme = match appearance.as_str() {
        "light" => mesh_connect::QrAppearance::Light,
        "dark" => mesh_connect::QrAppearance::Dark,
        _ => return Err(JsValue::from_str("Choose light or dark QR appearance.")),
    };
    crate::mesh::qr_image(&text, theme, &format).map_err(error)
}

/// All private account traffic uses the captured Rust PQ session. There is no
/// URL, bearer, device-seed or relay override in this TV port.
#[wasm_bindgen(js_name = webTVAccount)]
pub async fn account(input: String) -> Result<String, JsValue> {
    let command = Command::parse(&input).map_err(error)?;
    run_account(command)
        .await
        .map(|v| v.to_string())
        .map_err(error)
}
fn retire_account(expected: Option<String>) -> crate::protocol::Result<Retirement> {
    if let Some(pending) = RETIREMENT.with(|slot| slot.borrow().clone()) {
        return Ok(pending);
    }
    let owner = ACCOUNT.with(Clone::clone);
    let handle = owner.retire(expected.as_deref())?;
    mesh::cancel_passkey();
    mesh::suspend_approval();
    let pending = async move {
        // Close the captured process owner immediately. Durable cleanup cannot
        // be dropped because the app hides or this presentation stops awaiting.
        let close = if let Some(handle) = handle {
            mesh::suspend(&handle).await
        } else {
            Ok(())
        };
        owner.idle().await;
        let retirement = mesh::discard_tv(expected.as_deref())
            .await
            .map(tv_account::progress);
        owner.retired();
        RETIREMENT.with(|slot| slot.take());
        match retirement {
            Err(error) => Err(error),
            Ok(value) => close.map(|_| value),
        }
    }
    .boxed_local()
    .shared();
    RETIREMENT.with(|slot| slot.replace(Some(pending.clone())));
    let finish = pending.clone();
    wasm_bindgen_futures::spawn_local(async move {
        let _ = finish.await;
    });
    Ok(pending)
}
async fn run_account(command: Command) -> crate::protocol::Result<Value> {
    let owner = ACCOUNT.with(Clone::clone);
    match command {
        Command::Suspend => {
            let handle = owner.suspend();
            mesh::cancel_passkey();
            mesh::suspend_approval();
            if let Some(handle) = handle {
                mesh::suspend(&handle).await?;
            }
            return Ok(Value::Null);
        }
        Command::Discard => return retire_account(None)?.await,
        Command::Logout { handle } => return retire_account(Some(handle))?.await,
        Command::Qr { code } => {
            return Ok(
                json!({"image":mesh::qr_image(&code,mesh_connect::QrAppearance::Light,"png")?}),
            );
        }
        _ => {}
    }
    if matches!(
        command,
        Command::Begin { .. }
            | Command::Resume
            | Command::Proceed
            | Command::RequestAccess
            | Command::ApprovalStatus
    ) {
        let resume = matches!(
            command,
            Command::Begin { .. } | Command::Resume | Command::RequestAccess
        );
        let transition = owner.begin(resume)?;
        let value = match command {
            Command::Begin { code } => {
                tv_account::progress(mesh::begin(code, String::new(), true).await?)
            }
            Command::Resume => tv_account::progress(mesh::resume_remembered().await?),
            Command::Proceed => tv_account::progress(mesh::proceed().await?),
            Command::RequestAccess => mesh::request_access(true).await?,
            Command::ApprovalStatus => mesh::request_status().await?,
            _ => unreachable!(),
        };
        if let Some(handle) = value["handle"]
            .as_str()
            .filter(|_| value["kind"] == "connected")
        {
            transition
                .connected(handle.to_owned(), |handle| async move {
                    mesh::suspend(&handle).await
                })
                .await?;
        } else {
            transition.current()?;
        }
        return Ok(value);
    }
    let handle = command
        .handle()
        .ok_or("Invalid account operation.")?
        .to_owned();
    let epoch = owner.capture(&handle)?;
    let value = match command {
        Command::Request {
            handle,
            method,
            path,
            query,
            body,
        } => {
            let session = mesh::restored_session(&handle)?;
            let refs = query
                .iter()
                .map(|(k, v)| (k.as_str(), v.clone()))
                .collect::<Vec<_>>();
            mesh::request(&session.base, &handle, &method, &path, &refs, body).await?
        }
        Command::Artwork {
            handle,
            item,
            backdrop,
        } => tv_account::image(mesh::artwork(&handle, &item, backdrop).await?)?,
        Command::Media { handle, path, .. } => {
            mesh::restored_session(&handle)?;
            json!({"path":path})
        }
        Command::StopMedia { .. } => Value::Null,
        _ => unreachable!(),
    };
    owner.require(epoch, &handle)?;
    Ok(value)
}

/// The installed TV loader pulls bounded chunks directly from PQ. Its caller
/// selects only a resource within the already issued TV lease.
#[wasm_bindgen(js_name = webTVAccountStream)]
pub async fn account_stream(
    handle: String,
    path: String,
    range: String,
) -> Result<mesh::MeshMediaStream, JsValue> {
    tv_account::media_path(&path).map_err(error)?;
    let owner = ACCOUNT.with(Clone::clone);
    let epoch = owner.capture(&handle).map_err(error)?;
    let session = mesh::restored_session(&handle).map_err(error)?;
    let url = crate::protocol::api_url(&session.base, &path, &[]).map_err(error)?;
    let stream = mesh::open_media(handle.clone(), "GET".into(), url.to_string(), range)
        .await
        .map_err(error)?;
    if let Err(problem) = owner.require(epoch, &handle) {
        stream.cancel();
        return Err(error(problem));
    }
    Ok(stream)
}

#[wasm_bindgen(js_name = webTVAccountCancel)]
pub fn account_cancel() {
    mesh::cancel_passkey();
    mesh::suspend_approval();
}
