//! One invitation, shared by camera, image, clipboard and manual entry.
//!
//! An invitation locates an authenticated owner. It does not grant an account,
//! authorize a relay, or establish that it is still unused. Only the current
//! durable owner may consume it. Native connections require a pinned hybrid
//! post-quantum TLS session and fresh device key possession before application
//! data can be sent. No system VPN is used.
#![forbid(unsafe_code)]

#[cfg(all(feature = "native-account", not(target_arch = "wasm32")))]
pub mod account;
pub mod approval_request;
#[cfg(any(feature = "native", feature = "browser"))]
pub mod approval_return;
#[cfg(all(feature = "browser", target_arch = "wasm32"))]
pub mod browser;
mod capsule;
#[cfg(any(feature = "native", feature = "browser"))]
pub mod device_link;
#[cfg(feature = "pqc")]
pub mod device_link_journal;
pub mod discovery;
mod error;
pub mod launch;
#[cfg(all(
    feature = "mesh-protocols",
    any(not(target_arch = "wasm32"), feature = "browser")
))]
pub mod mesh_protocols;
#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
pub mod native;
pub mod protocol;
#[cfg(feature = "images")]
mod qr;
pub mod recovery;
pub mod relay_admission;
pub mod resource_grant;
pub mod storage_capacity;

pub use approval_request::{ConnectCode, DeviceApprovalRequest};
pub use capsule::{ConnectInvite, ConnectInviteV1, InviteIntent, MAX_CODE_BYTES, ServerAddress};
pub use error::{Error, Result};

pub const DEFAULT_CONNECT_WINDOW_SECONDS: u64 = 30 * 60;
pub const MAX_CONNECT_WINDOW_SECONDS: u64 = 2 * 60 * 60;

/// Read the duration requested by a Connect adapter before starting a listener.
pub fn connect_window_seconds(value: Option<&serde_json::Value>) -> Result<u64> {
    let Some(value) = value else {
        return Ok(DEFAULT_CONNECT_WINDOW_SECONDS);
    };
    value
        .as_u64()
        .filter(|seconds| (30..=MAX_CONNECT_WINDOW_SECONDS).contains(seconds))
        .ok_or(Error::InvalidFields)
}
#[cfg(feature = "images")]
pub use qr::{
    QrAppearance, QrRenderer, QrTheme, QrVectorPlan, decode_connect_qr_image, decode_qr_image,
    decode_qr_image_at, qr_png, qr_png_for_text, qr_png_for_web, qr_svg, qr_svg_for_text,
    qr_svg_for_web,
};
