//! The picture of the full-color tray icon (Settings › Appearance › Tray
//! icon): Quill's logo, or another app icon the person chose
//! (`crate::app_icon`). Mirrored here, like the monochrome switch, so the
//! tray timer and the Linux tray worker need no app handle. The monochrome
//! glyph and the macOS template are not affected.
#![deny(clippy::indexing_slicing)]

use super::ICON_SIZE;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Bytes of one [`ICON_SIZE`] square straight-RGBA picture.
pub const BYTES: usize = (ICON_SIZE * ICON_SIZE * 4) as usize;

/// The chosen picture; `None` is Quill's logo (`BASE_ICON`).
static CHOSEN: std::sync::Mutex<Option<Arc<Vec<u8>>>> = std::sync::Mutex::new(None);

/// Counts changes, so a tray that already shows a count knows to draw it
/// again on the new picture.
static REVISION: AtomicU64 = AtomicU64::new(0);

/// Show `rgba` ([`ICON_SIZE`] square, straight RGBA) as the tray's color
/// icon, or Quill's logo for `None`. A picture of the wrong size is
/// refused (the logo stays). Returns whether it was taken.
pub fn set(rgba: Option<Vec<u8>>) -> bool {
    if rgba.as_ref().is_some_and(|rgba| rgba.len() != BYTES) {
        return false;
    }
    *crate::locks::lock_or_recover(&CHOSEN) = rgba.map(Arc::new);
    REVISION.fetch_add(1, Ordering::Relaxed);
    true
}

/// Which picture is in force, as a number that changes with it.
pub fn revision() -> u64 {
    REVISION.load(Ordering::Relaxed)
}

/// Copy the picture in force into `buf` (`BYTES` long); `base` is the logo.
pub(super) fn copy_into(buf: &mut [u8], base: &[u8]) {
    let chosen = crate::locks::lock_or_recover(&CHOSEN).clone();
    let source = chosen.as_deref().map_or(base, Vec::as_slice);
    if let (Some(target), Some(source)) = (buf.get_mut(..BYTES), source.get(..BYTES)) {
        target.copy_from_slice(source);
    }
}
