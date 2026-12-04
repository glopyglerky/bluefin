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

pub mod apple_music_charts;
pub mod lyrics;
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

pub mod public_live;
pub mod public_live_directory;
#[cfg(feature = "http")]
pub mod public_live_directory_http;
#[cfg(feature = "http")]
pub mod public_live_guide;
#[cfg(feature = "http")]
pub mod public_live_guide_http;

pub mod public_resources;
#[cfg(feature = "http")]
pub mod public_resources_http;

pub mod free_books;
#[cfg(feature = "http")]
pub mod free_books_http;

pub mod free_libraries;
#[cfg(feature = "http")]
pub mod free_libraries_http;

pub mod external_sources;
#[cfg(feature = "http")]
pub mod external_sources_http;

pub mod sports;
#[cfg(feature = "http")]
pub mod sports_http;

pub mod search;
pub mod seed_catalog;
