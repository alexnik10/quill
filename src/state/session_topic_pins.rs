//! The pinned messages a view shows: the open forum (or bot chat) topic's
//! own, else the chat's. Telegram Desktop's pinned bar follows the thread it
//! is over (`HistoryView::PinnedTracker`, keyed by `topicRootId`).
use super::*;
use crate::ids::TopicId;

impl Session {
    /// The topic whose pins `chat_id` shows in the view in place;
    /// `TopicId::None` for the chat's own list.
    pub fn pinned_topic(&self, chat_id: ChatId) -> TopicId {
        match self.open_topic_scope(chat_id) {
            topic @ TopicId::Forum { .. } => topic,
            _ => TopicId::None,
        }
    }

    /// The held pinned list `chat_id` shows.
    pub fn pinned_fetch(
        &self,
        chat_id: ChatId,
    ) -> Option<&crate::state::fetch::Fetch<PinnedMessagesData>> {
        self.messages
            .pinned_messages
            .get(&(chat_id.0, self.pinned_topic(chat_id)))
    }

    /// The loaded rows of the view `chat_id` shows its pins in: the topic's,
    /// else the chat history's.
    pub(crate) fn pinned_rows(&self, chat_id: ChatId) -> Option<&HistoryMessages> {
        match self.pinned_topic(chat_id) {
            TopicId::Forum { forum_topic_id } => self
                .threads
                .topic_histories
                .get(&(chat_id.0, i32::try_from(forum_topic_id).ok()?))
                .map(|history| &history.messages),
            _ => self
                .histories
                .get(&chat_id.0)
                .map(|history| &history.messages),
        }
    }
}
