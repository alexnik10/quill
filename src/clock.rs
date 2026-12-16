//! Cross-platform monotonic and wall-clock time.
//!
//! `std::time::Instant::now` and `std::time::SystemTime::now` panic on
//! `wasm32-unknown-unknown`. This module re-exports `web_time` on wasm32 and
//! `std::time` on native targets so shared code reads clocks safely everywhere.

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(target_arch = "wasm32")]
pub use web_time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Current Unix timestamp in seconds, saturating to 0 if the system clock is
/// before the Unix epoch.
pub fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
