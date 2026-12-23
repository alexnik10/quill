//! What a reaction chip under a message draws and when it plays.
//!
//! Telegram Desktop draws a standard reaction from the server's
//! `emojiReaction` stickers, not from the emoji font: the chip is the first
//! frame of `center_animation`, and that animation runs once when the
//! reaction is added (`history_view_reactions.cpp`,
//! `reaction_fly_animation.cpp`).
#![deny(clippy::indexing_slicing)]

use crate::ids::{ChatId, MessageId, RequestId};
use crate::state::{ReactionChoice, Session};
use crate::telegram::envelope::{ReactionType, StickerItem};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The stickers of one `emojiReaction` a chip uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReactionStickers {
    pub center: Option<StickerItem>,
    /// Drawn at half size where there is no `center` (tdesktop
    /// `fromSelectAnimation`).
    pub select: Option<StickerItem>,
}

/// Where one emoji's `getEmojiReaction` stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Lookup {
    Asked(RequestId),
    Known(Box<ReactionStickers>),
    Failed,
}

/// Plays remembered at most; past it the record starts over.
const MAX_PLAYS: usize = 256;

/// Set by the chip's first paint: the play is on screen. Until then it is
/// due, however often the row is built.
#[derive(Debug, Clone, Default)]
pub struct PlayMark(Arc<AtomicBool>);

impl PlayMark {
    pub fn drawn(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn was_drawn(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Debug)]
struct Play {
    /// Tells one add of a reaction from the next, so each plays from the
    /// start.
    generation: u32,
    mark: PlayMark,
}

/// One account's reaction stickers and the chips due to play.
#[derive(Debug, Default)]
pub struct ReactionArt {
    lookups: HashMap<String, Lookup>,
    plays: HashMap<(ChatId, MessageId, ReactionChoice), Play>,
    last_generation: u32,
}

impl ReactionArt {
    /// Whether `emoji` has to be asked for. An ask whose request is gone
    /// (`live` says so) is asked again.
    pub fn needs(&self, emoji: &str, live: impl Fn(RequestId) -> bool) -> bool {
        match self.lookups.get(emoji) {
            None => true,
            Some(Lookup::Asked(request)) => !live(*request),
            Some(Lookup::Known(_) | Lookup::Failed) => false,
        }
    }

    pub fn asked(&mut self, emoji: &str, request: RequestId) {
        self.lookups
            .insert(emoji.to_string(), Lookup::Asked(request));
    }

    pub fn answered(&mut self, request: Option<RequestId>, stickers: ReactionStickers) {
        self.finish(request, Lookup::Known(Box::new(stickers)));
    }

    pub fn failed(&mut self, request: Option<RequestId>) {
        self.finish(request, Lookup::Failed);
    }

    fn finish(&mut self, request: Option<RequestId>, outcome: Lookup) {
        let asked = self
            .lookups
            .values_mut()
            .find(|lookup| matches!(lookup, Lookup::Asked(id) if Some(*id) == request));
        if let Some(lookup) = asked {
            *lookup = outcome;
        }
    }

    pub fn stickers(&self, emoji: &str) -> Option<&ReactionStickers> {
        match self.lookups.get(emoji) {
            Some(Lookup::Known(stickers)) => Some(stickers),
            _ => None,
        }
    }

    /// `choice` was just added to the message: its chip plays once, when it
    /// is next drawn.
    pub fn added(&mut self, chat_id: ChatId, message_id: MessageId, choice: ReactionChoice) {
        if self.plays.len() >= MAX_PLAYS {
            self.plays.clear();
        }
        self.last_generation = self.last_generation.wrapping_add(1);
        self.plays.insert(
            (chat_id, message_id, choice),
            Play {
                generation: self.last_generation,
                mark: PlayMark::default(),
            },
        );
    }

    /// The play the chip is on, `None` when it rests. A play that was
    /// drawn goes on only while the player still holds its head
    /// (`head_known` says, by generation): one forgotten with its chat
    /// never starts over.
    pub fn play(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        choice: &ReactionChoice,
        head_known: impl Fn(u32) -> bool,
    ) -> Option<(u32, PlayMark)> {
        let play = self.plays.get(&(chat_id, message_id, choice.clone()))?;
        (!play.mark.was_drawn() || head_known(play.generation))
            .then(|| (play.generation, play.mark.clone()))
    }

    /// The chip is drawn still (reduced motion, say): its play is spent
    /// (tdesktop does not keep it for later).
    pub fn skip(&self, chat_id: ChatId, message_id: MessageId, choice: &ReactionChoice) {
        if let Some(play) = self.plays.get(&(chat_id, message_id, choice.clone())) {
            play.mark.drawn();
        }
    }

    /// The reaction list arrived: ask again for what failed without it
    /// (TDLib answers "Not Found" for every emoji while it could not load
    /// the list). Once per update, never in a loop.
    pub fn retry_failed(&mut self) {
        self.lookups
            .retain(|_, lookup| !matches!(lookup, Lookup::Failed));
    }
}

impl Session {
    /// The standard reactions under the shown messages whose stickers have
    /// to be asked for, each once.
    pub fn reaction_emoji_to_fetch(&self) -> Vec<String> {
        let mut wanted: Vec<&str> = self
            .shown_messages()
            .filter_map(|message| message.interaction_info.as_ref()?.reactions.as_ref())
            .flat_map(|reactions| &reactions.reactions)
            .filter_map(|reaction| match &reaction.reaction_type {
                ReactionType::Emoji { emoji } => Some(emoji.as_str()),
                _ => None,
            })
            .collect();
        wanted.sort_unstable();
        wanted.dedup();
        wanted
            .into_iter()
            .filter(|emoji| {
                self.stickers
                    .reaction_art
                    .needs(emoji, |request| self.requests.get(request).is_some())
            })
            .map(str::to_string)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAT: ChatId = ChatId(1);
    const MESSAGE: MessageId = MessageId(2);

    fn thumb() -> ReactionChoice {
        ReactionChoice::Emoji("👍".into())
    }

    #[test]
    fn a_play_waits_to_be_drawn_and_never_starts_over() {
        let mut art = ReactionArt::default();
        let play = |art: &ReactionArt, known| art.play(CHAT, MESSAGE, &thumb(), |_| known);
        assert!(play(&art, false).is_none());
        art.added(CHAT, MESSAGE, thumb());
        // Built but not drawn (off screen): still due.
        let (first, _) = play(&art, false).expect("due");
        let (again, mark) = play(&art, false).expect("still due");
        assert_eq!(first, again);
        mark.drawn();
        assert!(play(&art, true).is_some(), "playing");
        // Its head went with the chat, with no build in between.
        assert!(play(&art, false).is_none());
        // Adding it again plays it again, from a new head.
        art.added(CHAT, MESSAGE, thumb());
        let (second, _) = play(&art, false).expect("due");
        assert_ne!(second, first);
        art.skip(CHAT, MESSAGE, &thumb());
        assert!(play(&art, false).is_none());
    }

    #[test]
    fn lookups_match_their_request_and_a_lost_one_is_asked_again() {
        let mut art = ReactionArt::default();
        assert!(art.needs("👍", |_| true));
        art.asked("👍", RequestId(7));
        assert!(!art.needs("👍", |_| true));
        assert!(art.needs("👍", |_| false));
        art.answered(Some(RequestId(8)), ReactionStickers::default());
        assert!(art.stickers("👍").is_none());
        art.answered(Some(RequestId(7)), ReactionStickers::default());
        assert!(art.stickers("👍").is_some());
        art.asked("❤", RequestId(9));
        art.failed(Some(RequestId(9)));
        assert!(!art.needs("❤", |_| false));
        art.retry_failed();
        assert!(art.needs("❤", |_| false));
        assert!(!art.needs("👍", |_| false));
    }
}
