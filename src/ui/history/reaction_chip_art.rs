//! What a reaction chip draws (Telegram Desktop `history_view_reactions.cpp`
//! and `reaction_fly_animation.cpp`): a standard reaction is the first frame
//! of its `center_animation`, played once when added; a custom emoji loops.
#![deny(clippy::indexing_slicing)]

use super::reaction_copies_paint::copies_around;
use super::reaction_flight::{ReactionFlight, landing_spot};
use super::star_reaction::StarBurst;
use super::*;
use crate::ui::sticker_player::{HeadId, Part, StickerView, ViewAsk};
use quill::ids::{ChatId, MessageId};
use quill::power_saving;
use quill::reaction_art::PlayMark;
use quill::state::ReactionChoice;
use quill::sticker_playback::player::{PlayMode, Rest};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// The glyph's place in the chip (`reactionInlineSize`).
pub(super) const GLYPH_BOX: f32 = 18.;
/// `reactionInlineImage`: the center animation is drawn larger than its
/// place, since the sticker has a wide transparent margin.
const CENTER_SIDE: f32 = 32.;
/// Half of it for the `select_animation` stand-in (`fromSelectAnimation`).
const SELECT_SIDE: f32 = 16.;
/// The rate asked for until a draw takes a finished effect away.
const CLEAR_FPS: u32 = 30;
const FIRST_FRAME: PlayMode = PlayMode::At(Duration::ZERO);
/// The around animation, twice the center one (`ReactionFlyAnimation`
/// resolves it at `size * 2`).
pub(super) const AROUND_SIDE: f32 = CENTER_SIDE * 2.;
/// `AdjustCustomEmojiSize(emojiSize)`.
pub(super) const CUSTOM_SIDE: f32 = 20.;

// Whether the effect's painter last left a frame on screen (tests can't
// read the scene's sprites).
#[cfg(test)]
thread_local! {
    pub(super) static EFFECT_SHOWING: Cell<bool> = const { Cell::new(false) };
}

/// What one chip draws, and the side it is drawn at.
pub(in crate::ui) struct ChipArt {
    pub(super) draw: ChipDraw,
    pub(super) side: f32,
    /// The effect bursting around the chip while an add plays.
    pub(super) around: Option<StickerView>,
    /// The emoji its small copies are painted from, and their seed.
    pub(super) copies: Option<(StickerView, u64)>,
}

/// A play being painted: what the first paint tells its mark.
#[derive(Clone)]
pub(super) struct Playing {
    pub(super) mark: PlayMark,
    pub(super) effect: Option<i32>,
    pub(super) copies: bool,
}

impl Playing {
    /// Whether no Quill window has focus; what bursts out of the chip then
    /// ends. Asked of the platform: moving between two Quill windows is not
    /// losing focus.
    pub(super) fn stopped(&self, cx: &App) -> bool {
        let stopped = !crate::ui::frame_clock::focused(cx);
        if stopped {
            self.mark.end_effects();
        }
        stopped
    }
}

pub(super) enum ChipDraw {
    /// The animation layer draws it, ticking while it moves. `mark` is told
    /// when a one-time play is painted.
    Moving {
        view: StickerView,
        /// The one-time play it is on.
        playing: Option<Playing>,
        /// Shown until the clip has a frame: a chip is never empty.
        rest: Option<Arc<RenderImage>>,
    },
    /// The picked emoji is on its way.
    Awaiting {
        flight: ReactionFlight,
        picture: Option<Arc<RenderImage>>,
        /// Others gave this reaction too.
        others: bool,
    },
    /// Its first frame, a picture like any other: at rest it costs nothing.
    Still(Arc<RenderImage>),
}

/// What the chips of one message draw.
#[derive(Default)]
pub(in crate::ui) struct ReactionChipArt {
    /// The chips that have art ready, by choice. The others draw the emoji.
    chips: HashMap<ReactionChoice, ChipArt>,
    /// The burst around the Star chip.
    pub(super) star: Option<StarBurst>,
}

impl ChipArt {
    /// Its only giver's emoji is still flying to it.
    pub(super) fn awaited_alone(&self) -> bool {
        matches!(self.draw, ChipDraw::Awaiting { others: false, .. })
    }
}

impl ReactionChipArt {
    pub(super) fn get(&self, choice: &ReactionChoice) -> Option<&ChipArt> {
        self.chips.get(choice)
    }
}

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

/// The play head of the effect around a chip, one for each add.
pub(super) fn around_head(
    chat_id: ChatId,
    message_id: MessageId,
    emoji: &str,
    generation: u32,
) -> HeadId {
    HeadId::of(
        Part::Chat,
        (
            "reaction-around",
            chat_id.0,
            message_id.0,
            emoji,
            generation,
        ),
    )
}

/// `view` over the chip, drawn only while it plays (tdesktop paints the
/// effect only while it animates).
pub(super) fn burst(name: String, view: StickerView, playing: Option<Playing>) -> Div {
    let inset = px((GLYPH_BOX - AROUND_SIDE) / 2.);
    // Set once a draw left it out, after which it needs no more: not even a
    // paint, which would open a clip closed since.
    let cleared = Rc::new(Cell::new(false));
    let (fps_view, fps_cleared) = (view.clone(), cleared.clone());
    div()
        .debug_selector(move || format!("{name}-around"))
        .absolute()
        .top(inset)
        .left(inset)
        .size(px(AROUND_SIDE))
        .child(
            crate::ui::anim_layer::effect_painter(
                move || {
                    if fps_cleared.get() {
                        0
                    } else {
                        // Every tick until a draw leaves it out: near the
                        // end the view itself already asks for none.
                        fps_view.fps().max(CLEAR_FPS)
                    }
                },
                move |bounds, window, cx| {
                    // Past the play's limit too: a clip that cannot reopen
                    // never says it ended. Out of focus no tick would move
                    // it again.
                    let showing = !cleared.get()
                        && view.ended() != Some(true)
                        && !playing.as_ref().is_some_and(|playing| {
                            playing.stopped(cx)
                                || playing.mark.expired(cx.background_executor().now())
                        });
                    if showing {
                        view.paint(bounds, window);
                    } else {
                        cleared.set(true);
                    }
                    #[cfg(test)]
                    EFFECT_SHOWING.set(showing);
                },
            )
            .size_full(),
        )
}

impl QuillApp {
    /// A Saved Messages tag's reaction, as the chip under a message rests:
    /// the first frame of `center_animation`, or of `select_animation` at
    /// half its side (tdesktop `Reactions::resolveReactionImageFor`, which
    /// `SearchTags` draws). The emoji stands in until then.
    pub(in crate::ui) fn saved_tag_picture(
        &self,
        emoji: &str,
        cx: &mut Context<QuillApp>,
    ) -> AnyElement {
        let art = self
            .session()
            .and_then(|s| s.stickers.reaction_art.stickers(emoji));
        if art.is_none() {
            self.ask_for_reaction_art(emoji, cx);
        }
        let picture = art
            .and_then(|stickers| {
                let center = stickers.center.as_ref().map(|item| (item, CENTER_SIDE));
                center
                    .or_else(|| stickers.select.as_ref().map(|item| (item, SELECT_SIDE)))
                    .map(|(item, side)| (item.file_id, item.format, side))
            })
            .and_then(|(file, format, side)| {
                let head = HeadId::of(Part::Chrome, ("saved-tag", emoji));
                let ask = ViewAsk::sticker(file, format, head, FIRST_FRAME, side);
                Some((self.reaction_still(ask, cx)?, side))
            });
        let kind = if picture.is_some() { "still" } else { "glyph" };
        let selector = format!("saved-tag-picture-{kind}-{emoji}");
        let cell = div()
            .debug_selector(move || selector)
            .flex_none()
            .relative()
            .size(px(GLYPH_BOX))
            .flex()
            .items_center()
            .justify_center();
        match picture {
            Some((picture, side)) => {
                let inset = px((GLYPH_BOX - side) / 2.);
                cell.child(
                    img(ImageSource::Render(picture))
                        .absolute()
                        .top(inset)
                        .left(inset)
                        .size(px(side)),
                )
            }
            None => cell.child(
                crate::ui::reaction_picture::color_emoji(div())
                    .child(crate::ui::reactions::emoji_presentation(emoji)),
            ),
        }
        .into_any_element()
    }

    pub(in crate::ui) fn reaction_chip_art(
        &self,
        message: &HistoryMessage,
        cx: &mut Context<QuillApp>,
    ) -> ReactionChipArt {
        let mut out = ReactionChipArt::default();
        let Some(session) = self.session() else {
            return out;
        };
        out.star = self.star_burst_art(message, cx);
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
                    // Fetched ahead, so the first add already has it.
                    let effects = !still && !power_saving::on(power_saving::Flag::ChatEffects);
                    let around = stickers.around.as_ref().filter(|_| effects);
                    // Also fetches it: an add has the effect only if its
                    // file is here when it first shows.
                    let effect_here = around
                        .is_some_and(|around| self.sticker_path(around.file_id, cx).is_some());
                    let mut burst = None;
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
                    if let Some(flight) = self.flight_to(message.chat_id, message.id, &choice) {
                        // The play stays due until it lands.
                        let draw = ChipDraw::Awaiting {
                            flight,
                            picture: rest,
                            others: chip.total_count > i32::from(chip.is_chosen),
                        };
                        out.chips.insert(
                            choice,
                            ChipArt {
                                draw,
                                side,
                                around: None,
                                copies: None,
                            },
                        );
                        continue;
                    }
                    let now = cx.background_executor().now();
                    let playing = art
                        .play(message.chat_id, message.id, &choice, now, |generation| {
                            self.players
                                .stickers
                                .head_known(head(generation), file.0)
                                .is_some()
                        })
                        .and_then(|(generation, mark)| {
                            let chosen = around
                                .filter(|_| effect_here)
                                .map(|around| around.file_id.0);
                            let effect_file = mark.started().map_or(chosen, |s| s.effect);
                            let burst_head =
                                around_head(message.chat_id, message.id, emoji, generation);
                            let mode = PlayMode::Once(Rest::First);
                            let ask =
                                ViewAsk::sticker(file, item.format, head(generation), mode, side);
                            let view = self.sticker_view(ask, cx)?;
                            let gone = mark.effects_ended();
                            let effect = around
                                .filter(|_| effect_file.is_some() && !gone)
                                .and_then(|around| {
                                    let ask = ViewAsk::sticker(
                                        around.file_id,
                                        around.format,
                                        burst_head,
                                        PlayMode::Once(Rest::Last),
                                        AROUND_SIDE,
                                    );
                                    self.sticker_view(ask, cx)
                                });
                            // Over once the emoji ended and no effect still
                            // runs; one that never started does not count.
                            let bursting = effect
                                .as_ref()
                                .is_some_and(|effect| effect.ended() == Some(false));
                            if view.ended() == Some(true) && !bursting {
                                mark.finish();
                                return None;
                            }
                            burst = effect;
                            Some(ChipDraw::Moving {
                                view,
                                rest: rest.clone(),
                                playing: Some(Playing {
                                    mark,
                                    effect: effect_file,
                                    copies: false,
                                }),
                            })
                        });
                    playing
                        .or_else(|| rest.map(ChipDraw::Still))
                        .map(|draw| ChipArt {
                            draw,
                            side,
                            around: burst,
                            copies: None,
                        })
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
                    if let Some(flight) = self.flight_to(message.chat_id, message.id, &choice) {
                        let draw = ChipDraw::Awaiting {
                            flight,
                            picture: rest,
                            others: chip.total_count > i32::from(chip.is_chosen),
                        };
                        out.chips.insert(
                            choice,
                            ChipArt {
                                draw,
                                side: CUSTOM_SIDE,
                                around: None,
                                copies: None,
                            },
                        );
                        continue;
                    }
                    let looping = (!still).then(|| self.sticker_view(ask, cx)).flatten();
                    if still {
                        session
                            .stickers
                            .reaction_art
                            .skip(message.chat_id, message.id, &choice);
                    }
                    let add = looping.as_ref().and_then(|_| {
                        self.custom_reaction_play(message, &choice, *id, &item.emoji, cx)
                    });
                    let (playing, around, copies) = match (add, &looping) {
                        (Some(add), Some(view)) => (
                            Some(add.playing),
                            add.around,
                            add.copies.map(|seed| (view.clone(), seed)),
                        ),
                        _ => (None, None, None),
                    };
                    looping
                        .map(|view| ChipDraw::Moving {
                            view,
                            playing,
                            rest: rest.clone(),
                        })
                        .or_else(|| rest.map(ChipDraw::Still))
                        .map(|draw| ChipArt {
                            draw,
                            side: CUSTOM_SIDE,
                            around,
                            copies,
                        })
                }
            };
            if let Some(art) = art {
                out.chips.insert(choice, art);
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
    let play = match &art.draw {
        ChipDraw::Moving { playing, .. } => playing.clone(),
        ChipDraw::Awaiting { .. } | ChipDraw::Still(_) => None,
    };
    let copies = art
        .copies
        .clone()
        .zip(play.clone())
        .map(|((view, seed), playing)| copies_around(name.clone(), view, playing, seed));
    let around = art
        .around
        .clone()
        .map(|view| burst(name.clone(), view, play));
    let still = format!("{name}-still");
    let place = div()
        .debug_selector(move || name)
        .absolute()
        .top(inset)
        .left(inset)
        .size(px(art.side));
    cell.child(match &art.draw {
        ChipDraw::Moving {
            view,
            playing,
            rest,
        } => place
            .children(playing.clone().map(|playing| {
                // Painted only when the row is on screen.
                canvas(
                    |_, _, _| {},
                    move |_, _, _, cx| {
                        let now = cx.background_executor().now();
                        playing.mark.drawn(now, playing.effect, playing.copies);
                    },
                )
                .absolute()
                .size_full()
            }))
            .child(crate::ui::anim_layer::frames_over(view.clone(), rest.clone()).size_full()),
        ChipDraw::Awaiting {
            flight,
            picture,
            others,
        } => place.child(
            div()
                .debug_selector(move || format!("{still}-awaiting"))
                .relative()
                .size_full()
                // A reaction others gave keeps its emoji while yours flies
                // (tdesktop `skipImage`, history_view_reactions.cpp).
                .children(
                    picture
                        .clone()
                        .filter(|_| *others)
                        .map(|frame| img(ImageSource::Render(frame)).absolute().size_full()),
                )
                .child(landing_spot(flight.clone(), picture.clone())),
        ),
        ChipDraw::Still(frame) => place.child(
            div()
                .debug_selector(move || still)
                .size_full()
                .child(img(ImageSource::Render(frame.clone())).size_full()),
        ),
    })
    // Over the glyph.
    .children(around)
    .children(copies)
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
