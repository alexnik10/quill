// Added by the Quill project (2026). See third_party/gpui-pre/QUILL-CHANGES.md.
//! QUILL: window callbacks that arrive while the App is borrowed.
//!
//! A platform can call a window callback synchronously from inside an App
//! update. Win32 sends `WM_MOVE`, `WM_SIZE`, `WM_SHOWWINDOW` and `WM_ACTIVATE`
//! to the window procedure from `ShowWindow`, `SetForegroundWindow` and
//! `SetWindowPos` before they return, and AppKit sends `windowDidMove:` and
//! `windowDidResize:` from `setFrame:`. The callback cannot borrow the App
//! there, so updating the window failed and the notification was lost: the
//! window kept stale bounds, a frame request went undrawn and a modifier
//! change from activation never reached the window (the `RefCell already
//! borrowed` errors in the `platform.log` of Quill issue #1583). A callback
//! that reports state the window reads when it runs is run once the update
//! on the stack has ended instead.

use std::{cell::Cell, rc::Rc};

use crate::AsyncApp;

/// Runs `run` now, or, when the App is borrowed further up this thread's
/// stack, as a foreground task once that borrow has ended. Deferred runs keep
/// their order; by the time one runs the platform may have moved on, so what
/// `run` reports must still hold then (bounds and modifiers are read from the
/// platform window when it runs).
pub(super) fn now_or_after_app_borrow(
    cx: &mut AsyncApp,
    run: impl FnOnce(&mut AsyncApp) + 'static,
) {
    if !cx.app_is_borrowed() {
        run(cx);
        return;
    }
    let mut later = cx.clone();
    cx.foreground_executor()
        .spawn(async move { run(&mut later) })
        .detach();
}

/// Numbers the reports of one callback that carries its state with it
/// (active, hovered), for [`latest_now_or_after_app_borrow`].
#[derive(Clone, Default)]
pub(super) struct Reports(Rc<Cell<u64>>);

/// [`now_or_after_app_borrow`] for a report that carries its state: a
/// deferred report that a later one overtook (the borrow ended and the
/// platform reported again before the deferred task ran) is skipped, so the
/// older state cannot overwrite the newer one.
pub(super) fn latest_now_or_after_app_borrow(
    cx: &mut AsyncApp,
    reports: &Reports,
    run: impl FnOnce(&mut AsyncApp) + 'static,
) {
    let report = reports.0.get().wrapping_add(1);
    reports.0.set(report);
    let reports = reports.clone();
    now_or_after_app_borrow(cx, move |cx| {
        if reports.0.get() == report {
            run(cx);
        }
    });
}
