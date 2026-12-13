//! The one-time "Quill closed unexpectedly last time" notice, and the
//! clean-exit marker that keeps it from showing after a normal quit
//! (tdesktop's `tdata/working` file and its "Last time Telegram Desktop
//! crashed" window, `core/crash_report_window.cpp`). Quill shows a
//! notification instead of a separate window: the report stays on this
//! computer, and "Show log" opens the folder it is in.
//!
//! The notice waits until the main window is active: when Quill starts
//! hidden in the tray, it shows the first time the window is opened, and
//! the crash counts as seen only then.
#![deny(clippy::indexing_slicing)]

use gpui_kit::component::WindowExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::{App, AppContext as _, Window};
use quill::crash_log::PendingCrash;
use quill::lang::{keys, tr};
use std::path::{Path, PathBuf};

/// Call once while the main window is built: arms the clean-exit marker and
/// shows the notice after this update, once the kit root is in place.
///
/// The crash to report is picked here, once: the newest report from before
/// this run. A report written later (a panic on a thread no guard covers,
/// while Quill keeps running) never becomes this notice.
pub(crate) fn install(window: &Window, cx: &mut App) {
    watch_clean_exit(cx);
    let Some(root) = quill::settings::safe_app_root() else {
        return;
    };
    // `ui_main` already called `begin_run_with_native_handlers`: a previous
    // run that left its `running` file (killed, native fault) is a crash
    // report by now, which the lookup below finds.
    let Some(crash) = quill::crash_log::pending_crash(&root) else {
        return;
    };
    window.defer(cx, move |window, cx| {
        show_once_visible(root, crash, window, cx)
    });
}

/// Write the clean-exit marker when the app quits normally. A panic ends the
/// process without running quit observers, so the marker stays older than
/// the crash report. Reports written during this run are filed as caught
/// panics; a crash the user was never shown (the window stayed in the tray)
/// keeps its notice for the next launch (`crash_log::mark_clean_exit`).
fn watch_clean_exit(cx: &mut App) {
    cx.on_app_quit(|_| {
        if let Some(root) = quill::settings::safe_app_root() {
            quill::crash_log::mark_clean_exit(&root);
        }
        async {}
    })
    .detach();
}

/// Show the notice for `crash` now if the window is active, else the first
/// time it becomes active (Quill started hidden in the tray).
fn show_once_visible(root: PathBuf, crash: PendingCrash, window: &mut Window, cx: &mut App) {
    if window.is_window_active() {
        show_crash(&root, &crash, window, cx);
        return;
    }
    let gate = cx.new(|_| NoticeGate::Unseen { root, crash });
    // The observer holds the gate until the notice is shown; dropping this
    // handle then releases the gate, and the observer with it.
    let mut keep = Some(gate.clone());
    gate.update(cx, |_, cx| {
        cx.observe_window_activation(window, move |gate, window, cx| {
            if let Some((root, crash)) = gate.open(window.is_window_active()) {
                drop(keep.take());
                // Outside this activation callback and the root's update.
                window.defer(cx, move |window, cx| show_crash(&root, &crash, window, cx));
            }
        })
        .detach();
    });
}

/// Holds the crash to report (`Unseen`) until the window is first active, then
/// hands it over once: `Shown` keeps nothing, so a second activation has
/// nothing to show.
enum NoticeGate {
    Unseen { root: PathBuf, crash: PendingCrash },
    Shown,
}

impl NoticeGate {
    /// The crash to show now that the window's active state is `active`:
    /// given the first time it is active, never again after.
    fn open(&mut self, active: bool) -> Option<(PathBuf, PendingCrash)> {
        if !active {
            return None;
        }
        match std::mem::replace(self, Self::Shown) {
            Self::Unseen { root, crash } => Some((root, crash)),
            Self::Shown => None,
        }
    }
}

/// Show the notice for `crash` and acknowledge exactly that crash, so it is
/// shown once. Runs outside any update of the window's root view (the kit's
/// notification layer is read by the root).
fn show_crash(root: &Path, crash: &PendingCrash, window: &mut Window, cx: &mut App) {
    quill::crash_log::acknowledge(root, crash);
    window.push_notification(notice(crash), cx);
}

pub(in crate::ui) fn notice(crash: &PendingCrash) -> Notification {
    let report = crash.path.clone();
    Notification::new()
        .id::<CrashNotice>()
        .with_type(NotificationType::Warning)
        .title(tr(keys::Q_MISC_QUILL_CLOSED_UNEXPECTEDLY_LAST_TIME))
        .message(tr(if crash.disk_full {
            keys::Q_DISK_FULL_LAST_TIME
        } else {
            keys::Q_MISC_A_CRASH_REPORT_WAS_SAVED
        }))
        .action(move |_, _, cx| {
            let report = report.clone();
            Button::new("crash-notice-show-log")
                .label(tr(keys::Q_MISC_SHOW_LOG))
                .on_click(cx.listener(move |note, _, window, cx| {
                    note.dismiss(window, cx);
                    let failure = tr(keys::Q_AV_COULDNT_OPEN_THE_FOLDER).into();
                    super::os_open::reveal_from(&report, failure, window, cx);
                }))
        })
}

/// Identifies the notice so a second push replaces it.
struct CrashNotice;

#[cfg(test)]
mod gate_tests {
    use super::NoticeGate;
    use quill::crash_log::PendingCrash;
    use std::path::PathBuf;

    fn waiting() -> NoticeGate {
        NoticeGate::Unseen {
            root: PathBuf::from("root"),
            crash: PendingCrash {
                unix_secs: 1,
                path: PathBuf::from("report"),
                disk_full: false,
            },
        }
    }

    #[test]
    fn the_gate_opens_once_on_the_first_activation() {
        let mut gate = waiting();
        assert!(gate.open(false).is_none(), "hidden in the tray");
        assert!(gate.open(true).is_some(), "first shown");
        assert!(gate.open(false).is_none());
        assert!(gate.open(true).is_none(), "only once");
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests {
    use super::{show_crash, show_once_visible};
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, Render, TestAppContext, VisualTestContext, Window,
        div, px, size,
    };

    struct Blank;

    impl Render for Blank {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui_kit::test]
    fn a_pending_crash_shows_the_notice_once(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("quill-crash-notice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let logs = quill::crash_log::log_dir(&root);
        quill::crash_log::write_crash_file(&logs, 3_000, "report", 3).unwrap();

        cx.update(gpui_kit::init);
        let handle = cx.open_window(size(px(800.), px(500.)), |window, cx| {
            Root::new(cx.new(|_| Blank), window, cx)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        let crash = quill::crash_log::pending_crash(&root).unwrap();
        vcx.update(|window, cx| show_crash(&root, &crash, window, cx));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("crash-notice-show-log").is_some());
        });
        assert_eq!(quill::crash_log::pending_crash(&root), None, "shown once");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[gpui_kit::test]
    fn show_log_says_so_when_the_folder_fails_to_open_late(cx: &mut TestAppContext) {
        let root =
            std::env::temp_dir().join(format!("quill-crash-notice-late-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let logs = quill::crash_log::log_dir(&root);
        quill::crash_log::write_crash_file(&logs, 3_000, "report", 3).unwrap();

        cx.update(gpui_kit::init);
        let handle = cx.open_window(size(px(800.), px(500.)), |window, cx| {
            Root::new(cx.new(|_| Blank), window, cx)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        let crash = quill::crash_log::pending_crash(&root).unwrap();
        vcx.update(|window, cx| show_crash(&root, &crash, window, cx));
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
        let (answer, answered) = futures_channel::oneshot::channel();
        quill::platform::script_next_os_open(quill::platform::OsOpen::Pending(answered));
        vcx.update(|window, cx| window.click("crash-notice-show-log", cx));
        vcx.run_until_parked();
        let shown =
            |vcx: &mut VisualTestContext| vcx.update(|window, cx| window.notifications(cx).len());
        let before = shown(&mut vcx);
        answer.send(false).unwrap();
        vcx.run_until_parked();
        assert_eq!(shown(&mut vcx), before + 1, "the failure note");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[gpui_kit::test]
    fn a_hidden_window_waits_for_its_first_activation(cx: &mut TestAppContext) {
        let root =
            std::env::temp_dir().join(format!("quill-crash-notice-tray-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let logs = quill::crash_log::log_dir(&root);
        quill::crash_log::write_crash_file(&logs, 3_000, "report", 3).unwrap();

        cx.update(gpui_kit::init);
        let handle = cx.open_window(size(px(800.), px(500.)), |window, cx| {
            Root::new(cx.new(|_| Blank), window, cx)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.deactivate_window();
        let armed = root.clone();
        let crash = quill::crash_log::pending_crash(&root).unwrap();
        vcx.update(move |window, cx| show_once_visible(armed, crash, window, cx));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("crash-notice-show-log").is_none());
        });
        assert!(
            quill::crash_log::pending_crash(&root).is_some(),
            "not seen while hidden"
        );

        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("crash-notice-show-log").is_some());
        });
        assert_eq!(quill::crash_log::pending_crash(&root), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
