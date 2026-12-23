//! Asks for what waiting reaction notifications name
//! (`state::session_reaction_notices`).
use super::*;
use crate::clock::Instant;
use crate::ids::{ChatId, MessageId};
use crate::state::{MessagesPurpose, NoticeStage, RequestPurpose};
use crate::telegram::envelope::ReactionType;

impl<S: JsonSender> ConnectDriver<S> {
    /// After each envelope: send what a notice still needs, and show the
    /// ones that have it all.
    pub(super) fn pump_reaction_notices(&mut self) -> Result<(), ConnectSendError> {
        if self.session.settings.reaction_notices.waiting.is_empty() || !self.chats_path_active() {
            return Ok(());
        }
        let asks: Vec<(ChatId, MessageId)> = self
            .session
            .settings
            .reaction_notices
            .waiting
            .iter()
            .filter(|notice| notice.stage == NoticeStage::NeedsMessage)
            .map(|notice| (notice.chat_id, notice.message_id))
            .collect();
        for (chat_id, message_id) in asks {
            let extra = self.session.request(
                RequestPurpose::Messages(MessagesPurpose::GetReactedMessage),
                Some(chat_id),
            );
            for notice in &mut self.session.settings.reaction_notices.waiting {
                if notice.chat_id == chat_id && notice.message_id == message_id {
                    notice.stage = NoticeStage::FetchingMessage(extra);
                }
            }
            let json = crate::telegram::requests::get_message(extra, chat_id, message_id);
            if self.sender.send_json(&json).is_err() {
                self.session.requests.take(extra);
                self.session.accept_reacted_message(extra, None);
            }
        }
        let emoji: Vec<i64> = self
            .session
            .settings
            .reaction_notices
            .waiting
            .iter()
            .filter_map(|notice| match notice.reaction.reaction_type {
                ReactionType::CustomEmoji { custom_emoji_id } => Some(custom_emoji_id),
                _ => None,
            })
            .filter(|id| self.session.custom_emoji_needs_resolving(*id))
            .collect();
        // Beside whatever other lookup is out: one whose answer is lost
        // must not hold a notification back.
        let sent = if emoji.is_empty() || self.custom_emoji_hold.is_some() {
            Ok(())
        } else {
            self.send_custom_emoji_lookup(&emoji).map(|_| ())
        };
        self.session.settle_reaction_notices(Instant::now());
        sent
    }

    /// The poll loop's turn: a notice that waited long enough for its
    /// emoji shows without it.
    pub(super) fn reaction_notice_tick(&mut self, now: Instant) -> bool {
        self.session.settle_reaction_notices(now)
    }
}
