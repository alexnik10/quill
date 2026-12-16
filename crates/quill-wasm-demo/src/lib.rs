//! Interactive browser WASM demo of Quill's real GPUI UI over an offline
//! synthetic demo session.
//!
//! On native targets this crate only compiles [`tour`] so `cargo test` runs
//! the deterministic [`tour::DemoTourState`] unit tests without duplicating
//! Quill's desktop UI build.

pub mod tour;

#[cfg(target_arch = "wasm32")]
#[path = "../../../src/quill_assets.rs"]
mod quill_assets;

#[cfg(target_arch = "wasm32")]
#[path = "../../../src/ui/mod.rs"]
mod ui;

#[cfg(target_arch = "wasm32")]
mod web_entry;

#[cfg(target_arch = "wasm32")]
pub use web_entry::start_quill_demo;
