//! What a reaction chip under a message draws and when it plays.
//!
//! Telegram Desktop draws a standard reaction from the server's
//! `emojiReaction` stickers, not from the emoji font: the chip is the first
//! frame of `center_animation`, and that animation runs once when the
//! reaction is added (`history_view_reactions.cpp`,
//! `reaction_fly_animation.cpp`).
#![deny(clippy::indexing_slicing)]

use crate::clock::Instant;
use crate::ids::{ChatId, FileId, MessageId, RequestId};
use crate::power_saving;
use crate::state::{ReactionChoice, Session};
use crate::telegram::envelope::{
    ParsedMessage, ReactionType, StickerItem, StoryAvailableReactionKind,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// The stickers of one `emojiReaction` a chip uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReactionStickers {
    pub center: Option<StickerItem>,
    /// Played once as a reaction strip or selector shows the reaction
    /// (`appear_animation`).
    pub appear: Option<StickerItem>,
    /// Drawn at half size where there is no `center` (tdesktop
    /// `fromSelectAnimation`).
    pub select: Option<StickerItem>,
    /// The effect that bursts around the chip when the reaction is added.
    pub around: Option<StickerItem>,
}

/// Where one emoji's `getEmojiReaction` stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Lookup {
    Asked(RequestId),
    Known(Box<ReactionStickers>),
    Failed,
}

/// Where `getCustomEmojiReactionAnimations` stands: the effects custom
/// emoji reactions burst with.
#[derive(Debug, Default)]
enum Generic {
    #[default]
    Unasked,
    Asked(RequestId),
    Known(Vec<StickerItem>),
    Failed,
}

/// Plays remembered at most; past it the record starts over.
const MAX_PLAYS: usize = 256;

/// The longest a play can last. One drawn longer ago than this is over,
/// whatever became of its clips.
const PLAY_LIMIT: Duration = Duration::from_secs(10);

/// What was decided when a play was first painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayStart {
    pub at: Instant,
    /// The effect around the chip, when it is part of the play: the file
    /// that was there then (tdesktop `ReactionFlyAnimation` resolves it
    /// once, at the add).
    pub effect: Option<i32>,
    /// Whether small copies fly out with it (a custom emoji).
    pub copies: bool,
}

impl PlayStart {
    /// How long ago the play was first painted.
    pub fn age(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.at)
    }
}

#[derive(Debug, Default)]
struct Seen {
    start: OnceLock<PlayStart>,
    over: AtomicBool,
    effects_ended: AtomicBool,
}

/// Where a play stands, shared with the chip that draws it. Until painted
/// it is due, however often the row is built.
#[derive(Debug, Clone, Default)]
pub struct PlayMark(Arc<Seen>);

impl PlayMark {
    /// The chip painted it; only the first time counts.
    pub fn drawn(&self, at: Instant, effect: Option<i32>, copies: bool) {
        self.0
            .start
            .get_or_init(|| PlayStart { at, effect, copies });
    }

    pub fn started(&self) -> Option<PlayStart> {
        self.0.start.get().copied()
    }

    /// Over for good: no later build plays any part of it.
    pub fn finish(&self) {
        self.0.over.store(true, Ordering::Relaxed);
    }

    /// What bursts out of the chip is gone for good: Quill lost focus, and
    /// no ticks come to move it.
    pub fn end_effects(&self) {
        self.0.effects_ended.store(true, Ordering::Relaxed);
    }

    pub fn effects_ended(&self) -> bool {
        self.0.effects_ended.load(Ordering::Relaxed)
    }

    /// Painted longer ago than a play can last, whatever its clips say.
    pub fn expired(&self, now: Instant) -> bool {
        self.started()
            .is_some_and(|start| now.saturating_duration_since(start.at) > PLAY_LIMIT)
    }

    fn is_over(&self, now: Instant) -> bool {
        if self.expired(now) {
            self.finish();
        }
        self.0.over.load(Ordering::Relaxed)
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
    /// `None` is the Star reaction, which is no [`ReactionChoice`].
    plays: HashMap<(ChatId, MessageId, Option<ReactionChoice>), Play>,
    last_generation: u32,
    generic: Generic,
    star_effects: Vec<StickerItem>,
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

    pub fn needs_generic(&self, live: impl Fn(RequestId) -> bool) -> bool {
        match &self.generic {
            Generic::Unasked => true,
            Generic::Asked(request) => !live(*request),
            Generic::Known(_) | Generic::Failed => false,
        }
    }

    pub fn asked_generic(&mut self, request: RequestId) {
        self.generic = Generic::Asked(request);
    }

    /// The answer to `request`, `None` for a refusal.
    pub fn generic_answered(
        &mut self,
        request: Option<RequestId>,
        found: Option<Vec<StickerItem>>,
    ) {
        if matches!(self.generic, Generic::Asked(id) if Some(id) == request) {
            self.generic = found.map_or(Generic::Failed, Generic::Known);
        }
    }

    /// The Star's own burst effects, in their own colors (Telegram Desktop
    /// bundles three; TDLib sends none, so only a demo sets them).
    pub fn set_star_effects(&mut self, effects: Vec<StickerItem>) {
        self.star_effects = effects;
    }

    pub fn star_effects(&self) -> &[StickerItem] {
        &self.star_effects
    }

    /// The effects a custom emoji reaction may burst with.
    pub fn generic(&self) -> &[StickerItem] {
        match &self.generic {
            Generic::Known(found) => found,
            Generic::Unasked | Generic::Asked(_) | Generic::Failed => &[],
        }
    }

    /// `choice` was just added to the message: its chip plays once, when it
    /// is next drawn.
    pub fn added(&mut self, chat_id: ChatId, message_id: MessageId, choice: ReactionChoice) {
        self.added_key(chat_id, message_id, Some(choice));
    }

    /// Stars were just sent: the Star chip bursts once. Every send does.
    pub fn added_star(&mut self, chat_id: ChatId, message_id: MessageId) {
        self.added_key(chat_id, message_id, None);
    }

    fn added_key(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        choice: Option<ReactionChoice>,
    ) {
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

    /// `choice` sits unseen on a message that just arrived: its chip plays
    /// once, however often the message is loaded again.
    pub fn unread(&mut self, chat_id: ChatId, message_id: MessageId, choice: ReactionChoice) {
        if !self
            .plays
            .contains_key(&(chat_id, message_id, Some(choice.clone())))
        {
            self.added(chat_id, message_id, choice);
        }
    }

    /// The play the chip is on, `None` when it rests. A play that was
    /// drawn goes on only while it is not over and the player still holds
    /// its head (`head_known` says, by generation): it never starts over.
    pub fn play(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        choice: &ReactionChoice,
        now: Instant,
        head_known: impl Fn(u32) -> bool,
    ) -> Option<(u32, PlayMark)> {
        self.play_key(chat_id, message_id, Some(choice.clone()), now, head_known)
    }

    /// Whether the Star chip still has a play to draw, so a row without
    /// one does no work for it.
    pub fn star_play_open(&self, chat_id: ChatId, message_id: MessageId, now: Instant) -> bool {
        self.plays
            .get(&(chat_id, message_id, None))
            .is_some_and(|play| !play.mark.is_over(now))
    }

    /// [`Self::play`] for the Star chip.
    pub fn play_star(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        now: Instant,
        head_known: impl Fn(u32) -> bool,
    ) -> Option<(u32, PlayMark)> {
        self.play_key(chat_id, message_id, None, now, head_known)
    }

    fn play_key(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        choice: Option<ReactionChoice>,
        now: Instant,
        head_known: impl Fn(u32) -> bool,
    ) -> Option<(u32, PlayMark)> {
        let play = self.plays.get(&(chat_id, message_id, choice))?;
        if play.mark.is_over(now) {
            return None;
        }
        (play.mark.started().is_none() || head_known(play.generation))
            .then(|| (play.generation, play.mark.clone()))
    }

    /// The chip is drawn still (reduced motion, say): its play is spent
    /// (tdesktop does not keep it for later).
    pub fn skip(&self, chat_id: ChatId, message_id: MessageId, choice: &ReactionChoice) {
        self.skip_key(chat_id, message_id, Some(choice.clone()));
    }

    /// [`Self::skip`] for the Star chip.
    pub fn skip_star(&self, chat_id: ChatId, message_id: MessageId) {
        self.skip_key(chat_id, message_id, None);
    }

    fn skip_key(&self, chat_id: ChatId, message_id: MessageId, choice: Option<ReactionChoice>) {
        if let Some(play) = self.plays.get(&(chat_id, message_id, choice)) {
            play.mark.finish();
        }
    }

    /// Forget the failed `getEmojiReaction`s, so each is asked once more.
    pub fn retry_failed_lookups(&mut self) {
        self.lookups
            .retain(|_, lookup| !matches!(lookup, Lookup::Failed));
    }

    /// The reaction list arrived: ask again for what failed without it
    /// (TDLib answers "Not Found" for every emoji while it could not load
    /// the list). Once per update, never in a loop.
    pub fn retry_failed(&mut self) {
        self.retry_failed_lookups();
        if matches!(self.generic, Generic::Failed) {
            self.generic = Generic::Unasked;
        }
    }
}

impl Session {
    /// A message came with reactions nobody has seen, from before Quill
    /// started included (tdesktop `Element::animateUnreadReactions`).
    pub(crate) fn note_unread_reactions(&mut self, message: &ParsedMessage) {
        for reaction_type in &message.extras.unread_reactions {
            if let Some(choice) = ReactionChoice::from_type(reaction_type) {
                self.stickers
                    .reaction_art
                    .unread(message.chat_id, message.id, choice);
            }
        }
    }

    /// A shown message has a Star reaction, or its chat takes them, so a
    /// send may burst: the first Star on a message does too.
    fn shows_star_reactions(&self) -> bool {
        self.shown_messages().any(|message| {
            message.paid_reaction().is_some() || self.paid_reactions_enabled(message.chat_id)
        })
    }

    /// Whether the generic effects have to be asked for: a custom emoji
    /// reaction or a Star chip is on screen.
    pub fn reaction_generic_needed(&self) -> bool {
        self.stickers
            .reaction_art
            .needs_generic(|request| self.requests.get(request).is_some())
            && (self.shows_star_reactions()
                || self
                    .shown_messages()
                    .filter_map(|message| message.interaction_info.as_ref()?.reactions.as_ref())
                    .flat_map(|reactions| &reactions.reactions)
                    .any(|reaction| {
                        matches!(reaction.reaction_type, ReactionType::CustomEmoji { .. })
                    }))
    }

    /// The effects a custom emoji reaction on screen would burst with that
    /// are not here yet, so that its first add has one: its own emoji's,
    /// and the first generic one (tdesktop loads it as the list arrives).
    /// Nothing while effects or animated emoji are off.
    pub fn reaction_effects_to_fetch(&self) -> Vec<FileId> {
        if power_saving::on(power_saving::Flag::ChatEffects)
            || power_saving::on(power_saving::Flag::EmojiChat)
            || self.settings.media_prefs.data_saver
        {
            return Vec::new();
        }
        let art = &self.stickers.reaction_art;
        let stars = self.shows_star_reactions();
        let mut wanted: Vec<FileId> = self
            .shown_messages()
            .filter_map(|message| message.interaction_info.as_ref()?.reactions.as_ref())
            .flat_map(|reactions| &reactions.reactions)
            .filter_map(|reaction| match &reaction.reaction_type {
                ReactionType::CustomEmoji { custom_emoji_id } => Some(*custom_emoji_id),
                _ => None,
            })
            .flat_map(|id| {
                let own = self
                    .stickers
                    .emoji
                    .custom_emoji_stickers
                    .lookup(id)
                    .and_then(|item| art.stickers(&item.emoji))
                    .and_then(|stickers| stickers.around.as_ref());
                own.into_iter().chain(art.generic().first())
            })
            // The bursts a Star chip picks from.
            .chain(art.generic().iter().filter(|_| stars))
            // The story viewer's heart, asked for as a story opens.
            .chain(art.stickers("\u{2764}").and_then(|s| s.around.as_ref()))
            .map(|item| item.file_id)
            .filter(|file| self.should_download(*file))
            .collect();
        wanted.sort_unstable_by_key(|file| file.0);
        wanted.dedup();
        wanted
    }

    /// Whether `emoji`'s stickers have to be asked for: never asked, or the
    /// ask is gone without an answer.
    pub fn reaction_stickers_needed(&self, emoji: &str) -> bool {
        self.stickers
            .reaction_art
            .needs(emoji, |request| self.requests.get(request).is_some())
    }

    /// The standard reactions under the shown messages whose stickers have
    /// to be asked for, each once.
    pub fn reaction_emoji_to_fetch(&self) -> Vec<String> {
        // And the reactions an open strip or button offers.
        let offered = self
            .stickers
            .message_reaction_options
            .ready_options()
            .flat_map(|options| {
                options
                    .top
                    .iter()
                    .chain(&options.recent)
                    .chain(&options.popular)
            })
            .filter_map(|choice| match choice {
                ReactionChoice::Emoji(emoji) => Some(emoji.as_str()),
                ReactionChoice::CustomEmoji(_) => None,
            });
        let mut wanted: Vec<&str> = self
            .shown_messages()
            .filter_map(|message| message.interaction_info.as_ref()?.reactions.as_ref())
            .flat_map(|reactions| &reactions.reactions)
            .filter_map(|reaction| match &reaction.reaction_type {
                ReactionType::Emoji { emoji } => Some(emoji.as_str()),
                // Its own emoji's effect, where that is a reaction too.
                ReactionType::CustomEmoji { custom_emoji_id } => self
                    .stickers
                    .emoji
                    .custom_emoji_stickers
                    .lookup(*custom_emoji_id)
                    .map(|item| item.emoji.as_str())
                    .filter(|emoji| self.stickers.active_reactions.iter().any(|a| a == emoji)),
                _ => None,
            })
            // The story viewer's picker, once it was opened.
            .chain(
                self.stories
                    .available_reactions
                    .items()
                    .iter()
                    .filter_map(|reaction| match &reaction.kind {
                        StoryAvailableReactionKind::Emoji(emoji) => Some(emoji.as_str()),
                        _ => None,
                    }),
            )
            .chain(offered)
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
        let start = Instant::now();
        let play = |art: &ReactionArt, at, known| art.play(CHAT, MESSAGE, &thumb(), at, |_| known);
        assert!(play(&art, start, false).is_none());
        art.added(CHAT, MESSAGE, thumb());
        // Built but not drawn (off screen): still due.
        let (first, _) = play(&art, start, false).expect("due");
        let (again, mark) = play(&art, start, false).expect("still due");
        assert_eq!(first, again);
        // What was decided at the first paint stays.
        mark.drawn(start, None, false);
        mark.drawn(start + PLAY_LIMIT, Some(1), true);
        assert_eq!(mark.started().map(|s| s.effect), Some(None));
        assert!(play(&art, start, true).is_some(), "playing");
        // Its head went with the chat, with no build in between.
        assert!(play(&art, start, false).is_none());
        // Adding it again plays it again, from a new head; long after, it
        // is over even if a head is still there.
        art.added(CHAT, MESSAGE, thumb());
        let (second, mark) = play(&art, start, false).expect("due");
        assert_ne!(second, first);
        mark.drawn(start, Some(1), false);
        let later = start + PLAY_LIMIT + Duration::from_millis(1);
        assert!(play(&art, later, true).is_none());
        assert!(play(&art, start, true).is_none(), "for good");
        art.added(CHAT, MESSAGE, thumb());
        art.skip(CHAT, MESSAGE, &thumb());
        assert!(play(&art, start, false).is_none());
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
