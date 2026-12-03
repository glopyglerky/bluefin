#![no_std]

// Compile the production policy in a core-only crate, then run its tests with
// rustc --test. No Apple SDK, network, Cargo closure or replacement policy.
#[path = "../rust/src/public_progress.rs"]
pub mod public_progress;
