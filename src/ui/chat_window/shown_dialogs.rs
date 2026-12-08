//! Per-window kit dialog tracking shared between [`super::MainWindow`],
//! [`crate::ui::shell::QuillShell`], and dialog closers.
#![deny(clippy::indexing_slicing)]

use crate::ui::shell::DialogKind;
use gpui_kit::WindowId;
use gpui_kit::component::dialog::DialogId;

/// What a window's kit dialog layer shows: one value, moved by the shell
/// when it opens or swaps a dialog and by every closer (`on_close_kind`,
/// `close_kit_dialog_if_done`, an account switch).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::ui) enum Shown {
    #[default]
    None,
    Open(DialogKind, DialogId),
}

/// A window's [`Shown`], shared by its shell and the closers that hold only
/// `&QuillApp` (often inside a shell's own update). The cell is `Copy`
/// data, so no borrow outlives a call.
#[derive(Clone, Default)]
pub(crate) struct ShownDialog(std::rc::Rc<std::cell::Cell<Shown>>);

impl ShownDialog {
    pub(in crate::ui) fn kind(&self) -> Option<DialogKind> {
        match self.0.get() {
            Shown::Open(kind, _) => Some(kind),
            Shown::None => None,
        }
    }

    pub(in crate::ui) fn kind_and_id(&self) -> Option<(DialogKind, DialogId)> {
        match self.0.get() {
            Shown::Open(kind, id) => Some((kind, id)),
            Shown::None => None,
        }
    }

    pub(in crate::ui) fn set(&self, shown: Shown) {
        self.0.set(shown);
    }

    /// Take and clear the tracked `DialogId` when `kind` matches, leaving a
    /// different dialog untouched.
    pub(in crate::ui) fn take_kind(&self, kind: DialogKind) -> Option<DialogId> {
        if let Shown::Open(open_kind, id) = self.0.get()
            && open_kind == kind
        {
            self.0.set(Shown::None);
            return Some(id);
        }
        None
    }

    /// The dialog layer closed `kind` itself (Esc, backdrop, the close
    /// button); a different dialog shown since stays.
    pub(in crate::ui) fn close_kind(&self, kind: DialogKind) {
        let _ = self.take_kind(kind);
    }

    #[cfg(test)]
    pub(crate) fn is_none(&self) -> bool {
        self.kind().is_none()
    }
}

impl std::fmt::Debug for ShownDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.kind().fmt(f)
    }
}

impl PartialEq<Option<DialogKind>> for ShownDialog {
    fn eq(&self, other: &Option<DialogKind>) -> bool {
        self.kind() == *other
    }
}

/// [`super::MainWindow::shown_dialogs`]: each window's cell by window id. The
/// registry sits in a cell itself; every borrow is `try_borrow_mut` and a
/// busy cell reads as "nothing shown" instead of panicking.
#[derive(Default)]
pub(in crate::ui) struct ShownDialogs(
    std::cell::RefCell<std::collections::HashMap<WindowId, ShownDialog>>,
);

impl ShownDialogs {
    /// The shell of `window` keeps its dialog in `shown`.
    pub(in crate::ui) fn register(&self, window: WindowId, shown: &ShownDialog) {
        if let Ok(mut all) = self.0.try_borrow_mut() {
            all.insert(window, shown.clone());
        }
    }

    /// `window`'s kit dialog `kind` was closed from outside its shell,
    /// returning its `DialogId` without disturbing any different dialog open on top.
    pub(in crate::ui) fn take_kind(&self, window: WindowId, kind: DialogKind) -> Option<DialogId> {
        let Ok(all) = self.0.try_borrow_mut() else {
            return None;
        };
        all.get(&window)?.take_kind(kind)
    }

    /// `window`'s kit dialog was closed from outside its shell, returning its `DialogId` when one was tracked.
    pub(in crate::ui) fn close(&self, window: WindowId) -> Option<DialogId> {
        let Ok(all) = self.0.try_borrow_mut() else {
            return None;
        };
        let shown = all.get(&window)?;
        let id = shown.kind_and_id().map(|(_, id)| id);
        shown.set(Shown::None);
        id
    }

    /// The window is gone; nothing is left to show.
    pub(in crate::ui) fn forget(&self, window: WindowId) {
        if let Ok(mut all) = self.0.try_borrow_mut() {
            all.remove(&window);
        }
    }
}
