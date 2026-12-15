mod dispatcher;
mod display_connection;
mod headless;
mod keyboard;
mod platform;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod power;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod recovery_timers;
mod system_notifications;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod text_system;
#[cfg(feature = "wayland")]
mod wayland;
#[cfg(feature = "x11")]
mod x11;

#[cfg(any(feature = "wayland", feature = "x11"))]
mod xdg_desktop_portal;

pub use dispatcher::*;
pub(crate) use display_connection::{Backend, DisplayConnection, select_backend};
pub(crate) use headless::*;
pub(crate) use keyboard::*;
pub(crate) use platform::*;
#[cfg(any(feature = "wayland", feature = "x11"))]
pub(crate) use recovery_timers::{RecoveryTimers, TimerKind};
#[cfg(any(feature = "wayland", feature = "x11"))]
pub(crate) use text_system::*;
#[cfg(feature = "wayland")]
pub(crate) use wayland::*;
#[cfg(feature = "x11")]
pub(crate) use x11::*;

use std::rc::Rc;

use gpui::WindowingModes;

/// Returns the default platform implementation for the current OS.
///
/// A windowed platform connects to the display server the process environment names, or starts
/// headless when it names none, and can switch between those modes later. A headless platform
/// stays headless.
pub fn current_platform(headless: bool) -> Rc<dyn gpui::Platform> {
    if headless || std::env::var_os("GPUI_HEADLESS").is_some() {
        linux_platform(WindowingModes::HEADLESS)
    } else {
        linux_platform(WindowingModes::all())
    }
}

/// Returns a platform that may switch among `allowed_modes`.
///
/// It starts windowed in the process's own environment, or headless if that names no allowed
/// display server. Set another initial mode with [`gpui::Application::with_windowing`].
pub fn linux_platform(allowed_modes: WindowingModes) -> Rc<dyn gpui::Platform> {
    Rc::new(LinuxPlatform::new(allowed_modes))
}

// Quill: carry a compositor-issued Wayland `xdg_activation_v1` token (from a
// second launch's `XDG_ACTIVATION_TOKEN` or a notification daemon's
// `ActivationToken` D-Bus signal) into `WaylandWindow::activate` without
// changing upstream `PlatformWindow`. Scoped to one call so an unconsumed
// token never leaks to a later unrelated activation.
thread_local! {
    static PENDING_ACTIVATION_TOKEN: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
}

struct ActivationTokenGuard(Option<String>);

impl Drop for ActivationTokenGuard {
    fn drop(&mut self) {
        PENDING_ACTIVATION_TOKEN.set(self.0.take());
    }
}

/// Runs `f` with `token` available to the next `WaylandWindow::activate` call
/// on this thread, clearing any unconsumed token when `f` returns.
pub fn with_activation_token<R>(token: Option<&str>, f: impl FnOnce() -> R) -> R {
    let cleaned = token
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.chars().any(char::is_control))
        .map(str::to_owned);
    let previous = PENDING_ACTIVATION_TOKEN.replace(cleaned);
    let _guard = ActivationTokenGuard(previous);
    f()
}

#[cfg(feature = "wayland")]
pub(crate) fn take_pending_activation_token() -> Option<String> {
    PENDING_ACTIVATION_TOKEN.take()
}

#[cfg(test)]
mod activation_token_tests {
    use super::*;

    #[test]
    fn activation_token_is_single_use_and_scoped() {
        assert_eq!(PENDING_ACTIVATION_TOKEN.take(), None);
        with_activation_token(Some("tok-1"), || {
            assert_eq!(PENDING_ACTIVATION_TOKEN.take().as_deref(), Some("tok-1"));
            assert_eq!(PENDING_ACTIVATION_TOKEN.take(), None);
        });
        assert_eq!(PENDING_ACTIVATION_TOKEN.take(), None);

        // An unconsumed token is cleared when the scope ends.
        with_activation_token(Some("tok-unused"), || {});
        assert_eq!(PENDING_ACTIVATION_TOKEN.take(), None);

        // Blank or control-character tokens are ignored.
        with_activation_token(Some("  "), || {
            assert_eq!(PENDING_ACTIVATION_TOKEN.take(), None);
        });
        with_activation_token(Some("bad\ntoken"), || {
            assert_eq!(PENDING_ACTIVATION_TOKEN.take(), None);
        });
    }
}
