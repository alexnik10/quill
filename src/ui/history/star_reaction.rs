//! The Star (paid) reaction's picture and the burst around its chip when
//! Stars are sent (Telegram Desktop `Reactions::lookupPaid` and
//! `animateReaction`). Desktop plays animations bundled with it; TDLib
//! sends none, so the picture is Quill's Star and the burst is one of the
//! server's generic reaction bursts, tinted gold.
#![deny(clippy::indexing_slicing)]

use super::chip_copy::{ChipColors, ChipCopies, ChipOnPicture, ChipTail};
use super::reaction_chip_art::{AROUND_SIDE, GLYPH_BOX, Playing, burst};
use super::*;
use crate::ui::earn::{STAR_GOLD, star_icon};
use crate::ui::sticker_player::{HeadId, Part, StickerView, ViewAsk};
use quill::ids::{ChatId, MessageId};
use quill::power_saving;
use quill::reaction_art::ReactionArt;
use quill::sticker_playback::Tint;
use quill::sticker_playback::player::{PlayMode, Rest};
use quill::telegram::envelope::StickerItem;

/// The Star, `side` square, findable by `name` in tests.
pub(in crate::ui) fn star_picture(name: impl Into<String>, side: f32) -> Div {
    let name = name.into();
    div()
        .debug_selector(move || name)
        .flex_none()
        .size(px(side))
        .child(star_icon(side))
}

/// The Star chip's glyph, with the burst over it while one plays.
pub(in crate::ui) fn star_chip_glyph(message_id: MessageId, playing: Option<&StarBurst>) -> Div {
    let id = message_id.0;
    star_glyph(format!("paid-reaction-star-{id}"))
        .children(playing.map(|star| {
            let playing = star.playing.clone();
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
        // Over the Star.
        .children(playing.map(|star| {
            burst(
                format!("paid-reaction-{id}"),
                star.view.clone(),
                Some(star.playing.clone()),
            )
        }))
}

/// The Star `chip` of a row on a picture, and its copy. With whether it is
/// yours, and its fill.
pub(in crate::ui) fn star_on_picture(
    chip: Stateful<Div>,
    copies: &ChipCopies,
    message_id: MessageId,
    count: String,
    (mine, fill): (bool, Hsla),
    cx: &App,
) -> AnyElement {
    let id = message_id.0;
    let gold: Hsla = warning().into();
    let told = copies.add(
        format!("paid-reaction-chip-{id}"),
        ChipColors {
            fill,
            line: match mine {
                true => gold,
                false => gold.opacity(0.5),
            },
            text: text_primary().into(),
        },
        ChipTail::Count(count),
        std::rc::Rc::new(move || {
            star_glyph(format!("paid-reaction-star-{id}-copy")).into_any_element()
        }),
        cx,
    );
    ChipOnPicture::new(chip, format!("paid-reaction-chip-focus-{id}"), told, None)
        .into_any_element()
}

/// The Star in the place of a chip's glyph.
fn star_glyph(name: String) -> Div {
    div()
        .flex_none()
        .relative()
        .size(px(GLYPH_BOX))
        .flex()
        .items_center()
        .justify_center()
        .child(star_picture(name, 15.))
}

/// The burst a Star chip is playing.
pub(in crate::ui) struct StarBurst {
    pub(super) view: StickerView,
    pub(super) playing: Playing,
}

fn burst_head(chat_id: ChatId, message_id: MessageId, generation: u32) -> HeadId {
    HeadId::of(
        Part::Chat,
        ("star-reaction", chat_id.0, message_id.0, generation),
    )
}

fn gold() -> Tint {
    let [_, r, g, b] = STAR_GOLD.to_be_bytes();
    Tint([b, g, r])
}

/// What a Star may burst with: its own effects as they are, else the
/// server's generic reaction bursts, tinted gold.
fn star_effects(art: &ReactionArt) -> (&[StickerItem], Option<Tint>) {
    match art.star_effects() {
        [] => (art.generic(), Some(gold())),
        own => (own, None),
    }
}

impl QuillApp {
    /// The burst due around `message`'s Star chip. Still with reduced
    /// motion or effects off: the play is spent, as for other reactions.
    pub(super) fn star_burst_art(
        &self,
        message: &HistoryMessage,
        cx: &mut Context<QuillApp>,
    ) -> Option<StarBurst> {
        let session = self.session()?;
        let art = &session.stickers.reaction_art;
        let (chat_id, message_id) = (message.chat_id, message.id);
        let now = cx.background_executor().now();
        if !art.star_play_open(chat_id, message_id, now) {
            return None;
        }
        if cx.reduce_motion()
            || power_saving::on(power_saving::Flag::EmojiChat)
            || power_saving::on(power_saving::Flag::ChatEffects)
        {
            art.skip_star(chat_id, message_id);
            return None;
        }
        // A send has the burst only if one is here.
        let (effects, tint) = star_effects(art);
        let here: Vec<_> = effects
            .iter()
            .filter(|item| self.sticker_path(item.file_id, cx).is_some())
            .collect();
        let (generation, mark) = art.play_star(chat_id, message_id, now, |generation| {
            let head = burst_head(chat_id, message_id, generation);
            here.iter().any(|item| {
                self.players
                    .stickers
                    .head_known(head, item.file_id.0)
                    .is_some()
            })
        })?;
        // Chosen once, at the first paint (tdesktop `randomLoadedFrom`).
        let chosen = match mark.started() {
            Some(start) => start.effect,
            None => (generation as usize)
                .checked_rem(here.len())
                .and_then(|at| here.get(at))
                .map(|item| item.file_id.0),
        };
        let Some(item) = here.iter().find(|item| Some(item.file_id.0) == chosen) else {
            mark.finish();
            return None;
        };
        let ask = ViewAsk::sticker(
            item.file_id,
            item.format,
            burst_head(chat_id, message_id, generation),
            PlayMode::Once(Rest::Last),
            AROUND_SIDE,
        )
        .tinted(tint);
        let view = self.sticker_view(ask, cx)?;
        if view.ended() == Some(true) || mark.effects_ended() {
            mark.finish();
            return None;
        }
        Some(StarBurst {
            view,
            playing: Playing {
                mark,
                effect: chosen,
                copies: false,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{gold, star_effects};
    use quill::reaction_art::ReactionArt;
    use quill::telegram::envelope::{StickerFormat, StickerItem};

    #[test]
    fn the_stars_own_effects_keep_their_colors() {
        let item = StickerItem {
            custom_emoji_id: None,
            id: 1,
            set_id: 0,
            emoji: String::new(),
            width: 512,
            height: 512,
            format: StickerFormat::Tgs,
            file_id: quill::ids::FileId(1),
            thumb_file_id: None,
            thumb_width: 0,
            thumb_height: 0,
            premium: None,
        };
        let mut art = ReactionArt::default();
        assert_eq!(star_effects(&art).1, Some(gold()), "a stand-in is gold");
        art.set_star_effects(vec![item.clone()]);
        assert_eq!(star_effects(&art), (&[item][..], None));
    }
}
