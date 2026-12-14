// Modified by the Quill project (2026) from gpui-pre-linux 0.3.9 (Apache-2.0):
// adds the frame_idle and xsettings_scale modules. See
// third_party/gpui-platform-linux/QUILL-CHANGES.md.
mod client;
mod clipboard;
mod display;
mod event;
mod frame_idle;
mod present_retry;
mod window;
mod xim_handler;
mod xsettings_scale;

pub(crate) use client::*;
pub(crate) use clipboard::wait_for_clipboard_handovers;
pub(crate) use display::*;
pub(crate) use event::*;
pub(crate) use frame_idle::*;
pub(crate) use window::*;
pub(crate) use xim_handler::*;
pub(crate) use xsettings_scale::*;
