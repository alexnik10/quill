//! What the screens read about the Newsfeed: whether it may be used and
//! whether a channel is hidden from the chat lists.
use crate::state::*;

impl Session {
    /// Whether this account may use the Newsfeed now: TDLib says it is
    /// available, and it is a Premium account when TDLib asks for one.
    pub fn newsfeed_available(&self) -> bool {
        self.newsfeed.availability.usable(self.my_is_premium())
    }

    /// Whether the channel is hidden from the chat lists: the value asked
    /// while a toggle is out, else what `updateSupergroup` said.
    pub fn chat_is_hidden_from_chat_lists(&self, chat_id: ChatId) -> bool {
        let asked = self
            .newsfeed
            .hidden_toggles
            .iter()
            .filter(|(_, (chat, _))| *chat == chat_id.0)
            .max_by_key(|(request, _)| request.0)
            .map(|(_, (_, is_hidden))| *is_hidden);
        asked.unwrap_or_else(|| {
            self.chat_supergroup(chat_id)
                .is_some_and(|id| self.groups.supergroup(id).is_hidden_from_chat_lists)
        })
    }
}
