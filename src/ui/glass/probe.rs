//! The system's Reduce Transparency and Increase Contrast, read after the
//! first window is up, as `reduce_motion_probe` reads Reduce Motion, and
//! again each time a Quill window becomes active: the person may be coming
//! back from the system's settings. One read runs at a time, with one more
//! after it if a window became active meanwhile. A read that fails keeps
//! the answer in force, for each setting on its own.
//!
//! The helper programs (`defaults`, `gsettings`) can hang on a wedged
//! settings daemon, so the question runs on the background executor with a
//! time limit; until it answers, glass counts the system as asking for no
//! reduction. `QUILL_REDUCE_TRANSPARENCY=1` and `QUILL_INCREASE_CONTRAST=1`
//! override it for tests and demos.
#![deny(clippy::indexing_slicing)]

use gpui_kit::component::Root;
use gpui_kit::*;
use std::sync::Arc;

/// What the system asks of glass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SystemGlass {
    pub(crate) reduce_transparency: bool,
    pub(crate) increase_contrast: bool,
}

/// One read of the system: `None` for a setting that could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Answer {
    reduce_transparency: Option<bool>,
    increase_contrast: Option<bool>,
}

type Read = Arc<dyn Fn() -> Answer + Send + Sync>;

/// The read under way, if any.
#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Reading(Task<()>),
    /// A window became active during the read, which may have looked before
    /// the setting changed: one more follows it.
    ReadingThenAgain(Task<()>),
}

struct Probe {
    read: Read,
    stage: Stage,
    /// What glass was last told.
    in_force: SystemGlass,
}

impl Global for Probe {}

/// Start the probe; its answers go through the funnel (`super::set_system`).
/// Call it before the first window opens.
pub(crate) fn start(cx: &mut App) {
    start_with(env_override(), Arc::new(read_system), cx);
}

fn start_with(overridden: SystemGlass, read: Read, cx: &mut App) {
    // An override stands in for the system: it is never read.
    if overridden != SystemGlass::default() {
        super::set_system(overridden, cx);
        return;
    }
    cx.set_global(Probe {
        read,
        stage: Stage::Idle,
        in_force: SystemGlass::default(),
    });
    // Every Quill window has a `Root`.
    cx.observe_new(|_: &mut Root, window, cx| {
        let Some(window) = window else {
            return;
        };
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                ask(cx);
            }
        })
        .detach();
    })
    .detach();
    ask(cx);
}

/// Read the system off the interface thread, or note that it must be read
/// again after the read under way.
fn ask(cx: &mut App) {
    if !cx.has_global::<Probe>() {
        return;
    }
    let probe = cx.global_mut::<Probe>();
    match std::mem::take(&mut probe.stage) {
        Stage::Idle => {
            let read = probe.read.clone();
            let task = cx.spawn(async move |cx| {
                let answer = cx.background_executor().spawn(async move { read() }).await;
                cx.update(|cx| answered(answer, cx));
            });
            cx.global_mut::<Probe>().stage = Stage::Reading(task);
        }
        Stage::Reading(task) | Stage::ReadingThenAgain(task) => {
            probe.stage = Stage::ReadingThenAgain(task);
        }
    }
}

fn answered(answer: Answer, cx: &mut App) {
    if !cx.has_global::<Probe>() {
        return;
    }
    let probe = cx.global_mut::<Probe>();
    let held = probe.in_force;
    probe.in_force = SystemGlass {
        reduce_transparency: answer
            .reduce_transparency
            .unwrap_or(held.reduce_transparency),
        increase_contrast: answer.increase_contrast.unwrap_or(held.increase_contrast),
    };
    let system = probe.in_force;
    // The task ending here is the one the stage holds; nothing awaits after.
    let again = matches!(std::mem::take(&mut probe.stage), Stage::ReadingThenAgain(_));
    super::set_system(system, cx);
    if again {
        ask(cx);
    }
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

fn env_override() -> SystemGlass {
    SystemGlass {
        reduce_transparency: env_flag("QUILL_REDUCE_TRANSPARENCY"),
        increase_contrast: env_flag("QUILL_INCREASE_CONTRAST"),
    }
}

/// A helper's answer. `ran` is whether it succeeded, with its stdout and
/// stderr, or `None` when it could not start or did not finish in time. A
/// failure that says the setting is not there (`missing`, in lower case)
/// means off; so does `defaults` naming a missing domain, "Error: Domain
/// '...' not found." (a bare "not found" could be anything).
#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn helper_reading(ran: Option<(bool, &str, &str)>, on: &str, missing: &[&str]) -> Option<bool> {
    match ran? {
        (true, out, _) => Some(out.trim() == on),
        (false, _, error) => {
            let error = error.to_lowercase();
            let no_domain = |line: &str| {
                let line = line.trim();
                line.starts_with("error: domain") && line.ends_with("not found.")
            };
            (missing.iter().any(|words| error.contains(words)) || error.lines().any(no_domain))
                .then_some(false)
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn helper_says(program: &str, args: &[&str], on: &str, missing: &[&str]) -> Option<bool> {
    let mut command = std::process::Command::new(program);
    // `gsettings` words its errors in the user's language otherwise.
    command.args(args).env("LC_ALL", "C");
    let limit = quill::child_timeout::DESKTOP_QUERY_LIMIT;
    let out = quill::child_timeout::output_within(&mut command, limit).ok();
    let ran = out.as_ref().map(|out| {
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        )
    });
    let ran = ran
        .as_ref()
        .map(|(ok, out, error)| (*ok, out.as_ref(), error.as_ref()));
    helper_reading(ran, on, missing)
}

/// A registry answer: a value that does not exist means off, an error or a
/// value that makes no sense is a failed read.
#[cfg(any(windows, test))]
fn registry_reading<T>(
    value: std::io::Result<Option<T>>,
    on: impl FnOnce(T) -> Option<bool>,
) -> Option<bool> {
    match value {
        Ok(Some(value)) => on(value),
        Ok(None) => Some(false),
        Err(_) => None,
    }
}

fn read_system() -> Answer {
    #[cfg(target_os = "macos")]
    {
        // What `defaults` says of a key nobody set: "Could not find key ..."
        // (macOS 27), "... does not exist" before.
        let key = |name: &str| {
            helper_says(
                "defaults",
                &["read", "com.apple.universalaccess", name],
                "1",
                &["could not find key", "does not exist"],
            )
        };
        Answer {
            reduce_transparency: key("reduceTransparency"),
            increase_contrast: key("increaseContrast"),
        }
    }
    #[cfg(target_os = "linux")]
    {
        // Linux has no standard Reduce Transparency; GNOME's high contrast
        // stands for Increase Contrast. A desktop without GNOME's schema
        // has no such setting.
        Answer {
            reduce_transparency: Some(false),
            increase_contrast: helper_says(
                "gsettings",
                &["get", "org.gnome.desktop.a11y.interface", "high-contrast"],
                "true",
                &["no such schema", "no such key"],
            ),
        }
    }
    #[cfg(windows)]
    {
        // Settings > Personalization > Colors > Transparency effects, and
        // a high-contrast theme (the HCF_HIGHCONTRASTON bit of Flags).
        let transparency = quill::winreg::get_dword(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
            "EnableTransparency",
        );
        let contrast_flags = quill::winreg::get_string(
            // A registry path, not interface text.
            concat!("Control Panel", "\\Accessibility\\HighContrast"),
            "Flags",
        );
        Answer {
            reduce_transparency: registry_reading(transparency, |enabled| Some(enabled == 0)),
            increase_contrast: registry_reading(contrast_flags, |flags| {
                flags.trim().parse::<u32>().ok().map(|flags| flags & 1 != 0)
            }),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        Answer {
            reduce_transparency: Some(false),
            increase_contrast: Some(false),
        }
    }
}

#[cfg(test)]
#[path = "probe_tests.rs"]
mod tests;
