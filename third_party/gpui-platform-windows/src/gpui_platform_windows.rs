// Modified by the Quill project (2026) from gpui-pre-windows 0.3.16 (Apache-2.0):
// adds the frame_idle, gpui_message, notification_extras, native_frame,
// refresh_interval, window_list, timer_queue, timer_step and timer_thread
// modules, and re-exports `hdr_output` from `gpui_renderer_d3d11`.
// See third_party/gpui-platform-windows/QUILL-CHANGES.md.
#![cfg(target_os = "windows")]

mod clipboard;
mod destination_list;
mod dialog;
mod dib;
mod direct_manipulation;
mod direct_write;
mod dispatcher;
mod display;
mod events;
mod frame_idle;
mod gpui_message;
mod graphics;
#[cfg(feature = "d3d11")]
pub use gpui_renderer_d3d11::hdr_output;
mod keyboard;
pub mod native_frame;
pub mod notification_extras;
mod platform;
mod refresh_interval;
mod system_notifications;
mod system_settings;
mod timer_queue;
mod timer_step;
mod timer_thread;
mod util;
mod vsync;
mod window;
mod window_list;
mod wrapper;

pub(crate) use clipboard::*;
pub(crate) use destination_list::*;
pub(crate) use direct_write::*;
pub(crate) use dispatcher::*;
pub(crate) use display::*;
pub(crate) use events::*;
pub(crate) use frame_idle::*;
pub(crate) use gpui_message::*;
pub(crate) use keyboard::*;
pub(crate) use platform::*;
pub(crate) use system_notifications::*;
pub(crate) use system_settings::*;
pub(crate) use util::*;
pub(crate) use vsync::*;
pub(crate) use window::*;
pub(crate) use wrapper::*;

pub use platform::WindowsPlatform;

/// QUILL: the DirectWrite text system on its own, without a window, so
/// `crates/text-conformance` can check its layout against the other backends.
pub fn shaping_text_system() -> anyhow::Result<std::sync::Arc<dyn gpui::PlatformTextSystem>> {
    Ok(std::sync::Arc::new(DirectWriteTextSystem::new()?))
}

pub(crate) use windows::Win32::Foundation::HWND;
