//! A standard reaction in an opened selector: the panel, the grid of a chat
//! that allows only some reactions, and the quick reaction picker (on the
//! settings page it rests: `quick_reaction_cells`).
//!
//! Telegram Desktop puts each reaction's `select_animation` in the list
//! those show (`UnifiedFactoryOwner`), where it loops like any custom emoji
//! until power saving holds it. So the picture is the strip's, moving. The
//! emoji stands in until the picture is there, and for an emoji that is not
//! one of Telegram's reactions.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::sticker_player::{HeadId, Part, ViewAsk};
use super::*;
use gpui_kit::*;
use quill::emoji_sets_style::font_probe::WINDOWS_COLOR_EMOJI_FONT;
use quill::state::ReactionChoice;
use quill::sticker_playback::player::PlayMode;
use std::time::Duration;

/// Windows gives some emoji ("✍") to a monochrome symbol font even with the
/// emoji variation selector, so a reaction drawn as text names the color
/// emoji font there.
pub(super) fn color_emoji(text: Div) -> Div {
    if cfg!(target_os = "windows") {
        text.font_family(WINDOWS_COLOR_EMOJI_FONT)
    } else {
        text
    }
}

/// What a selector's cell may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CellView {
    /// It asks for nothing and costs no tick.
    OutOfView,
    /// Its picture rests on the first frame.
    Still,
    /// It loops, unless motion is off.
    Moving,
}

impl QuillApp {
    /// A selector opens: each lookup that failed gets one more try.
    pub(super) fn retry_reaction_art(&mut self) {
        let session = self
            .live
            .as_mut()
            .map(|live| &mut live.driver.session)
            .or(self.demo_session.as_deref_mut());
        if let Some(session) = session {
            session.stickers.reaction_art.retry_failed_lookups();
        }
    }

    /// The picture of standard reaction `emoji` (TDLib's name for it),
    /// `side` square, or `fallback` while there is none. A cell out of view
    /// asks for nothing. `layer` is the
    /// animation layer that draws the frames, when the caller has one.
    pub(super) fn selector_reaction_picture(
        &self,
        emoji: &str,
        side: f32,
        view: CellView,
        layer: Option<&anim_layer::Layer>,
        fallback: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = emoji.replace('\u{fe0f}', "");
        let frame = move |kind: &'static str| {
            let selector = format!("reaction-picture-{kind}-{name}");
            div()
                .debug_selector(move || selector)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
        };
        let on_screen = view != CellView::OutOfView;
        let choice = ReactionChoice::Emoji(emoji.to_string());
        let Some(art) = self.cell_art(&choice) else {
            if on_screen {
                self.ask_for_reaction_art(emoji, cx);
            }
            return frame("glyph").child(fallback).into_any_element();
        };
        let item = art.select;
        // A row built past the viewport downloads nothing.
        let here = on_screen
            || self.session().is_some_and(|s| {
                s.media
                    .files
                    .get(&item.file_id.0)
                    .and_then(|file| file.usable_path())
                    .is_some()
            });
        if !here {
            return frame("glyph").child(fallback).into_any_element();
        }
        if view == CellView::Moving && !self.strip_still(cx) {
            let head = HeadId::of(Part::Chrome, ("reaction-selector", item.file_id.0));
            let ask = ViewAsk::emoji(item.file_id, item.format, head, PlayMode::Loop, side);
            let moving = anim_layer::with_layer(layer, || {
                let view = self.sticker_view(ask, cx)?;
                Some(anim_layer::frames(view).size(px(side)).into_any_element())
            });
            if let Some(moving) = moving {
                return frame("moving").child(moving).into_any_element();
            }
        }
        let head = HeadId::of(Part::Chrome, ("reaction-selector-still", item.file_id.0));
        let at = PlayMode::At(Duration::ZERO);
        let ask = ViewAsk::emoji(item.file_id, item.format, head, at, side);
        match self.sticker_still(ask, cx) {
            Some(picture) => frame("still")
                .child(img(ImageSource::Render(picture)).size(px(side)))
                .into_any_element(),
            None => frame("glyph").child(fallback).into_any_element(),
        }
    }

    /// `getEmojiReaction` for a reaction drawn outside a message's options
    /// (the quick reaction picker, a tag), unless it is known, on its way
    /// or failed.
    pub(super) fn ask_for_reaction_art(&self, emoji: &str, cx: &mut Context<Self>) {
        let unasked = self
            .session()
            .is_some_and(|s| s.reaction_stickers_needed(emoji));
        if !unasked || self.live.is_none() {
            return;
        }
        let emoji = emoji.to_string();
        self.defer_screen(cx, move |this, _| {
            if let Some(live) = this.live.as_mut() {
                let _ = live.driver.ensure_reaction_stickers(&emoji);
            }
        });
    }
}
