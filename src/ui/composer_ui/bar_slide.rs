//! The edit, reply and forward bars above the composer sliding open and
//! shut (`surface_reveal`), so the composer grows and shrinks instead of
//! jumping. Telegram Desktop shows its field header at once
//! (`FieldHeader::updateVisible`, `history_view_compose_controls.cpp`);
//! its pinned and sponsored bars slide (`Ui::SlideWrap`,
//! `slideWrapDuration` 150 ms), and the bars here follow those.
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::surface_reveal::{self, Attached, Presence, slide_open};
use gpui_kit::*;

/// A bar's height until it was laid out once: icon row plus two lines.
const BAR_GUESS: Pixels = px(46.);
/// The forward bar: a title, two lines and the option checkboxes.
const FORWARD_BAR_GUESS: Pixels = px(110.);
/// The composer column's `gap_2`.
const COLUMN_GAP: Pixels = px(8.);

impl QuillApp {
    /// The surface's scope: the open chat, so a bar never slides out of
    /// one chat into another.
    fn bar_scope(&self) -> u64 {
        self.open_chat_id().map_or(0, |chat| chat.0 as u64)
    }

    /// A bar's height before it was ever laid out: the style's, or `usual`.
    fn composer_bar_guess(&self, usual: Pixels) -> Pixels {
        self.shape().composer_bar_height.map_or(usual, px)
    }

    /// Follows `state` on `presence` and asks for frames while it moves.
    fn follow_bar<T: Clone + PartialEq>(
        &self,
        presence: &std::cell::RefCell<Presence<T>>,
        state: Option<T>,
        cx: &mut Context<Self>,
    ) -> Option<surface_reveal::Drawn<T>> {
        let now = surface_reveal::now_in(cx);
        let animate = surface_reveal::animate(cx);
        // A presence in use (a re-entrant render) draws no bar this frame
        // and the next one follows.
        let Ok(mut presence) = presence.try_borrow_mut() else {
            return None;
        };
        let drawn = presence.follow(state, self.bar_scope(), animate, now);
        let moving = presence.moving(now);
        drop(presence);
        if moving {
            self.slices
                .window
                .composer_bar_moved(cx.background_executor().now());
            self.request_animation_tick(60, cx);
        }
        drawn
    }

    /// The edit bar, sliding open over the composer when an edit starts
    /// and shut when it ends.
    pub(in crate::ui) fn composer_edit_bar_slot(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let drawn = self.follow_bar(
            &self.frame.surfaces.edit_bar,
            self.chat_ui
                .pending_edit()
                .map(quill::composer::ComposerEdit::for_display),
            cx,
        )?;
        let content = self
            .composer_edit_banner(&drawn.value, cx)
            .into_any_element();
        Some(slide_open(
            content,
            drawn.shown,
            self.frame.surfaces.edit_bar_size.height.clone(),
            self.composer_bar_guess(BAR_GUESS),
            COLUMN_GAP,
            Attached::Bottom,
        ))
    }

    /// The reply bar, likewise.
    pub(in crate::ui) fn composer_reply_bar_slot(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let drawn = self.follow_bar(
            &self.frame.surfaces.reply_bar,
            self.chat_ui.reply().cloned(),
            cx,
        )?;
        let content = self
            .composer_reply_banner(&drawn.value, cx)
            .into_any_element();
        Some(slide_open(
            content,
            drawn.shown,
            self.frame.surfaces.reply_bar_size.height.clone(),
            self.composer_bar_guess(BAR_GUESS),
            COLUMN_GAP,
            Attached::Bottom,
        ))
    }

    /// The forward bar, likewise. Its content comes from the forward
    /// draft, which is still there while the bar slides shut.
    pub(in crate::ui) fn forward_bar_slot(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let drawn = self.follow_bar(
            &self.frame.surfaces.forward_bar,
            self.forward_bar_here().then_some(()),
            cx,
        )?;
        let content = match self.shape().composer_bar_height {
            Some(height) => self.forward_line(height, cx),
            None => self.forward_bar(cx).into_any_element(),
        };
        Some(slide_open(
            content,
            drawn.shown,
            self.frame.surfaces.forward_bar_size.height.clone(),
            self.composer_bar_guess(FORWARD_BAR_GUESS),
            COLUMN_GAP,
            Attached::Bottom,
        ))
    }
}
