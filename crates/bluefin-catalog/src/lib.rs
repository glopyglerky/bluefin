//! Portable catalog identities and source-backed regional access offers.
//!
//! Default features require only core and alloc. Optional HTTP clients read public catalogs.
//! Credentialed upstream adapters belong to the server-owned discovery crate.
//! Empty offers must always be interpreted with the source status and coverage.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(any(feature = "http", test))]
extern crate std;

mod model;
#[cfg(feature = "http")]
pub mod music_http;
pub mod musicbrainz;
pub mod tmdb_links;
pub mod video;
pub use model::*;

#[cfg(feature = "http")]
pub mod watch_http;
#[cfg(feature = "http")]
pub use watch_http::WatchPageClient;
