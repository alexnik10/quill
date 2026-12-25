//! Where a notification window goes, and moving it there: GPUI places a
//! window when it opens but has no call to move it later, and the stack
//! slides as notifications come and go (tdesktop `Widget::moveByShift`).
//! Like `ui::window_control`, this works on the native handle from
//! `raw-window-handle`.
//!
//! A window is zoomed by the interface scale, so the stack is laid out in
//! its own points (`custom::scaled_bounds`), and its size is set with its
//! position: a new interface scale does not resize an open window by itself.
//! On macOS and X11 the target is in the display's logical pixels: points
//! relative to the window's display on macOS, logical pixels of the X
//! screen on X11. On Windows it is in device pixels (`custom::device_rect`).
//! - macOS: `NSWindow setFrameTopLeftPoint:` (AppKit counts up from the
//!   bottom of the screen), after `setContentSize:` when the size differs.
//! - Windows: `SetWindowPos` in device pixels, without activating.
//! - X11: `ConfigureWindow` on a connection of our own, kept for the
//!   process (a slide moves the window every frame).
//! - Wayland and others: no way to place a window; Quill never shows
//!   these windows there (`notify::custom::native_support`).

use gpui_kit::*;
use quill::notify::custom::{Rect, ScreenCorner};
#[allow(unused_imports)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// One window's place in a stack on one display.
#[derive(Debug, Clone, Copy)]
pub(super) struct Spot {
    /// Windows reads the display's own scale by it.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(super) display_id: DisplayId,
    /// The display's usable area (`PlatformDisplay::visible_bounds`).
    pub(super) area: Rect,
    pub(super) corner: ScreenCorner,
    pub(super) shift: f32,
    pub(super) height: f32,
}

pub(super) use platform::{Target, opening_bounds, place, target};

/// macOS, X11 and the rest: the window's frame in the display's logical
/// pixels.
#[cfg(not(target_os = "windows"))]
mod logical {
    use super::*;
    use crate::ui::interface_zoom::current_zoom;
    use quill::notify::custom;

    pub(in super::super) type Target = Bounds<Pixels>;

    /// The bounds a new window opens with.
    pub(in super::super) fn opening_bounds(spot: Spot) -> Bounds<Pixels> {
        let at = custom::scaled_bounds(
            spot.area,
            current_zoom(),
            spot.corner,
            spot.shift,
            spot.height,
        );
        Bounds {
            origin: point(px(at.x), px(at.y)),
            size: size(px(at.width), px(at.height)),
        }
    }

    pub(in super::super) fn target(spot: Spot) -> Option<Target> {
        let mut bounds = opening_bounds(spot);
        bounds.origin = bounds.origin.map(|v| px(v.as_f32().round()));
        Some(bounds)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    pub(in super::super) use super::logical::{Target, opening_bounds, target};
    use super::*;
    use objc2_app_kit::NSView;
    use objc2_foundation::{NSPoint, NSSize};

    /// Move the window's top-left corner and give it its size. Returns
    /// whether the backend could.
    pub(in super::super) fn place(window: &Window, cx: &App, target: Target) -> bool {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return false;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return false;
        };
        // SAFETY: GPUI owns this NSView for the lifetime of the window and
        // the handle is read on the main thread inside a window update.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let Some(native) = view.window() else {
            return false;
        };
        // The screen before the resize: a much bigger window can reach
        // into the display beside it, which would then count as its own.
        let Some(screen) = native.screen() else {
            return false;
        };
        let frame = screen.frame();
        let top_left = NSPoint::new(
            frame.origin.x + f64::from(target.origin.x.as_f32()),
            frame.origin.y + frame.size.height - f64::from(target.origin.y.as_f32()),
        );
        let current = window.bounds().size;
        let differs = |a: Pixels, b: Pixels| (a.as_f32() - b.as_f32()).abs() > 0.5;
        if !differs(current.width, target.size.width)
            && !differs(current.height, target.size.height)
        {
            native.setFrameTopLeftPoint(top_left);
            return true;
        }
        // Resizing calls GPUI back, so it runs after this update, and the
        // move after it: AppKit anchors a resize at the bottom-left.
        let size = NSSize {
            width: f64::from(target.size.width.as_f32()),
            height: f64::from(target.size.height.as_f32()),
        };
        cx.foreground_executor()
            .spawn(async move {
                native.setContentSize(size);
                native.setFrameTopLeftPoint(top_left);
            })
            .detach();
        true
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use crate::ui::interface_zoom::current_zoom;
    use quill::notify::custom::{self, Borders, DeviceRect};
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, HMONITOR};
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowRect, HWND_TOPMOST, SWP_NOACTIVATE, SetWindowPos,
        USER_DEFAULT_SCREEN_DPI,
    };

    /// The window's visible part and the usable area it lies in, both in
    /// device pixels.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub(in super::super) struct Target {
        pub(in super::super) content: DeviceRect,
        pub(in super::super) work: Rect,
    }

    /// The display's own scale: a window that is still on another monitor,
    /// or has not heard of a new scale yet, reports a different one.
    fn display_scale(display_id: DisplayId) -> Option<f32> {
        // The test platform's display is no monitor.
        if cfg!(test) {
            return Some(1.0);
        }
        let monitor = u64::from(display_id) as usize as HMONITOR;
        let (mut x, mut y) = (0, 0);
        // SAFETY: the out-pointers are live locals; a monitor that is gone
        // makes the call fail.
        let result = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
        (result >= 0 && x > 0).then(|| x as f32 / USER_DEFAULT_SCREEN_DPI as f32)
    }

    fn on_screen(spot: Spot, scale: f32) -> Target {
        let work = Rect {
            x: (spot.area.x * scale).round(),
            y: (spot.area.y * scale).round(),
            width: (spot.area.width * scale).round(),
            height: (spot.area.height * scale).round(),
        };
        let content = custom::device_rect(
            work,
            scale,
            current_zoom(),
            spot.corner,
            spot.shift,
            spot.height,
        );
        Target { content, work }
    }

    pub(in super::super) fn target(spot: Spot) -> Option<Target> {
        display_scale(spot.display_id).map(|scale| on_screen(spot, scale))
    }

    /// The bounds a new window opens with, in the display's logical pixels.
    pub(in super::super) fn opening_bounds(spot: Spot) -> Bounds<Pixels> {
        let scale = display_scale(spot.display_id).unwrap_or(1.0);
        let content = on_screen(spot, scale).content;
        let logical = |value: i32| px(value as f32 / scale);
        Bounds {
            origin: point(logical(content.x), logical(content.y)),
            size: size(logical(content.width), logical(content.height)),
        }
    }

    fn borders(hwnd: HWND) -> Option<Borders> {
        let empty = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let (mut window, mut client) = (empty, empty);
        let mut corner = POINT { x: 0, y: 0 };
        // SAFETY: the out-pointers are live locals; a window that is gone
        // makes the calls fail.
        let read = unsafe {
            GetWindowRect(hwnd, &mut window) != 0
                && GetClientRect(hwnd, &mut client) != 0
                && ClientToScreen(hwnd, &mut corner) != 0
        };
        read.then(|| Borders {
            left: corner.x - window.left,
            top: corner.y - window.top,
            right: window.right - (corner.x + client.right),
            bottom: window.bottom - (corner.y + client.bottom),
        })
    }

    /// Move and size the window. The call runs after the current update, so
    /// GPUI hears the resize and scale changes it causes.
    pub(in super::super) fn place(window: &Window, cx: &App, target: Target) -> bool {
        let hwnd = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as HWND,
            _ => return false,
        };
        cx.foreground_executor()
            .spawn(async move {
                // Twice: arriving on a monitor with another scale, Windows
                // resizes and moves the window to a rectangle of its own
                // (`WM_DPICHANGED`), and the borders change with it.
                for _ in 0..2 {
                    let Some(borders) = borders(hwnd) else {
                        return;
                    };
                    let rect = custom::frame_rect(target.content, borders, target.work);
                    // SAFETY: a window closed meanwhile makes the call
                    // fail; it stays topmost and is not activated.
                    unsafe {
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            rect.x,
                            rect.y,
                            rect.width,
                            rect.height,
                            SWP_NOACTIVATE,
                        )
                    };
                }
            })
            .detach();
        true
    }
}

#[cfg(target_os = "linux")]
mod platform {
    pub(in super::super) use super::logical::{Target, opening_bounds, target};
    use super::*;
    use std::sync::{Mutex, OnceLock};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt as _};
    use x11rb::rust_connection::RustConnection;

    fn connection() -> Option<&'static Mutex<RustConnection>> {
        static CONNECTION: OnceLock<Option<Mutex<RustConnection>>> = OnceLock::new();
        CONNECTION
            .get_or_init(|| x11rb::connect(None).ok().map(|(conn, _)| Mutex::new(conn)))
            .as_ref()
    }

    pub(in super::super) fn place(window: &Window, _cx: &App, target: Target) -> bool {
        let x_window = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Xcb(handle)) => handle.window.get(),
            Ok(RawWindowHandle::Xlib(handle)) => match u32::try_from(handle.window) {
                Ok(id) => id,
                Err(_) => return false,
            },
            _ => return false,
        };
        let Some(conn) = connection() else {
            return false;
        };
        let conn = quill::locks::lock_or_recover(conn);
        // The display's scale: the window's also carries the interface
        // scale, which the target already counts.
        let scale = window.scale_factor() / crate::ui::interface_zoom::current_zoom();
        let device = |value: Pixels| (value.as_f32() * scale).round();
        let aux = ConfigureWindowAux::new()
            .x(device(target.origin.x) as i32)
            .y(device(target.origin.y) as i32)
            .width(device(target.size.width).max(1.0) as u32)
            .height(device(target.size.height).max(1.0) as u32);
        let sent = conn.configure_window(x_window, &aux).is_ok();
        sent && conn.flush().is_ok()
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
mod platform {
    pub(in super::super) use super::logical::{Target, opening_bounds, target};
    use super::*;

    pub(in super::super) fn place(_window: &Window, _cx: &App, _origin: Target) -> bool {
        false
    }
}
