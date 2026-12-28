//! Starting with Classic: the way back from a style that makes Settings hard
//! to use. What a person chose stays stored; it only does not count until
//! they say so in Settings or start Quill again.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// The launch option.
pub const CLASSIC_OPTION: &str = "--start-classic";

/// What this run draws with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartWith {
    /// The layout or the style that is stored.
    #[default]
    Stored,
    Classic,
}

impl StartWith {
    /// From the launch arguments, and `held`: whether Shift is down. It may be
    /// down by chance, so it counts, and is asked, only where a style is in
    /// use. A start in the tray is no one holding a key.
    pub fn from_launch(args: &[String], has_style: bool, held: impl FnOnce() -> bool) -> Self {
        let in_tray = || args.iter().any(|arg| arg == "--start-minimized");
        if option_given(args) || (has_style && !in_tray() && held()) {
            Self::Classic
        } else {
            Self::Stored
        }
    }
}

/// How this run starts; `has_style` says whether a style is in use. The first
/// call finds out: it comes when the settings are read, before there is a
/// window.
pub fn this_run(has_style: bool) -> StartWith {
    static START: OnceLock<StartWith> = OnceLock::new();
    *START.get_or_init(|| {
        let args: Vec<String> = std::env::args_os()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        // Tests do not listen to the keyboard of who runs them.
        let held = || cfg!(not(any(test, feature = "test-support"))) && shift_held();
        StartWith::from_launch(&args, has_style, held)
    })
}

/// Whether the launch arguments ask for Classic.
pub fn option_given(args: &[String]) -> bool {
    args.iter()
        .take_while(|arg| arg.as_str() != "--")
        .any(|arg| arg == CLASSIC_OPTION)
}

static LATER_LAUNCH: AtomicBool = AtomicBool::new(false);

/// A second launch had [`CLASSIC_OPTION`]: this running Quill is to show
/// Classic. The caller wakes the interface.
pub fn ask_running() {
    LATER_LAUNCH.store(true, Ordering::Release);
}

/// Whether a second launch asked since the last call.
pub fn take_running_ask() -> bool {
    LATER_LAUNCH.swap(false, Ordering::AcqRel)
}

/// Whether a Shift key is down now, before Quill has a window.
///
/// Wayland tells a program about keys only while one of its windows has the
/// focus, so there the answer is always no; the entry "Start with Classic" in
/// the app icon's menu passes [`CLASSIC_OPTION`] instead.
fn shift_held() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventSourceFlagsState(state_id: i32) -> u64;
        }
        const COMBINED_SESSION: i32 = 0;
        const SHIFT: u64 = 0x2_0000;
        // SAFETY: plain C call with a value argument and no pointers.
        unsafe { CGEventSourceFlagsState(COMBINED_SESSION) & SHIFT != 0 }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
        // SAFETY: a value argument and no pointers. The top bit says "down".
        unsafe { GetAsyncKeyState(i32::from(VK_SHIFT)) < 0 }
    }
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty()) {
            return false;
        }
        shift_held_on_x11().unwrap_or(false)
    }
    #[cfg(not(any(
        target_os = "macos",
        windows,
        target_os = "linux",
        target_os = "freebsd"
    )))]
    {
        false
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn shift_held_on_x11() -> Option<bool> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{ConnectionExt as _, KeyButMask};
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let pointer = connection.query_pointer(root).ok()?.reply().ok()?;
    Some(pointer.mask.contains(KeyButMask::SHIFT))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(args: &[&str]) -> Vec<String> {
        std::iter::once("quill")
            .chain(args.iter().copied())
            .map(String::from)
            .collect()
    }

    #[test]
    fn the_option_always_counts_and_the_key_is_asked_only_over_a_style() {
        use StartWith::{Classic, Stored};
        let launched = |given: &[&str], has_style, held| {
            StartWith::from_launch(&args(given), has_style, || held)
        };
        assert_eq!(launched(&["--start-classic"], false, false), Classic);
        assert_eq!(launched(&["a.png", "--start-classic"], true, true), Classic);
        assert_eq!(launched(&["--", "--start-classic"], true, false), Stored);
        assert_eq!(launched(&[], true, true), Classic);
        assert_eq!(launched(&[], true, false), Stored);
        assert_eq!(launched(&["--start-minimized"], true, true), Stored);
        let start = StartWith::from_launch(&args(&[]), false, || panic!("the key was asked for"));
        assert_eq!(start, Stored);
    }

    #[test]
    fn a_later_launch_passes_the_option_on() {
        let cwd = std::path::Path::new("/");
        let given = args(&["--start-classic"]);
        let forwarded = crate::start_files::forwarded_args_with_activation(&given[1..], cwd, None);
        assert_eq!(forwarded, [CLASSIC_OPTION]);
        assert_eq!(
            crate::start_files::relaunch_args(&given[1..], cwd),
            [CLASSIC_OPTION]
        );
        // What the running Quill makes of it. In the tray, so that no window
        // is asked for beside the tests of that.
        let given = args(&["--start-minimized", "--start-classic"]);
        let before = crate::wake::LINKS.epoch();
        crate::start_files::handle_forwarded_launch(&given[1..]);
        assert_ne!(crate::wake::LINKS.epoch(), before, "it is heard at once");
        assert!(take_running_ask());
        assert!(!take_running_ask(), "once");
    }
}
