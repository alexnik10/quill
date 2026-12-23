//! What plays when a custom emoji reaction is added: a generic effect around
//! the chip and small copies of the emoji (Telegram Desktop
//! `ReactionFlyAnimation` with `chooseGenericAnimation`).
#![deny(clippy::indexing_slicing)]

use super::reaction_chip_art::{AROUND_SIDE, Playing, around_head};
use crate::ui::app::QuillApp;
use crate::ui::sticker_player::{StickerView, ViewAsk};
use gpui_kit::*;
use quill::power_saving;
use quill::reaction_copies::COPIES_FOR;
use quill::state::{HistoryMessage, ReactionChoice};
use quill::sticker_playback::player::{PlayMode, Rest};
use quill::telegram::envelope::StickerItem;

pub(super) struct CustomPlay {
    pub(super) playing: Playing,
    pub(super) around: Option<StickerView>,
    /// The seed of the copies, when they are part of it.
    pub(super) copies: Option<u64>,
}

/// One number for one add, the same on every build.
fn seed(message: i64, emoji: i64, generation: u32) -> u64 {
    (message as u64)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(emoji as u64)
        .rotate_left(17)
        ^ u64::from(generation)
}

impl QuillApp {
    /// The play the chip of custom emoji `id` is on, `None` when it rests.
    pub(super) fn custom_reaction_play(
        &self,
        message: &HistoryMessage,
        choice: &ReactionChoice,
        id: i64,
        stands_for: &str,
        cx: &mut Context<QuillApp>,
    ) -> Option<CustomPlay> {
        let art = &self.session()?.stickers.reaction_art;
        let now = cx.background_executor().now();
        // Over by time, not by a head of its own: the emoji loops on.
        let (generation, mark) = art.play(message.chat_id, message.id, choice, now, |_| true)?;
        let seed = seed(message.id.0, id, generation);
        let started = mark.started();
        let effects = !power_saving::on(power_saving::Flag::ChatEffects);
        // Its own emoji's effect, where that is a reaction and here; else
        // one of the generic ones that are.
        let own = art
            .stickers(stands_for)
            .and_then(|stickers| stickers.around.as_ref());
        let there: Vec<&StickerItem> = own
            .into_iter()
            .chain(art.generic())
            .filter(|item| effects && self.sticker_path(item.file_id, cx).is_some())
            .collect();
        let chosen = match own {
            Some(own) if there.iter().any(|item| item.file_id == own.file_id) => Some(own),
            _ => usize::try_from(seed % there.len().max(1) as u64)
                .ok()
                .and_then(|i| there.get(i).copied()),
        };
        let effect_file = started.map_or(chosen.map(|item| item.file_id.0), |s| s.effect);
        let copies = started.map_or(effects, |s| s.copies);
        let head = around_head(message.chat_id, message.id, &id.to_string(), generation);
        let item = own
            .into_iter()
            .chain(art.generic())
            .find(|item| Some(item.file_id.0) == effect_file)
            .filter(|_| !mark.effects_ended())
            // Past the copies, a head that went with the chat stays gone:
            // the effect never starts over. Until then its clip may still
            // be opening.
            .filter(|item| {
                started.is_none_or(|s| s.age(now) < COPIES_FOR)
                    || self
                        .players
                        .stickers
                        .head_known(head, item.file_id.0)
                        .is_some()
            });
        let around = item.and_then(|item| {
            let ask = ViewAsk::sticker(
                item.file_id,
                item.format,
                head,
                PlayMode::Once(Rest::Last),
                AROUND_SIDE,
            );
            self.sticker_view(ask, cx)
        });
        let bursting = around
            .as_ref()
            .is_some_and(|around| around.ended() == Some(false));
        let flying =
            !mark.effects_ended() && started.is_none_or(|s| s.copies && s.age(now) < COPIES_FOR);
        if !flying && !bursting {
            mark.finish();
            return None;
        }
        Some(CustomPlay {
            playing: Playing {
                mark,
                effect: effect_file,
                copies,
            },
            around,
            copies: (copies && flying).then_some(seed),
        })
    }
}
