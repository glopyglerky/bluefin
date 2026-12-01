//! Narrow TV exports for the existing standalone device and peer-media owner.
use wasm_bindgen::prelude::*;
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
