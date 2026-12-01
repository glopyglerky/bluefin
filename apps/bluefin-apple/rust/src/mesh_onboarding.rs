//! Apple/Android invitation adapter backed by the shared account core.
pub(super) use bluefin_mesh_connect::account::compat::{
    invite_call as call, invite_image as image, invite_qr as qr,
};
