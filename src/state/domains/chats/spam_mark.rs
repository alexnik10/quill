//! The automatic spam mark (TDLib 1.8.72 `chat.is_marked_as_spam`): when the
//! open chat shows tdesktop's spam bar, and whether its "Not spam" is out.
use crate::ids::ChatId;
use crate::state::Session;
use crate::telegram::envelope::{ChatActionBar, ChatKind};

impl Session {
    /// The chat shows the auto-spam bar instead of its action bar, in
    /// tdesktop's order (`ContactStatus::PeerState`): only a private chat
    /// with a user who is not blocked and not a contact, and not over a
    /// bot-invite or join-request bar, which come first there.
    pub fn shows_auto_spam_bar(&self, chat_id: ChatId) -> bool {
        let Some(chat) = self.chats.get(&chat_id.0) else {
            return false;
        };
        if !chat.is_marked_as_spam || chat.blocked {
            return false;
        }
        let user_id = match chat.kind {
            ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => user_id,
            _ => return false,
        };
        if self.user(user_id.0).is_some_and(|user| user.is_contact) {
            return false;
        }
        !matches!(
            self.chat_action_bar(chat_id),
            Some(ChatActionBar::BotInvite { .. } | ChatActionBar::JoinRequest { .. })
        )
    }

    /// A `markChatAsNotSpam` for the chat is out.
    pub fn not_spam_asked(&self, chat_id: ChatId) -> bool {
        self.chats_state.not_spam_asks.any(|chat| *chat == chat_id)
    }
}
