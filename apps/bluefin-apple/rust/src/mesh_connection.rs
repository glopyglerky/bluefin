//! Apple/Android compatibility entry points for the shared native PQ account core.
pub(super) use bluefin_mesh_connect::account::close_resources;
pub(super) use bluefin_mesh_connect::account::compat::{
    address, bytes32, connection_call as call, hex, identity, policy, runtime, server_identity,
    Config,
};

#[cfg(test)]
#[path = "mesh_connection_tests.rs"]
mod adapter_tests;
