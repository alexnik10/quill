//! The viewer over the whole of its window. tdesktop's is a window of its
//! own, so the window behind it loses activation and its animations pause
//! (`isGifPausedAtLeastFor`). Quill's is an overlay: once it has faded in,
//! what shows through its backdrop holds still (no ticks).

use super::VIEWER_SHOW_MS;
use crate::ui::app::QuillApp;
use gpui_kit::{App, Context};
use quill::clock::Instant;
use quill::text::TextEntityKind;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Opening {
    open_gen: u64,
    shown_at: Instant,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::ui) struct ViewerCover {
    open: Option<Opening>,
}

impl ViewerCover {
    pub(in crate::ui) fn follow(self, open_gen: Option<u64>, now: Instant) -> Self {
        let open = open_gen.map(|open_gen| match self.open {
            Some(open) if open.open_gen == open_gen => open,
            _ => Opening {
                open_gen,
                shown_at: now + Duration::from_millis(VIEWER_SHOW_MS),
            },
        });
        Self { open }
    }

    /// Whether the viewer has faded in, so what is behind it holds still.
    pub(in crate::ui) fn holds_still_at(self, now: Instant) -> bool {
        self.open.is_some_and(|open| now >= open.shown_at)
    }
}

/// Where what a window is building now sits to its media viewer. The
/// slices are known by their ids (`Slices::under_viewer`); everything the
/// window builds itself is known by this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) enum Stacking {
    /// Over the viewer, the viewer itself, or no window being built.
    #[default]
    Front,
    Behind,
}

impl QuillApp {
    /// Build content that sits behind the window's viewer: once that has
    /// faded in, the content asks for no ticks.
    pub(in crate::ui) fn behind_viewer<R>(
        &mut self,
        cx: &mut Context<Self>,
        build: impl FnOnce(&mut Self, &mut Context<Self>) -> R,
    ) -> R {
        let outer = self.frame.building.replace(Stacking::Behind);
        let built = build(self, cx);
        self.frame.building.set(outer);
        built
    }

    /// Whether the viewer of the window in place has faded in.
    pub(in crate::ui) fn viewer_holds_still(&self, cx: &App) -> bool {
        let cover = self.slices.window.viewer_cover.get();
        cover.holds_still_at(cx.background_executor().now())
    }

    /// Whether what asks for a tick now is out of sight behind the viewer.
    pub(in crate::ui) fn tick_behind_viewer(&self, cx: &App) -> bool {
        self.frame.building.get() == Stacking::Behind && self.viewer_holds_still(cx)
    }

    /// Whether the content asking for a tick is painted behind the viewer:
    /// built as such, or drawn in a slice the viewer covers. What is over
    /// the viewer (a story, the reaction flight) is neither.
    pub(in crate::ui) fn painted_behind_viewer(&self, cx: &App) -> bool {
        let now = cx.background_executor().now();
        self.tick_behind_viewer(cx)
            || self
                .slices
                .current()
                .is_some_and(|slice| self.slices.under_viewer(slice, now))
    }

    /// Spoiler specks were painted, somewhere in the window. Behind a
    /// still viewer only those over it keep drifting: its caption's, and
    /// a story's.
    pub(in crate::ui) fn specks_in_sight(&self, cx: &App) -> bool {
        !self.viewer_holds_still(cx)
            || self.stories.viewer.is_open()
            || self.viewer.state.current().is_some_and(|item| {
                item.caption_entities
                    .iter()
                    .any(|entity| entity.kind == TextEntityKind::Spoiler)
            })
    }

    /// As a window renders, the main one or a chat window: note its
    /// viewer's opening, for the animations behind it.
    pub(in crate::ui) fn follow_viewer_cover(&self, cx: &mut Context<Self>) {
        let opening = self
            .viewer
            .state
            .is_open()
            .then_some(self.viewer.state.opened().get());
        let cover = &self.slices.window.viewer_cover;
        cover.set(cover.get().follow(opening, cx.background_executor().now()));
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "cover_tests.rs"]
mod tests;
