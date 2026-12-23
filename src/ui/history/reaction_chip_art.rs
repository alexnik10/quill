//! What a reaction chip draws (Telegram Desktop `history_view_reactions.cpp`
//! and `reaction_fly_animation.cpp`): a standard reaction is the first frame
//! of its `center_animation`, played once when added; a custom emoji loops.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::sticker_player::{HeadId, Part, StickerView, ViewAsk};
use quill::ids::{ChatId, MessageId};
use quill::power_saving;
use quill::reaction_art::PlayMark;
use quill::state::ReactionChoice;
use quill::sticker_playback::player::{PlayMode, Rest};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// The glyph's place in the chip (`reactionInlineSize`).
pub(super) const GLYPH_BOX: f32 = 18.;
/// `reactionInlineImage`: the center animation is drawn larger than its
/// place, since the sticker has a wide transparent margin.
const CENTER_SIDE: f32 = 32.;
/// Half of it for the `select_animation` stand-in (`fromSelectAnimation`).
const SELECT_SIDE: f32 = 16.;
const FIRST_FRAME: PlayMode = PlayMode::At(Duration::ZERO);
/// `AdjustCustomEmojiSize(emojiSize)`.
pub(super) const CUSTOM_SIDE: f32 = 20.;

/// What one chip draws, and the side it is drawn at.
pub(in crate::ui) struct ChipArt {
    pub(super) draw: ChipDraw,
    pub(super) side: f32,
}

pub(super) enum ChipDraw {
    /// The animation layer draws it, ticking while it moves. `mark` is told
    /// when a one-time play is painted.
    Moving {
        view: StickerView,
        mark: Option<PlayMark>,
    },
    /// Its first frame, a picture like any other: at rest it costs nothing.
    Still(Arc<RenderImage>),
}

/// The chips of one message that have art ready, by choice. The others draw
/// the emoji.
pub(in crate::ui) type ReactionChipArt = HashMap<ReactionChoice, ChipArt>;

/// The play head of a standard reaction's chip: a new one for each add
/// (`generation`), and 0 for the chip at rest.
pub(super) fn reaction_head(
    chat_id: ChatId,
    message_id: MessageId,
    emoji: &str,
    generation: u32,
) -> HeadId {
    HeadId::of(
        Part::Chat,
        ("reaction", chat_id.0, message_id.0, emoji, generation),
    )
}

impl QuillApp {
    pub(in crate::ui) fn reaction_chip_art(
        &self,
        message: &HistoryMessage,
        cx: &mut Context<QuillApp>,
    ) -> ReactionChipArt {
        let mut out = ReactionChipArt::new();
        let Some(session) = self.session() else {
            return out;
        };
        // Still chips: reduced motion, and "Animated emoji" in chats off.
        let still = cx.reduce_motion() || power_saving::on(power_saving::Flag::EmojiChat);
        for chip in message.reaction_chips() {
            let Some(choice) = ReactionChoice::from_type(&chip.reaction_type) else {
                continue;
            };
            let art = match &choice {
                ReactionChoice::Emoji(emoji) => {
                    let art = &session.stickers.reaction_art;
                    let Some(stickers) = art.stickers(emoji) else {
                        continue;
                    };
                    let Some((item, side)) = stickers
                        .center
                        .as_ref()
                        .map(|item| (item, CENTER_SIDE))
                        .or_else(|| stickers.select.as_ref().map(|item| (item, SELECT_SIDE)))
                    else {
                        continue;
                    };
                    let file = item.file_id;
                    let head =
                        |generation| reaction_head(message.chat_id, message.id, emoji, generation);
                    // Also kept while it plays, for when it is over.
                    let rest = self.reaction_still(
                        ViewAsk::sticker(file, item.format, head(0), FIRST_FRAME, side),
                        cx,
                    );
                    if still {
                        art.skip(message.chat_id, message.id, &choice);
                    }
                    let playing = art
                        .play(message.chat_id, message.id, &choice, |generation| {
                            self.players
                                .stickers
                                .head_known(head(generation), file.0)
                                .is_some()
                        })
                        .filter(|_| !still)
                        // Played through: back to the picture.
                        .filter(|(generation, _)| {
                            self.players
                                .stickers
                                .head_progress(head(*generation), file.0)
                                .is_none_or(|(at, total)| at < total)
                        })
                        .and_then(|(generation, mark)| {
                            let mode = PlayMode::Once(Rest::First);
                            let ask =
                                ViewAsk::sticker(file, item.format, head(generation), mode, side);
                            let view = self.sticker_view(ask, cx)?;
                            Some(ChipDraw::Moving {
                                view,
                                mark: Some(mark),
                            })
                        });
                    playing
                        .or_else(|| rest.map(ChipDraw::Still))
                        .map(|draw| ChipArt { draw, side })
                }
                ReactionChoice::CustomEmoji(id) => {
                    let Some(item) = session.stickers.emoji.custom_emoji_stickers.lookup(*id)
                    else {
                        continue;
                    };
                    let head = HeadId::of(Part::Chat, ("reaction-emoji", *id));
                    let ask = ViewAsk::emoji(
                        item.file_id,
                        item.format,
                        head,
                        self.sticker_mode(),
                        CUSTOM_SIDE,
                    );
                    let rest = self.reaction_still(
                        ViewAsk {
                            head: HeadId::of(Part::Chat, ("reaction-emoji-still", *id)),
                            ..ask
                        },
                        cx,
                    );
                    let looping = (!still)
                        .then(|| self.sticker_view(ask, cx))
                        .flatten()
                        .map(|view| ChipDraw::Moving { view, mark: None });
                    looping
                        .or_else(|| rest.map(ChipDraw::Still))
                        .map(|draw| ChipArt {
                            draw,
                            side: CUSTOM_SIDE,
                        })
                }
            };
            if let Some(art) = art {
                out.insert(choice, art);
            }
        }
        out
    }

    /// The first frame of `ask`'s sticker, kept for the session once drawn.
    fn reaction_still(&self, ask: ViewAsk, cx: &mut Context<QuillApp>) -> Option<Arc<RenderImage>> {
        let account = self.session()?.account.clone();
        let window = self.windows.scope;
        let key = (account, ask.file, ask.key(window).edge);
        if let Some(frame) = self
            .players
            .reaction_stills
            .try_borrow_mut()
            .ok()
            .and_then(|mut stills| stills.get(&key))
        {
            return Some(frame);
        }
        let frame = self.sticker_still(ask, cx)?;
        if let Ok(mut stills) = self.players.reaction_stills.try_borrow_mut() {
            stills.keep(key, frame.clone());
        }
        Some(frame)
    }
}

/// A chip's glyph in its [`GLYPH_BOX`]: the animation when ready, else
/// `fallback`.
pub(super) fn chip_glyph(
    name: String,
    art: Option<&ChipArt>,
    fallback: impl FnOnce() -> AnyElement,
) -> Div {
    let cell = div()
        .flex_none()
        .relative()
        .size(px(GLYPH_BOX))
        .flex()
        .items_center()
        .justify_center();
    let Some(art) = art else {
        return cell.child(fallback());
    };
    let inset = px((GLYPH_BOX - art.side) / 2.);
    let place = div()
        .debug_selector(move || name)
        .absolute()
        .top(inset)
        .left(inset)
        .size(px(art.side));
    cell.child(match &art.draw {
        ChipDraw::Moving { view, mark } => place
            .children(mark.clone().map(|mark| {
                // Painted only when the row is on screen.
                canvas(|_, _, _| {}, move |_, _, _, _| mark.drawn())
                    .absolute()
                    .size_full()
            }))
            .child(crate::ui::anim_layer::frames(view.clone()).size_full()),
        ChipDraw::Still(frame) => place.child(img(ImageSource::Render(frame.clone())).size_full()),
    })
}

impl QuillApp {
    /// [`Self::reaction_chip_art`] for the album item whose reactions show
    /// under the album.
    pub(in crate::ui) fn album_reaction_chip_art(
        &self,
        messages: &[&HistoryMessage],
        cx: &mut Context<QuillApp>,
    ) -> ReactionChipArt {
        super::reaction_chip_row::album_reactions_owner(messages)
            .map(|owner| self.reaction_chip_art(owner, cx))
            .unwrap_or_default()
    }
}
