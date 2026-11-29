//! One invitation, shared by camera, image, clipboard and manual entry.
//!
//! An invitation locates an authenticated owner. It does not grant an account,
//! authorize a relay, or establish that it is still unused. Only the current
//! durable owner may consume it. Native connections require a pinned hybrid
//! post-quantum TLS session and fresh device key possession before application
//! data can be sent. No system VPN is used.
#![forbid(unsafe_code)]

#[cfg(all(feature = "browser", target_arch = "wasm32"))]
pub mod browser;
mod capsule;
pub mod discovery;
mod error;
pub mod launch;
#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
pub mod native;
pub mod protocol;
#[cfg(feature = "images")]
mod qr;
pub mod relay_admission;
pub mod resource_grant;

pub use capsule::{ConnectInvite, ConnectInviteV1, InviteIntent, MAX_CODE_BYTES, ServerAddress};
pub use error::{Error, Result};
#[cfg(feature = "images")]
pub use qr::{
    QrAppearance, QrRenderer, QrTheme, decode_qr_image, decode_qr_image_at, qr_png,
    qr_png_for_text, qr_png_for_web, qr_svg, qr_svg_for_text, qr_svg_for_web,
};
