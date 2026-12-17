//! `QUILL_TRACE_VIDEO=1` CSV trace formatting for the video player.
#![deny(clippy::indexing_slicing)]

use super::{Inner, PictureStats};
use quill::clock::Instant;

/// `QUILL_TRACE_VIDEO=1`: one CSV line per pull on stderr,
/// `VT,<player>,<wall_us>,<item_ms>,<new 0/1>,<display_ms>,<rate>`.
pub(crate) fn trace_video() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("QUILL_TRACE_VIDEO").is_some())
}

/// The trace's rate column: the rate while playing, else 0.
pub(super) fn trace_rate(inner: &Inner) -> f64 {
    if inner.machine.state().animates() {
        inner.machine.rate()
    } else {
        0.0
    }
}

/// One `QUILL_TRACE_VIDEO` line (shared with the legacy inline player).
pub(crate) fn trace_line(
    player: u64,
    now: Instant,
    item_secs: f64,
    fresh: bool,
    display_secs: Option<f64>,
    rate: f64,
) -> String {
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let epoch = *EPOCH.get_or_init(|| now);
    let wall_us = now.saturating_duration_since(epoch).as_micros();
    format!(
        "VT,{player},{wall_us},{:.3},{},{:.3},{rate:.2}",
        item_secs * 1000.0,
        u8::from(fresh),
        display_secs.map_or(-1000.0, |secs| secs * 1000.0),
    )
}

/// One `QUILL_TRACE_VIDEO` picture line, printed after the `VT` line of
/// the pull that took a new decoded picture:
/// `VF,<player>,<format>,<width>,<height>,<bytes>,<convert_us>`.
pub(super) fn picture_trace_line(player: u64, stats: &PictureStats) -> String {
    format!(
        "VF,{player},{},{},{},{},{}",
        stats.format, stats.width, stats.height, stats.bytes, stats.convert_us
    )
}
