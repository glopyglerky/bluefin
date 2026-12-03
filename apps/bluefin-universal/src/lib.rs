//! Shared desktop and browser application with captured account and peer owners.
#[cfg(not(target_arch = "wasm32"))]
pub mod bridge;
pub mod catalog;
#[cfg(not(target_arch = "wasm32"))]
mod desktop_account_vault;
#[cfg(all(not(target_arch = "wasm32"), feature = "ui"))]
mod desktop_book_reader;
#[cfg(all(not(target_arch = "wasm32"), feature = "ui"))]
mod desktop_connected_device;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop_device_links;
#[cfg(all(not(target_arch = "wasm32"), feature = "ui"))]
mod desktop_device_links_view;
#[cfg(not(target_arch = "wasm32"))]
mod desktop_device_vault;
#[cfg(not(target_arch = "wasm32"))]
mod desktop_passkey;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop_peer_audio;
mod device_link_journal;
#[cfg(all(not(target_arch = "wasm32"), feature = "ui"))]
pub mod gl_video;
pub mod media_resources;
#[cfg(target_arch = "wasm32")]
pub mod mesh;
#[cfg(not(target_arch = "wasm32"))]
#[path = "desktop_account.rs"]
pub mod mesh;
#[cfg(any(target_arch = "wasm32", test))]
mod mesh_finish;
#[cfg(any(target_arch = "wasm32", test))]
mod mesh_passkey;
pub mod mesh_protocols;
#[cfg(any(target_arch = "wasm32", test))]
mod mesh_recovery;
#[cfg(any(target_arch = "wasm32", test))]
mod mesh_response;
#[cfg(any(target_arch = "wasm32", test))]
mod mesh_retry;
#[cfg(not(target_arch = "wasm32"))]
pub mod mpv;
pub mod peer_audio;
pub mod playback;
#[cfg(not(target_arch = "wasm32"))]
pub mod player;
pub mod protocol;
#[cfg(all(not(target_arch = "wasm32"), feature = "ui"))]
pub mod public_audio;
#[cfg(all(not(target_arch = "wasm32"), feature = "ui"))]
pub mod public_libraries;
#[cfg(all(not(target_arch = "wasm32"), feature = "ui"))]
pub mod public_live_directory_view;
#[cfg(not(target_arch = "wasm32"))]
pub mod public_playback;
#[cfg(not(target_arch = "wasm32"))]
pub mod public_preferences;
#[cfg(all(not(target_arch = "wasm32"), feature = "ui"))]
pub mod public_sports;
#[cfg(all(not(target_arch = "wasm32"), feature = "ui"))]
mod public_sports_discovery;
#[cfg(not(target_arch = "wasm32"))]
mod public_transport;
pub mod service;
pub mod state;
pub mod sync_play;
#[cfg(any(feature = "tv-web-host", feature = "vega-device-links", test))]
mod tv_account;
#[cfg(any(all(target_arch = "wasm32", feature = "tv-web-host"), test))]
mod tv_account_owner;
#[cfg(all(target_arch = "wasm32", feature = "tv-web-host"))]
mod tv_web_client;
#[cfg(feature = "ui")]
pub mod ui;
#[cfg(all(target_os = "linux", feature = "vega-device-links"))]
mod vega_account;
#[cfg(all(target_os = "linux", feature = "vega-device-links"))]
mod vega_device_links;
#[cfg(all(target_arch = "wasm32", not(feature = "tv-web-host")))]
pub mod web_client;
#[cfg(all(target_arch = "wasm32", feature = "tv-web-host", feature = "ui"))]
compile_error!("Build the TV device engine with --no-default-features --features tv-web-host");
#[cfg(target_arch = "wasm32")]
mod web_device_links;
#[cfg(all(target_arch = "wasm32", feature = "ui"))]
mod web_input;
#[cfg(target_arch = "wasm32")]
mod web_peer_audio;
#[cfg(any(target_arch = "wasm32", feature = "vega-device-links", test))]
mod web_request;

#[cfg(all(target_arch = "wasm32", feature = "ui"))]
#[wasm_bindgen::prelude::wasm_bindgen(js_name = startBluefinCanvas)]
pub async fn start() -> Result<(), wasm_bindgen::JsValue> {
    // Semantic browser presentation requires neither a GPU nor a canvas.
    if web_sys::window().unwrap().location().search()? != "?presentation=canvas" {
        if let Some(link) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("presentation-switch"))
        {
            link.set_attribute("href", "?presentation=canvas")?;
            link.set_text_content(Some("GPU view"));
        }
        return ui::web_dom::start();
    }
    use wasm_bindgen::JsCast;
    let document = web_sys::window().unwrap().document().unwrap();
    let canvas = document.get_element_by_id("bluefin").unwrap().dyn_into()?;
    document
        .get_element_by_id("bluefin")
        .unwrap()
        .remove_attribute("hidden")?;
    let options = eframe::WebOptions::default();
    let runner = eframe::WebRunner::new();
    if runner
        .start(
            canvas,
            options,
            Box::new(|cc| {
                ui::configure(&cc.egui_ctx);
                Ok(Box::new(ui::Bluefin::default()))
            }),
        )
        .await
        .is_err()
    {
        document
            .get_element_by_id("bluefin")
            .unwrap()
            .set_attribute("hidden", "")?;
        if let Some(status) = document.get_element_by_id("media-status") {
            status.set_text_content(Some("GPU view is unavailable on this browser."));
        }
        return ui::web_dom::start();
    }
    web_input::install()?;
    // Runner must live for the lifetime of this page.
    std::mem::forget(runner);
    Ok(())
}
