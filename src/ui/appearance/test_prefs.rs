//! A test's own appearance prefs. Tests share one settings folder per
//! process (`quill::settings::use_isolated_app_root`: the first caller wins),
//! and every app a test builds loads its appearance prefs at start. A theme,
//! a density or a layout one test saved there would reach the apps of every
//! test that ran after or beside it, so each test keeps its appearance prefs
//! in a folder of its own: GPUI tests run on their own thread, and so does
//! every app they build. [`own_appearance_prefs`] starts a fresh one, or
//! names it, within a test.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

thread_local! {
    static ROOT: Cell<Option<PathBuf>> = const { Cell::new(None) };
}

/// This thread's appearance prefs folder, made on first use.
pub(super) fn root() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    ROOT.with(|root| {
        let path = root.take().unwrap_or_else(|| {
            let test = NEXT.fetch_add(1, Ordering::Relaxed);
            quill::scratch::process_dir(&format!("quill-test-appearance-{test}"))
        });
        root.set(Some(path.clone()));
        path
    })
}

/// Until dropped, this thread saves and loads its appearance prefs in a fresh
/// folder named after `prefix`.
#[must_use]
pub(in crate::ui) struct OwnAppearancePrefs;

pub(in crate::ui) fn own_appearance_prefs(prefix: &str) -> OwnAppearancePrefs {
    let dir = quill::scratch::process_dir(prefix);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    ROOT.with(|root| root.set(Some(dir)));
    OwnAppearancePrefs
}

impl Drop for OwnAppearancePrefs {
    fn drop(&mut self) {
        ROOT.with(|root| root.set(None));
    }
}
