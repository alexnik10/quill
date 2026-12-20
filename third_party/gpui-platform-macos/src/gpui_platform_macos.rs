// Modified by the Quill project (2026) from gpui-pre-macos 0.3.9 (Apache-2.0):
// adds the notification_extras module and `present_timing`. See third_party/gpui-platform-macos/QUILL-CHANGES.md.
#![cfg(target_os = "macos")]
//! macOS platform implementation for GPUI.
//!
//! macOS screens have a y axis that goes up from the bottom of the screen and
//! an origin at the bottom left of the main display.

mod display;
mod display_link;
mod events;
mod keyboard;
mod link_pace;
pub mod notification_extras;
mod pasteboard;
mod quick_look;
mod synthetic_right_click;
mod system_notifications;

#[cfg(feature = "screen-capture")]
mod screen_capture;

use gpui_platform_apple::metal_renderer as renderer;

pub mod metal_renderer {
    pub use gpui_platform_apple::metal_renderer::SurfaceBounds;

    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub use gpui_platform_apple::metal_renderer::MetalHeadlessRenderer;
}

mod platform;
mod window;
mod window_appearance;
mod staged_load;
mod writing_tools;

use objc2::{
    Encode, Encoding, RefEncode,
    rc::Retained,
    runtime::{AnyObject, Bool},
};
use objc2_foundation::{NSNotFound, NSString, NSUInteger};
use std::{ffi::CStr, ops::Range};

pub(crate) use display::*;
pub(crate) use display_link::*;
pub(crate) use gpui_platform_apple::{AppleActivity, AppleDispatcher, main_thread_marker};
pub(crate) use keyboard::*;
pub(crate) use platform::*;
pub(crate) use window::*;

pub use platform::MacPlatform;
pub use window::is_exiting_fullscreen;
pub use writing_tools::after_writing_tools_load;

/// Quill: when the next frame drawn on display `display_id` (a
/// `DisplayId` as `u64`) is shown, as an `Instant` and in Mach host ticks,
/// and the display's refresh period, both as its display link reports them.
pub fn present_timing(
    display_id: u64,
) -> (
    Option<(gpui_scheduler::Instant, u64)>,
    Option<std::time::Duration>,
) {
    match u32::try_from(display_id) {
        Ok(display_id) => display_link::present_timing(display_id),
        Err(_) => (None, None),
    }
}

/// Quill: glyph bitmaps kept between launches (`gpui_platform_apple::glyph_cache`).
#[cfg(feature = "font-kit")]
pub use gpui_platform_apple::glyph_cache;
/// Quill: line layouts kept between launches (`gpui_platform_apple::line_cache`).
#[cfg(feature = "font-kit")]
pub use gpui_platform_apple::line_cache;

static PRESENT_HOOK: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Quill: `hook` runs on the main thread each time a window has handed a
/// frame to the compositor, so the app can time its launch to the first
/// frames that reach the screen. The first hook set stays.
pub fn on_frame_presented(hook: fn()) {
    let _ = PRESENT_HOOK.set(hook);
}

pub(crate) fn frame_presented() {
    if let Some(hook) = PRESENT_HOOK.get() {
        hook();
    }
}

static LAUNCH_MARK_HOOK: std::sync::OnceLock<fn(&'static str)> = std::sync::OnceLock::new();

/// Quill: `hook` gets the names of AppKit launch steps as they happen
/// (`ns_run`, `will_finish`, `did_finish`, `window_ordered`, `writing_tools`,
/// `first_display`, and `first_key` and `first_text` when the first key event
/// and the first inserted text reach a window), for launch timing. The first hook set stays.
pub fn on_launch_mark(hook: fn(&'static str)) {
    let _ = LAUNCH_MARK_HOOK.set(hook);
}

pub(crate) fn launch_mark(label: &'static str) {
    if let Some(hook) = LAUNCH_MARK_HOOK.get() {
        hook(label);
    }
}

trait BoolExt {
    fn to_objc(self) -> Bool;
}

impl BoolExt for bool {
    fn to_objc(self) -> Bool {
        Bool::new(self)
    }
}

trait NSStringExt {
    unsafe fn to_str(&self) -> &str;
}

impl NSStringExt for *mut AnyObject {
    unsafe fn to_str(&self) -> &str {
        unsafe {
            let Some(string) = self.cast::<NSString>().as_ref() else {
                return "";
            };
            let cstr = string.UTF8String();
            if cstr.is_null() {
                ""
            } else {
                CStr::from_ptr(cstr).to_str().unwrap()
            }
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct NSRange {
    pub location: NSUInteger,
    pub length: NSUInteger,
}

impl NSRange {
    fn invalid() -> Self {
        Self {
            location: NSNotFound as NSUInteger,
            length: 0,
        }
    }

    fn is_valid(&self) -> bool {
        self.location != NSNotFound as NSUInteger
    }

    fn to_range(self) -> Option<Range<usize>> {
        if self.is_valid() {
            let start = self.location;
            let end = start + self.length;
            Some(start..end)
        } else {
            None
        }
    }
}

impl From<Range<usize>> for NSRange {
    fn from(range: Range<usize>) -> Self {
        NSRange {
            location: range.start as NSUInteger,
            length: range.len() as NSUInteger,
        }
    }
}

unsafe impl Encode for NSRange {
    const ENCODING: Encoding = objc2_foundation::NSRange::ENCODING;
}

unsafe impl RefEncode for NSRange {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

fn ns_string(string: &str) -> *mut AnyObject {
    Retained::autorelease_ptr(NSString::from_str(string)).cast()
}
