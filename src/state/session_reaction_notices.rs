//! Reaction notifications: one per message an hour (Telegram Desktop
//! `kReactionNotificationEach`), naming what was reacted to. A notification
//! waits for what it names: the message, when it is not loaded, and a custom
//! emoji's plain character, which Telegram Desktop writes in its place. A
//! reaction taken back meanwhile is not announced, and an emoji that does
//! not arrive is left out.
use super::*;
use crate::clock::Instant;
use crate::lang::{keys, tr};
use crate::notify::reacted::{ReactedTo, reacted_to, reaction_phrase};
use crate::telegram::envelope::{ReactionType, UnreadReaction, effective_content};
use std::collections::HashMap;
use std::time::Duration;

const ONCE_EACH: Duration = Duration::from_secs(60 * 60);
/// How long a notice waits for its custom emoji.
const EMOJI_WAIT: Duration = Duration::from_secs(10);

/// What a waiting reaction notification still needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeStage {
    /// The message is not loaded and was not asked for yet.
    NeedsMessage,
    /// `getMessage` is out.
    FetchingMessage(RequestId),
    /// What was reacted to is known; a custom emoji may still be on its
    /// way, and is waited for till `until`.
    NeedsEmoji { what: ReactedTo, until: Instant },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionNotice {
    pub chat_id: ChatId,
    pub message_id: MessageId,
    pub reaction: UnreadReaction,
    pub stage: NoticeStage,
}

#[derive(Debug, Clone, Default)]
pub struct ReactionNotices {
    pub waiting: Vec<ReactionNotice>,
    /// When each message's notification was last shown.
    told: HashMap<(i64, i64), Instant>,
}

impl ReactionNotices {
    pub(crate) fn clear_chat(&mut self, chat_id: ChatId) {
        self.waiting.retain(|notice| notice.chat_id != chat_id);
    }

    /// A notification of `message_id` was dropped before it was shown.
    pub(crate) fn not_shown(&mut self, chat_id: ChatId, message_id: MessageId) {
        self.told.remove(&(chat_id.0, message_id.0));
    }

    /// The next time a notice stops waiting for its emoji.
    pub(crate) fn next_due(&self) -> Option<Instant> {
        self.waiting
            .iter()
            .filter_map(|notice| match notice.stage {
                NoticeStage::NeedsEmoji { until, .. } => Some(until),
                _ => None,
            })
            .min()
    }
}

impl Session {
    /// Who a reaction is from, and whether that is one of our contacts.
    fn reactor(&self, reaction: &UnreadReaction) -> (Option<String>, bool) {
        match reaction.sender {
            Some(MessageSender::User { user_id }) => match self.user(user_id) {
                Some(user) => (Some(user.display_name()), user.is_contact),
                None => (None, false),
            },
            Some(MessageSender::Chat { .. }) | None => (None, false),
        }
    }

    /// The notification of `reaction` as things stand now: `None` when the
    /// settings or what is on screen rule it out.
    fn reaction_notification(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        reaction: &UnreadReaction,
        phrase: &str,
    ) -> Option<notify::OsNotification> {
        // tdesktop drops reaction toasts that may not name anyone.
        if !self.settings.desktop_notifications || !self.settings.notify_view.shows_name() {
            return None;
        }
        let settings = self.settings.reaction_notification_settings.as_ref()?;
        let chat = self.chats.get(&chat_id.0)?;
        let (sender_name, sender_is_contact) = self.reactor(reaction);
        // In a private chat the title already names who reacted.
        let private = matches!(
            reaction.sender,
            Some(MessageSender::User { user_id }) if user_id == chat_id.0
        );
        notify::decide_reaction_notify(&notify::ReactionNotifyInput {
            chat_id,
            message_id,
            chat_title: &chat.title,
            source: settings.message_reaction_source,
            sender_name: sender_name.as_deref().filter(|_| !private),
            sender_is_contact,
            phrase,
            show_preview: settings.show_preview,
            chat_muted: self.effective_muted(chat),
            app_active: self.app_active,
            // view-in-place: as for messages.
            open_chat: self.open_chat_id(),
            shown_in_active_window: self.active_window_chats.contains(&chat_id),
        })
    }

    /// A new unread reaction on one of our messages at `now`.
    pub(crate) fn queue_reaction_notification(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        reaction: &UnreadReaction,
        now: Instant,
    ) {
        if self
            .reaction_notification(chat_id, message_id, reaction, "")
            .is_none()
        {
            return;
        }
        let notices = &mut self.settings.reaction_notices;
        notices
            .told
            .retain(|_, at| now.saturating_duration_since(*at) < ONCE_EACH);
        if notices.told.contains_key(&(chat_id.0, message_id.0)) {
            return;
        }
        match notices
            .waiting
            .iter_mut()
            .find(|notice| notice.chat_id == chat_id && notice.message_id == message_id)
        {
            Some(waiting) => waiting.reaction = reaction.clone(),
            None => notices.waiting.push(ReactionNotice {
                chat_id,
                message_id,
                reaction: reaction.clone(),
                stage: NoticeStage::NeedsMessage,
            }),
        }
        self.settle_reaction_notices(now);
    }

    /// The message's unread reactions are now `unread`: a waiting notice
    /// whose sender has none left is dropped, else it names what they have
    /// now (Telegram Desktop `lookupUnreadReaction` as it shows one).
    pub(crate) fn keep_unread_reaction_notices(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        unread: &[UnreadReaction],
    ) {
        self.settings.reaction_notices.waiting.retain_mut(|notice| {
            if notice.chat_id != chat_id || notice.message_id != message_id {
                return true;
            }
            let theirs = unread
                .iter()
                .rev()
                .find(|held| held.sender == notice.reaction.sender);
            if let Some(held) = theirs {
                notice.reaction = held.clone();
            }
            theirs.is_some()
        });
    }

    /// The text of the loaded message a notice is about.
    fn loaded_reacted_to(&self, chat_id: ChatId, message_id: MessageId) -> Option<ReactedTo> {
        let message = self.loaded_message(chat_id, message_id)?;
        Some(reacted_to(effective_content(
            &message.content,
            message.ephemeral.as_ref(),
        )))
    }

    /// The character to write for `reaction`; `None` while a custom emoji
    /// is still being looked up, `Some("")` when TDLib does not know it.
    fn reaction_character(&self, reaction: &ReactionType) -> Option<String> {
        match reaction {
            ReactionType::CustomEmoji { custom_emoji_id } => {
                let emoji = &self.stickers.emoji;
                if let Some(sticker) = emoji.custom_emoji_stickers.lookup(*custom_emoji_id) {
                    return Some(sticker.emoji.clone());
                }
                // Its own lookup only: not yet sent, or still out.
                let waiting = !emoji.custom_lookups.attempted(*custom_emoji_id)
                    || emoji.custom_lookups.asking(*custom_emoji_id);
                (!waiting).then(String::new)
            }
            ReactionType::Paid => Some("\u{2b50}".to_owned()),
            other => Some(other.emoji_text().unwrap_or_default().to_owned()),
        }
    }

    /// Queue every waiting notice that has, at `now`, all it will get.
    /// Returns whether one was queued.
    pub(crate) fn settle_reaction_notices(&mut self, now: Instant) -> bool {
        let mut queued = false;
        for mut notice in std::mem::take(&mut self.settings.reaction_notices.waiting) {
            if notice.stage == NoticeStage::NeedsMessage
                && let Some(what) = self.loaded_reacted_to(notice.chat_id, notice.message_id)
            {
                notice.stage = NoticeStage::NeedsEmoji {
                    what,
                    until: now + EMOJI_WAIT,
                };
            }
            let NoticeStage::NeedsEmoji { what, until } = &notice.stage else {
                self.settings.reaction_notices.waiting.push(notice);
                continue;
            };
            let emoji = match self.reaction_character(&notice.reaction.reaction_type) {
                Some(emoji) => emoji,
                None if now >= *until => String::new(),
                None => {
                    self.settings.reaction_notices.waiting.push(notice);
                    continue;
                }
            };
            let what = if self.settings.notify_view.shows_text() {
                what.clone()
            } else {
                ReactedTo::Message
            };
            // With no character to write, the sentence still names what
            // was reacted to.
            let emoji = if emoji.is_empty() {
                tr(keys::Q_PREFS_REACTION_WITHOUT_EMOJI)
            } else {
                emoji.as_str()
            };
            let phrase = reaction_phrase(emoji, &what);
            let Some(notification) = self.reaction_notification(
                notice.chat_id,
                notice.message_id,
                &notice.reaction,
                &phrase,
            ) else {
                continue;
            };
            // The reaction sound follows `reactionNotificationSettings`:
            // 0 = silent, anything else the default tone.
            let sound = (self.settings.inapp_sounds_enabled
                && !self.app_active
                && self
                    .settings
                    .reaction_notification_settings
                    .as_ref()
                    .is_some_and(|settings| settings.sound_id != 0))
            .then_some(notify::NotificationSoundKind::Default);
            self.settings
                .reaction_notices
                .told
                .insert((notice.chat_id.0, notice.message_id.0), now);
            self.queue_notification_with_sound(notification, sound, None);
            queued = true;
        }
        queued
    }

    /// The `getMessage` a notice waited for answered, or failed (`None`:
    /// the notification says "your message").
    pub(crate) fn accept_reacted_message(
        &mut self,
        request: RequestId,
        message: Option<&ParsedMessage>,
    ) {
        let what = message.map_or(ReactedTo::Message, |message| {
            reacted_to(effective_content(
                &message.content,
                message.ephemeral.as_ref(),
            ))
        });
        let now = Instant::now();
        for notice in &mut self.settings.reaction_notices.waiting {
            if notice.stage == NoticeStage::FetchingMessage(request) {
                notice.stage = NoticeStage::NeedsEmoji {
                    what: what.clone(),
                    until: now + EMOJI_WAIT,
                };
            }
        }
        self.settle_reaction_notices(now);
    }
}
