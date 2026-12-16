//! System Focus / Do Not Disturb awareness and the alert plan.
//!
//! tdesktop (`window/notifications_manager.cpp`, `platform/*/notifications_
//! manager_*`) lets the OS decide about banners, but skips its own sound and
//! its Dock bounce / taskbar flash while the system is in Do Not Disturb:
//! macOS reads the `doNotDisturb` preference of `com.apple.notificationcenterui`,
//! Windows asks `SHQueryUserNotificationState` plus Focus Assist, Linux reads
//! the `org.freedesktop.Notifications` `Inhibited` property. Quill does the
//! same, and on Linux also checks GNOME's `show-banners` switch.
//!
//! The query runs only when an alert is about to be decided (callers ask
//! lazily, never per frame). macOS reads CFPreferences in-process like
//! tdesktop; Linux shells out to gdbus/gsettings. Neither runs on the UI
//! thread: [`dnd_active`] returns the last answer and, when it is stale,
//! refreshes it on a short-lived worker (macOS refreshes in place: the
//! in-process read is cheap). The parsers are pure and tested.
#![deny(clippy::indexing_slicing)]

use crate::clock::{SystemTime, UNIX_EPOCH};
use crate::lang::{keys, tr};
use crate::locks::LockExt;
use std::sync::Mutex;

/// How long one answer is trusted. tdesktop re-queries macOS every few
/// seconds as well (`kQuerySettingsEachMs`).
const FRESH_MS: u64 = 5_000;

/// The Do Not Disturb probe: never asked, an answer and when it was read,
/// or a read on a worker (the older answer stays meanwhile). The stage holds
/// the worker, and a read leaves `Refreshing` by landing its answer or, when
/// it dies, by putting back what was there (its [`RefreshGuard`]).
#[derive(Debug)]
enum Dnd {
    Unknown,
    Known {
        on: bool,
        at_ms: u64,
    },
    Refreshing {
        last: Option<(bool, u64)>,
        _worker: std::thread::JoinHandle<Option<()>>,
    },
}

impl Dnd {
    /// The last answer; `false` until the first lands.
    fn on(&self) -> bool {
        match self {
            Self::Unknown => false,
            Self::Known { on, .. } => *on,
            Self::Refreshing { last, .. } => last.is_some_and(|(on, _)| on),
        }
    }

    /// The older answer, if there was one.
    fn last(&self) -> Option<(bool, u64)> {
        match self {
            Self::Unknown => None,
            Self::Known { on, at_ms } => Some((*on, *at_ms)),
            Self::Refreshing { last, .. } => *last,
        }
    }

    /// Settled again with the older answer, if there was one.
    fn settled(last: Option<(bool, u64)>) -> Self {
        match last {
            Some((on, at_ms)) => Self::Known { on, at_ms },
            None => Self::Unknown,
        }
    }
}

static DND: Mutex<Dnd> = Mutex::new(Dnd::Unknown);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Puts the older answer back when a refresh dies; a refresh that lands
/// its answer disarms it.
struct RefreshGuard {
    last: Option<(bool, u64)>,
    landed: Option<bool>,
}

impl Drop for RefreshGuard {
    fn drop(&mut self) {
        let mut state = DND.lock_or_recover();
        if matches!(*state, Dnd::Refreshing { .. }) {
            *state = match self.landed {
                Some(on) => Dnd::Known {
                    on,
                    at_ms: now_ms(),
                },
                None => Dnd::settled(self.last),
            };
        }
    }
}

/// Whether the OS is in Do Not Disturb / Focus right now (last known
/// answer; `false` until the first refresh lands). Never waits on another
/// thread; on macOS a stale answer is re-read in place (cheap, in-process).
pub fn dnd_active() -> bool {
    let now = now_ms();
    let mut state = DND.lock_or_recover();
    let stale = match &*state {
        Dnd::Unknown => true,
        Dnd::Known { at_ms, .. } => now.saturating_sub(*at_ms) > FRESH_MS,
        Dnd::Refreshing { .. } => false,
    };
    // macOS answers in-process from cfprefsd in well under a millisecond, and
    // callers only ask when an alert is pending, so a stale answer (Focus
    // toggled while Quill sat idle) is refreshed before it is used.
    #[cfg(target_os = "macos")]
    if stale {
        drop(state);
        let on = query_os_dnd();
        *DND.lock_or_recover() = Dnd::Known {
            on,
            at_ms: now_ms(),
        };
        return on;
    }
    let answer = state.on();
    if !stale {
        return answer;
    }
    let last = state.last();
    // The lock is held across the spawn, so a worker that ends at once waits
    // in its guard until its handle is in the stage. A worker that could not
    // start leaves the stage as it was, for the next ask to try again.
    let spawned = crate::thread_guard::spawn_guarded("quill-dnd", move || {
        let mut guard = RefreshGuard { last, landed: None };
        guard.landed = Some(query_os_dnd());
    });
    if let Ok(worker) = spawned {
        *state = Dnd::Refreshing {
            last,
            _worker: worker,
        };
    }
    answer
}

/// Whether anything needs the Do Not Disturb answer: only an alert that is
/// about to be decided does. Idle frames must not probe the OS.
pub fn needs_probe(wants_attention: bool, queued: usize) -> bool {
    wants_attention || queued > 0
}

/// Start the first query early so the first notification already knows.
pub fn warm() {
    let _ = dnd_active();
}

/// What a new notification does besides the OS banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlertInput {
    /// "Bounce the Dock icon / Flash the taskbar icon" setting.
    pub flash_enabled: bool,
    /// The decision already made for the sound (`Some` when one plays).
    pub sound_wanted: bool,
    /// The OS is in Do Not Disturb / Focus.
    pub dnd: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlertPlan {
    pub flash: bool,
    pub sound: bool,
}

/// tdesktop's `doMaybePlaySound` / `doMaybeFlashBounce`: both are skipped
/// while Do Not Disturb is on.
pub fn plan_alert(input: AlertInput) -> AlertPlan {
    AlertPlan {
        flash: input.flash_enabled && !input.dnd,
        sound: input.sound_wanted && !input.dnd,
    }
}

/// The settings row text, as tdesktop words it per platform
/// (`lng_settings_alert_*`).
pub fn attention_label() -> &'static str {
    if cfg!(target_os = "macos") {
        tr(keys::Q_SETTINGS_NOTIFICATIONS_ATTENTION_DOCK)
    } else if cfg!(windows) {
        tr(keys::Q_SETTINGS_NOTIFICATIONS_ATTENTION_TASKBAR)
    } else {
        tr(keys::Q_SETTINGS_NOTIFICATIONS_ATTENTION_WINDOW)
    }
}

/// `defaults read com.apple.notificationcenterui doNotDisturb` prints `1`
/// or `0`; a missing key is an error with no stdout. (macOS now reads the
/// preference in-process; the parser stays for diagnostics and tests.)
pub fn parse_defaults_bool(output: &str) -> bool {
    matches!(output.trim(), "1" | "true" | "YES")
}

/// `gdbus call ... Properties.Get ... Inhibited` prints `(<true>,)`.
pub fn parse_gdbus_bool(output: &str) -> bool {
    output.contains("<true>")
}

/// `gsettings get org.gnome.desktop.notifications show-banners` prints
/// `true` or `false`; banners off is GNOME's Do Not Disturb.
pub fn gnome_banners_off(output: &str) -> bool {
    output.trim() == "false"
}

/// `QUERY_USER_NOTIFICATION_STATE` values that silence alerts: no user at the
/// machine (1), presentation mode (4) and quiet time / Focus Assist (6).
/// Full-screen apps (2, 3) only hide banners, which Windows handles itself.
pub fn windows_state_is_dnd(state: i32) -> bool {
    matches!(state, 1 | 4 | 6)
}

#[cfg(target_os = "macos")]
fn query_os_dnd() -> bool {
    use core_foundation_sys::base::CFRelease;
    use core_foundation_sys::preferences::{
        CFPreferencesAppSynchronize, CFPreferencesGetAppBooleanValue,
    };
    use core_foundation_sys::string::{CFStringCreateWithCString, kCFStringEncodingUTF8};
    // tdesktop (`notifications_manager_mac.mm`) reads the same preference
    // in-process; no `defaults` child process.
    let app = c"com.apple.notificationcenterui";
    let key = c"doNotDisturb";
    // SAFETY: both C strings are NUL-terminated literals; the created
    // CFStrings are released exactly once below and not used afterwards.
    unsafe {
        let app_ref =
            CFStringCreateWithCString(std::ptr::null(), app.as_ptr(), kCFStringEncodingUTF8);
        let key_ref =
            CFStringCreateWithCString(std::ptr::null(), key.as_ptr(), kCFStringEncodingUTF8);
        let on = if app_ref.is_null() || key_ref.is_null() {
            false
        } else {
            CFPreferencesAppSynchronize(app_ref);
            CFPreferencesGetAppBooleanValue(key_ref, app_ref, std::ptr::null_mut()) != 0
        };
        if !app_ref.is_null() {
            CFRelease(app_ref.cast());
        }
        if !key_ref.is_null() {
            CFRelease(key_ref.cast());
        }
        on
    }
}

#[cfg(windows)]
fn query_os_dnd() -> bool {
    use windows_sys::Win32::UI::Shell::SHQueryUserNotificationState;
    let mut state: i32 = 0;
    // SAFETY: `state` is a valid, writable out parameter for the call.
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    hr >= 0 && windows_state_is_dnd(state)
}

#[cfg(target_os = "linux")]
fn query_os_dnd() -> bool {
    let run = |program: &str, args: &[&str]| {
        crate::child_timeout::stdout_within(
            program,
            args,
            crate::child_timeout::DESKTOP_QUERY_LIMIT,
        )
    };
    let inhibited = run(
        "gdbus",
        &[
            "call",
            "--session",
            "--dest",
            "org.freedesktop.Notifications",
            "--object-path",
            "/org/freedesktop/Notifications",
            "--method",
            "org.freedesktop.DBus.Properties.Get",
            "org.freedesktop.Notifications",
            "Inhibited",
        ],
    )
    .is_some_and(|out| parse_gdbus_bool(&out));
    inhibited
        || run(
            "gsettings",
            &["get", "org.gnome.desktop.notifications", "show-banners"],
        )
        .is_some_and(|out| gnome_banners_off(&out))
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn query_os_dnd() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dnd_silences_sound_and_flash() {
        let plan = plan_alert(AlertInput {
            flash_enabled: true,
            sound_wanted: true,
            dnd: true,
        });
        assert_eq!(
            plan,
            AlertPlan {
                flash: false,
                sound: false
            }
        );
    }

    #[test]
    fn flash_and_sound_are_independent_outside_dnd() {
        let plan = plan_alert(AlertInput {
            flash_enabled: true,
            sound_wanted: false,
            dnd: false,
        });
        assert!(plan.flash && !plan.sound);
        let plan = plan_alert(AlertInput {
            flash_enabled: false,
            sound_wanted: true,
            dnd: false,
        });
        assert!(!plan.flash && plan.sound);
    }

    #[test]
    fn parses_defaults_output() {
        assert!(parse_defaults_bool("1\n"));
        assert!(!parse_defaults_bool("0\n"));
        assert!(!parse_defaults_bool(""));
    }

    #[test]
    fn parses_gdbus_inhibited() {
        assert!(parse_gdbus_bool("(<true>,)\n"));
        assert!(!parse_gdbus_bool("(<false>,)\n"));
        assert!(!parse_gdbus_bool(""));
    }

    #[test]
    fn gnome_banners_off_is_dnd() {
        assert!(gnome_banners_off("false\n"));
        assert!(!gnome_banners_off("true\n"));
        assert!(!gnome_banners_off("No such schema"));
    }

    #[test]
    fn idle_frames_do_not_probe() {
        assert!(!needs_probe(false, 0));
        assert!(needs_probe(true, 0));
        assert!(needs_probe(false, 2));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_query_runs_in_process() {
        // Returns without spawning anything; the value depends on the host.
        let _ = query_os_dnd();
    }

    #[test]
    fn windows_states() {
        assert!(windows_state_is_dnd(4));
        assert!(windows_state_is_dnd(6));
        assert!(windows_state_is_dnd(1));
        assert!(!windows_state_is_dnd(2));
        assert!(!windows_state_is_dnd(5));
    }
}
