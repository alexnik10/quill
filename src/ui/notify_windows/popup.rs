//! Animated popup state and pending-notification types for custom notification
//! windows (`notify_windows`).

use super::Key;
use gpui_kit::*;
use quill::clock::Instant;
use quill::notify::OsNotification;
use quill::notify::custom::{self, FAST_ANIM_MS, SLOW_HIDE_MS};
use std::path::PathBuf;

/// A value moving from `from` to `to` (tdesktop `anim::value`).
#[derive(Debug, Clone, Copy)]
pub(super) struct Anim {
    pub(super) from: f32,
    pub(super) to: f32,
    pub(super) start: Instant,
    pub(super) ms: u64,
    pub(super) slow: bool,
}

impl Anim {
    pub(super) fn still(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            start: now,
            ms: 0,
            slow: false,
        }
    }

    pub(super) fn progress(&self, now: Instant) -> f32 {
        if self.ms == 0 {
            return 1.0;
        }
        let elapsed = now.saturating_duration_since(self.start).as_millis() as f32;
        (elapsed / self.ms as f32).clamp(0.0, 1.0)
    }

    pub(super) fn value(&self, now: Instant) -> f32 {
        let t = self.progress(now);
        let eased = if self.slow {
            custom::ease_in_circ(t)
        } else {
            t
        };
        self.from + (self.to - self.from) * eased
    }

    pub(super) fn done(&self, now: Instant) -> bool {
        self.progress(now) >= 1.0
    }

    /// Head for `to` from wherever the value is now.
    pub(super) fn retarget(&mut self, to: f32, ms: u64, slow: bool, now: Instant) {
        self.from = self.value(now);
        self.to = to;
        self.start = now;
        self.ms = ms;
        self.slow = slow;
    }
}

pub(super) enum PopupWindow {
    Opening { _open: Task<()> },
    Open(WindowHandle<gpui_kit::component::Root>),
}

/// One open (or opening) window and its motion.
pub(super) struct Popup {
    pub(super) id: u64,
    pub(super) window: PopupWindow,
    pub(super) view: Entity<super::NotifyView>,
    pub(super) height: f32,
    pub(super) shift: Anim,
    pub(super) opacity: Anim,
    /// Where the window was last put, so a still frame moves nothing.
    pub(super) placed: Option<super::position::Target>,
    pub(super) drawn_opacity: f32,
}

impl Popup {
    pub(super) fn handle(&self) -> Option<WindowHandle<gpui_kit::component::Root>> {
        match &self.window {
            PopupWindow::Opening { .. } => None,
            PopupWindow::Open(handle) => Some(*handle),
        }
    }

    /// Fading out: the opacity heads for zero (`hide`), until `unhide`.
    pub(super) fn hiding(&self) -> bool {
        self.opacity.to == 0.0
    }

    pub(super) fn hide(&mut self, slow: bool, now: Instant) {
        let ms = if slow { SLOW_HIDE_MS } else { FAST_ANIM_MS };
        // Restart from fully shown, as tdesktop does (its #28811).
        self.opacity = Anim::still(1.0, now);
        self.opacity.retarget(0.0, ms, slow, now);
    }

    pub(super) fn unhide(&mut self, now: Instant) {
        if self.hiding() {
            self.opacity.retarget(1.0, FAST_ANIM_MS, false, now);
        }
    }

    pub(super) fn close(&self, cx: &mut App) {
        if let Some(handle) = self.handle() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }
}

/// Where a shown notification stands. Unlinking leaves `Replying`: a window
/// that is fading out holds nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Live,
    /// The user is typing a reply: nothing fades.
    Replying,
    /// Read, closed or replaced: fading out, no longer counted.
    Unlinked,
}

pub(super) struct Shown {
    pub(super) id: u64,
    pub(super) key: Key,
    pub(super) popup: Popup,
    pub(super) stage: Stage,
    pub(super) started: Instant,
    pub(super) hold: super::hold::Hold,
}

impl Shown {
    pub(super) fn unlinked(&self) -> bool {
        self.stage == Stage::Unlinked
    }

    pub(super) fn replying(&self) -> bool {
        self.stage == Stage::Replying
    }

    /// Read, closed or replaced: no longer counted, and its window fades
    /// out (the stage and the fade change together, here only).
    pub(super) fn unlink(&mut self, now: Instant) {
        self.stage = Stage::Unlinked;
        self.popup.hide(false, now);
    }

    pub(super) fn start_reply(&mut self) {
        if self.stage == Stage::Live {
            self.stage = Stage::Replying;
        }
    }
}

pub(super) struct Pending {
    pub(super) notification: OsNotification,
    pub(super) icon: Option<PathBuf>,
    pub(super) preview: Option<PathBuf>,
    pub(super) locked: bool,
    pub(super) reply: bool,
}
