//! Linux on X11: the main window's `_NET_WM_ICON`
//! (freedesktop wm-spec, the same property GPUI sets at window creation).
//! Wayland has no client-side icon change; nothing happens there.
#![deny(clippy::indexing_slicing)]

use super::Artwork;
use crate::icon_badge::LatestSlot;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;

/// The size the property carries: big enough for docks and switchers,
/// which scale it down.
const ICON_SIDE: u32 = 128;

/// The main window's X11 id; 0 on Wayland or before the window exists.
static WINDOW: AtomicU32 = AtomicU32::new(0);

/// Collapses rapid clicks to the latest icon so an older background X11
/// request can never overwrite a newer selection.
static ICON_SLOT: LatestSlot<(u32, Artwork)> = LatestSlot::new();

/// The persistent worker thread applying `_NET_WM_ICON` changes in order.
static ICON_WORKER: Mutex<Option<JoinHandle<Option<()>>>> = Mutex::new(None);

pub(super) fn set_window(window: &impl raw_window_handle::HasWindowHandle) {
    use raw_window_handle::RawWindowHandle;
    let id = match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Xlib(handle)) => u32::try_from(handle.window).unwrap_or(0),
        Ok(RawWindowHandle::Xcb(handle)) => handle.window.get(),
        _ => 0,
    };
    WINDOW.store(id, Ordering::Relaxed);
}

/// `_NET_WM_ICON`'s value: width, height, then one ARGB word per pixel.
pub(super) fn property(image: &image::RgbaImage) -> Vec<u32> {
    let mut data = Vec::with_capacity(2 + image.pixels().len());
    data.push(image.width());
    data.push(image.height());
    data.extend(image.pixels().map(|px| {
        let [r, g, b, a] = px.0;
        (u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
    }));
    data
}

fn ensure_worker() -> bool {
    let mut worker = crate::locks::lock_or_recover(&ICON_WORKER);
    if worker.as_ref().is_some_and(|handle| !handle.is_finished()) {
        return true;
    }
    *worker = crate::thread_guard::spawn_guarded("quill-app-icon", || {
        loop {
            let (window, artwork) = ICON_SLOT.take();
            let _ = set_icon(window, &artwork);
        }
    })
    .ok();
    worker.is_some()
}

/// Hand the icon to the persistent worker that sets the property on its own
/// X connection, so the UI thread never waits on the X server. False on
/// Wayland (no X11 window) or when the worker could not start.
pub(super) fn apply(artwork: Artwork) -> bool {
    let window = WINDOW.load(Ordering::Relaxed);
    if window == 0 {
        return false;
    }
    ICON_SLOT.put((window, artwork));
    ensure_worker()
}

fn set_icon(window: u32, artwork: &Artwork) -> Option<()> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
    use x11rb::wrapper::ConnectionExt as _;
    let image = artwork.rgba(ICON_SIDE)?;
    let (conn, _) = x11rb::connect(None).ok()?;
    let atom = conn
        .intern_atom(false, b"_NET_WM_ICON")
        .ok()?
        .reply()
        .ok()?
        .atom;
    conn.change_property32(
        PropMode::REPLACE,
        window,
        atom,
        AtomEnum::CARDINAL,
        &property(&image),
    )
    .ok()?;
    conn.flush().ok()?;
    super::trace(&format!(
        "app-icon: x11 window {window} set to {}",
        artwork.name()
    ));
    Some(())
}

#[cfg(test)]
mod tests {
    use super::property;

    #[test]
    fn property_packs_pixels_as_argb_cardinals() {
        let image = image::RgbaImage::from_raw(1, 1, vec![0x11, 0x22, 0x33, 0xAA]).unwrap();
        assert_eq!(property(&image), vec![1, 1, 0xAA11_2233]);
    }
}
