//! TDLib updates and answers for forum topics, comment threads and Saved Messages.
mod parse;

use crate::ids::ChatId;
use crate::telegram::envelope::*;
pub(crate) use parse::parse_threads_payload;

/// Payloads for forum topics, comment threads and Saved Messages; wrapped as
/// [`EnvelopePayload::Threads`].
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadsPayload {
    /// `updateChatViewAsTopics` (schema 1.8.67, line 10591).
    UpdateChatViewAsTopics {
        chat_id: ChatId,
        view_as_topics: bool,
    },
    /// `updateSavedMessagesTopic` (schema 1.8.67, line 10616): a Saved
    /// Messages sublist appeared or changed.
    UpdateSavedMessagesTopic(Box<SavedMessagesTopic>),
    /// `updateSavedMessagesTopicCount` (schema line 10619).
    UpdateSavedMessagesTopicCount { topic_count: i32 },
    /// `updateSavedMessagesTags` (schema line 11015): the tags of all Saved
    /// Messages (`saved_messages_topic_id` 0) or of one sublist.
    UpdateSavedMessagesTags {
        saved_messages_topic_id: i64,
        tags: Vec<SavedMessagesTag>,
    },
    /// `savedMessagesTags` — the `getSavedMessagesTags` answer.
    SavedMessagesTags { tags: Vec<SavedMessagesTag> },
    /// `messageThreadInfo` — the answer to `getMessageThread`.
    MessageThreadInfo(Box<ParsedMessageThreadInfo>),
    /// `forumTopics` — one page of `getForumTopics`.
    ForumTopics {
        total_count: i32,
        topics: Vec<ForumTopic>,
        /// Where the next page starts; `None` when the answer names none.
        next: Option<TopicCursor>,
    },
    /// `forumTopicInfo` — `createForumTopic` answer: the chat and the new
    /// topic.
    ForumTopic {
        chat_id: i64,
        info: Option<Box<ForumTopicInfoUpdate>>,
    },
    /// Subsection tabs: `updateForumTopicInfo` (schema 1.8.67, line 10652).
    UpdateForumTopicInfo(ForumTopicInfoUpdate),
    /// Subsection tabs: `updateForumTopic` (schema 1.8.67, line 10665).
    UpdateForumTopic(ForumTopicUpdate),
    /// Subsection tabs: `forumTopic` — the `getForumTopic` answer.
    ForumTopicAnswer(ForumTopic),
    /// `updateDirectMessagesChatTopic` (schema line 11442): one
    /// conversation in a channel's direct messages, as its admins see it.
    UpdateDirectMessagesChatTopic(Box<DirectMessagesTopic>),
    /// `directMessagesChatTopic` — the `getDirectMessagesChatTopic` answer.
    DirectMessagesChatTopic(Box<DirectMessagesTopic>),
}
