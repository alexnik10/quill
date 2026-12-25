//! Composer drafts keyed by chat and topic (Telegram Desktop's
//! `Data::DraftKey`): the chat itself, a forum topic, or a reply thread.
use super::*;
use crate::composer::DraftTopic;

/// How long after Quill's own save a draft reported for the slot is still
/// that save coming back, in `draftMessage.date` seconds, ends included
/// (tdesktop `kSkipCloudDraftsFor`): TDLib stamps the save with whole
/// seconds, sends it to the server a second later, and the server stamps
/// its copy after the round trip, so the copy can be dated two or more
/// seconds after the save.
const OWN_DRAFT_ECHO_SECONDS: i64 = 5;

impl Session {
    /// The conversation the view in place shows inside `chat_id`: a comment
    /// thread, a forum topic, a channel's direct-messages conversation, a
    /// Saved Messages sublist, or the chat itself. Two of them in one chat
    /// show different messages, so what a view opened for one (a selection,
    /// an AI rewrite) is keyed by this, not by the chat.
    pub fn open_conversation(&self, chat_id: ChatId) -> crate::ids::ConversationKey {
        crate::ids::ConversationKey {
            account: self.account.clone(),
            chat_id,
            topic: self.open_topic_id(chat_id),
        }
    }

    /// The topic half of [`Session::open_conversation`].
    pub fn open_topic_id(&self, chat_id: ChatId) -> crate::ids::TopicId {
        use crate::ids::TopicId;
        // A thread opened inside a forum topic shows its replies only, so
        // it is a conversation of its own, unlike its draft slot.
        if let Some(thread) = self.thread_for_chat(chat_id) {
            return TopicId::Thread {
                message_thread_id: thread.thread_id,
            };
        }
        if let Some(topic) = self.open_direct_topic(chat_id) {
            return TopicId::DirectMessages {
                direct_messages_chat_topic_id: topic,
            };
        }
        if self.open_chat_id() != Some(chat_id) {
            return TopicId::None;
        }
        if let Some(topic) = self.open_forum_topic() {
            return TopicId::forum(topic);
        }
        match self.threads.saved.sublist.as_ref() {
            Some(sublist) if self.is_saved_messages(chat_id) => TopicId::SavedMessages {
                saved_messages_topic_id: sublist.topic_id,
            },
            _ => TopicId::None,
        }
    }

    /// The draft slot the composer of `chat_id` writes to right now: the
    /// open reply thread (`messageTopicThread`; inside a forum the thread
    /// stays in its topic, as sends do), else the open forum topic, else
    /// the chat (tdesktop `ChatWidget::resolvedTopicRootId`).
    pub fn open_draft_topic(&self, chat_id: ChatId) -> DraftTopic {
        if let Some(thread) = self.thread_for_chat(chat_id) {
            return match thread.forum_topic_id {
                Some(topic) => DraftTopic::Forum(topic),
                None => DraftTopic::Thread(thread.thread_id),
            };
        }
        if let Some(topic) = self.open_direct_topic(chat_id) {
            return DraftTopic::DirectMessages(topic);
        }
        match self.open_forum_topic() {
            Some(topic) if self.open_chat_id() == Some(chat_id) => DraftTopic::Forum(topic),
            _ => DraftTopic::Chat,
        }
    }

    /// Whether drafts are kept for `topic` of `chat_id`. Telegram Desktop
    /// saves a cloud draft wherever the compose field is shown
    /// (`ApiWrap::saveCurrentDraftToCloud` runs for the active thread,
    /// whatever the peer), and TDLib refuses `setChatDraftMessage` where
    /// the user cannot write (`can_send_message`), so the gate is
    /// [`ChatSummary::can_post`]: users, bots, groups, channels the user
    /// posts in, and secret chats once ready (TDLib keeps those drafts
    /// locally). A chat split into topics drafts per topic only; a plain
    /// chat has no topic drafts.
    pub fn accepts_composer_draft(&self, chat_id: ChatId, topic: DraftTopic) -> bool {
        let Some(chat) = self.chats.get(&chat_id.0) else {
            return false;
        };
        if !chat.can_post() {
            return false;
        }
        // Admins of a channel's direct messages write in one conversation
        // at a time; TDLib wants its topic on every draft.
        if self.is_direct_messages_admin(chat_id) {
            return matches!(topic, DraftTopic::DirectMessages(_));
        }
        let has_topics = self.chat_has_topics(chat_id);
        match topic {
            // A forum read as one list ("View as Messages") has one field
            // for the chat (tdesktop keeps that history's draft).
            DraftTopic::Chat => !has_topics || !self.chat_views_as_topics(chat_id),
            DraftTopic::DirectMessages(_) => false,
            DraftTopic::Forum(_) => has_topics,
            DraftTopic::Thread(thread_id) => !has_topics && thread_id != 0,
        }
    }

    /// The stored draft of `topic` in `chat_id`, if any.
    pub fn draft_for(&self, chat_id: ChatId, topic: DraftTopic) -> Option<&ChatDraft> {
        match topic {
            DraftTopic::Chat => self.chats.get(&chat_id.0)?.draft.as_ref(),
            DraftTopic::Forum(topic_id) => self
                .threads
                .forum_topics
                .get(&chat_id.0)?
                .iter()
                .find(|topic| topic.forum_topic_id == topic_id)?
                .draft
                .as_ref(),
            DraftTopic::Thread(thread_id) => self
                .threads
                .thread
                .as_ref()
                .filter(|thread| thread.chat_id == chat_id && thread.thread_id == thread_id)?
                .draft
                .as_ref(),
            DraftTopic::DirectMessages(topic_id) => {
                self.threads.direct.get(chat_id.0, topic_id)?.draft.as_ref()
            }
        }
    }

    /// Composer text changed since the last persisted draft: remote
    /// updates for this slot must not replace it (schema comment on
    /// `updateChatDraftMessage`).
    pub fn mark_draft_dirty(&mut self, chat_id: ChatId, topic: DraftTopic) {
        self.messages.draft_dirty.insert(topic.key(chat_id.0));
    }

    /// The composer left the slot with its text unsaved (the save failed
    /// for good, or was dropped): remote drafts may replace it again.
    pub fn clear_draft_dirty(&mut self, chat_id: ChatId, topic: DraftTopic) {
        self.messages.draft_dirty.remove(&topic.key(chat_id.0));
    }

    pub fn draft_is_dirty(&self, chat_id: ChatId, topic: DraftTopic) -> bool {
        self.messages.draft_dirty.contains(&topic.key(chat_id.0))
    }

    /// Quill's own save of `topic` in `chat_id` went out as `request`:
    /// until TDLib answers it, drafts TDLib reports for that slot are the
    /// save coming back and leave the slot as Quill stored it.
    pub fn note_draft_save(&mut self, request: RequestId, chat_id: ChatId, topic: DraftTopic) {
        self.messages
            .draft_saves
            .insert(request, topic.key(chat_id.0));
    }

    /// TDLib answered `request` (`ok` or an error): if it was a draft
    /// save, drafts for its slot are another client's again once no other
    /// save of the slot is out.
    pub(crate) fn settle_draft_save(&mut self, request: RequestId) {
        self.messages.draft_saves.remove(&request);
    }

    /// Whether Quill's own save of the slot is still unanswered.
    fn draft_save_out(&self, chat_id: ChatId, topic: DraftTopic) -> bool {
        let key = topic.key(chat_id.0);
        self.messages.draft_saves.values().any(|slot| *slot == key)
    }

    /// Whether a draft dated `date` reported for the slot is one of
    /// Quill's own saves coming back from the server.
    fn is_own_draft_echo(&self, chat_id: ChatId, topic: DraftTopic, date: i64) -> bool {
        date > 0
            && self
                .messages
                .own_draft_dates
                .get(&topic.key(chat_id.0))
                .is_some_and(|own| date <= own.saturating_add(OWN_DRAFT_ECHO_SECONDS))
    }

    /// Whether the slot keeps the draft it has over `draft` from TDLib:
    /// the composer has unsaved changes, Quill's own save of the slot is
    /// unanswered, or `draft` is that save coming back.
    pub(crate) fn keeps_local_draft(
        &self,
        chat_id: ChatId,
        topic: DraftTopic,
        draft: Option<&ChatDraft>,
    ) -> bool {
        self.draft_is_dirty(chat_id, topic)
            || self.draft_save_out(chat_id, topic)
            || draft.is_some_and(|draft| self.is_own_draft_echo(chat_id, topic, draft.date))
    }

    /// Local persist (after `setChatDraftMessage`, or the demo path).
    /// Clears the dirty bit.
    pub fn store_composer_draft(
        &mut self,
        chat_id: ChatId,
        topic: DraftTopic,
        draft: Option<ChatDraft>,
    ) {
        self.write_draft_slot(chat_id, topic, draft);
        self.messages.draft_dirty.remove(&topic.key(chat_id.0));
    }

    /// A draft from TDLib (`chat.draft_message`, `updateChatDraftMessage`,
    /// `forumTopic` / `updateForumTopic`, `messageThreadInfo`). Skipped
    /// while the composer has unsaved changes for that slot, and while
    /// Quill's own save of it is unanswered: that draft is the save
    /// itself, in TDLib's spelling, and taking it would put the composer's
    /// text back with the caret at the start (#1583).
    pub(crate) fn set_remote_draft(
        &mut self,
        chat_id: ChatId,
        topic: DraftTopic,
        draft: Option<ChatDraft>,
    ) {
        if self.draft_save_out(chat_id, topic) {
            // The save itself: its date marks when the server's copy of
            // it may still come back.
            if let Some(date) = draft.as_ref().map(|draft| draft.date).filter(|d| *d > 0) {
                let own = self
                    .messages
                    .own_draft_dates
                    .entry(topic.key(chat_id.0))
                    .or_default();
                *own = (*own).max(date);
            }
            return;
        }
        if self.keeps_local_draft(chat_id, topic, draft.as_ref()) {
            return;
        }
        if topic == DraftTopic::Chat {
            let terms = draft.as_ref().and_then(|draft| draft.suggested_post);
            self.payments.suggested_posts.sync_draft(chat_id, terms);
        }
        if self.draft_for(chat_id, topic) != draft.as_ref() {
            self.messages.remote_draft_revision =
                self.messages.remote_draft_revision.wrapping_add(1);
        }
        self.write_draft_slot(chat_id, topic, draft);
    }

    /// Bumped each time a remote draft replaced a stored one
    /// ([`Self::set_remote_draft`]); composers showing a slot re-read its
    /// draft when this moves.
    pub fn remote_draft_revision(&self) -> u64 {
        self.messages.remote_draft_revision
    }

    fn write_draft_slot(&mut self, chat_id: ChatId, topic: DraftTopic, draft: Option<ChatDraft>) {
        match topic {
            DraftTopic::Chat => {
                if let Some(chat) = self.chats.get_mut(&chat_id.0) {
                    chat.draft = draft;
                }
            }
            DraftTopic::Forum(topic_id) => {
                self.threads
                    .forum_topics
                    .update_topic(chat_id.0, topic_id, |topic| topic.draft = draft);
            }
            DraftTopic::Thread(thread_id) => {
                if let Some(thread) = self
                    .threads
                    .thread
                    .as_mut()
                    .filter(|thread| thread.chat_id == chat_id && thread.thread_id == thread_id)
                {
                    thread.draft = draft;
                }
            }
            DraftTopic::DirectMessages(topic_id) => {
                if let Some(topic) = self
                    .threads
                    .direct
                    .topics
                    .get_mut(&chat_id.0)
                    .and_then(|topics| topics.get_mut(&topic_id))
                {
                    topic.draft = draft;
                }
            }
        }
    }

    /// Clears local draft state after `clearAllDraftMessages` confirms (or in
    /// offline demo mode). When `exclude_secret_chats` is true, secret chat
    /// drafts are preserved; all other chats, forum topics, threads, and
    /// direct-message topics drop their drafts and dirty markers.
    pub fn clear_all_local_drafts(&mut self, exclude_secret_chats: bool) {
        let secret_chats: std::collections::HashSet<i64> = self
            .chats
            .iter()
            .filter_map(|(&id, chat)| {
                matches!(
                    chat.kind,
                    crate::telegram::envelope::ChatKind::Secret { .. }
                )
                .then_some(id)
            })
            .collect();
        let mut cleared_chats = Vec::new();
        for (&id, chat) in &mut self.chats {
            if exclude_secret_chats && secret_chats.contains(&id) {
                continue;
            }
            if chat.draft.take().is_some() {
                cleared_chats.push(ChatId(id));
            }
        }
        for chat_id in cleared_chats {
            self.payments.suggested_posts.sync_draft(chat_id, None);
        }
        let forum_ids: Vec<i64> = self
            .threads
            .forum_topics
            .keys()
            .copied()
            .filter(|id| !(exclude_secret_chats && secret_chats.contains(id)))
            .collect();
        for chat_id in forum_ids {
            self.threads.forum_topics.update(chat_id, |topics| {
                for topic in topics {
                    topic.draft = None;
                }
            });
        }
        if let Some(thread) = self.threads.thread.as_mut()
            && !(exclude_secret_chats && secret_chats.contains(&thread.chat_id.0))
        {
            thread.draft = None;
        }
        for (&chat_id, topics) in &mut self.threads.direct.topics {
            if exclude_secret_chats && secret_chats.contains(&chat_id) {
                continue;
            }
            for topic in topics.values_mut() {
                topic.draft = None;
            }
        }
        if exclude_secret_chats {
            self.messages
                .draft_dirty
                .retain(|key| secret_chats.contains(&key.chat_id));
            self.messages
                .own_draft_dates
                .retain(|key, _| secret_chats.contains(&key.chat_id));
        } else {
            self.messages.draft_dirty.clear();
            self.messages.own_draft_dates.clear();
        }
        self.messages.remote_draft_revision = self.messages.remote_draft_revision.wrapping_add(1);
    }

    /// A fresh topic list from TDLib replaces the cached one; topics whose
    /// slot keeps its draft ([`Self::keeps_local_draft`]) keep the one
    /// stored (the save in flight overwrites it).
    pub(crate) fn keep_local_topic_drafts(&self, chat_id: ChatId, topics: &mut [ForumTopic]) {
        for topic in topics {
            let slot = DraftTopic::Forum(topic.forum_topic_id);
            if self.keeps_local_draft(chat_id, slot, topic.draft.as_ref()) {
                topic.draft = self.draft_for(chat_id, slot).cloned();
            }
        }
    }

    /// The slot a sent message's ack clears the draft of: a direct-messages
    /// topic of an admin, else [`Self::draft_topic_of_message`].
    pub(crate) fn draft_slot_of_message(
        &self,
        chat_id: ChatId,
        topic_id: Option<i32>,
        thread_id: Option<i64>,
        direct_topic: i64,
    ) -> DraftTopic {
        if direct_topic != 0 && self.is_direct_messages_admin(chat_id) {
            DraftTopic::DirectMessages(direct_topic)
        } else {
            Self::draft_topic_of_message(topic_id, thread_id)
        }
    }

    /// The slot a sent message clears the draft of: its forum topic, its
    /// reply thread, or the chat.
    pub(crate) fn draft_topic_of_message(
        topic_id: Option<i32>,
        thread_id: Option<i64>,
    ) -> DraftTopic {
        match (topic_id, thread_id) {
            (Some(topic), _) => DraftTopic::Forum(topic),
            (None, Some(thread)) => DraftTopic::Thread(thread),
            (None, None) => DraftTopic::Chat,
        }
    }
}

impl ForumTopic {
    /// The draft line a topic row shows in place of its last message, as
    /// Telegram Desktop decides it for a thread row (`dialogs_layout.cpp`,
    /// `cloudDraft`): only when the topic has nothing unread. A reply-only
    /// draft shows too.
    pub fn draft_preview(&self) -> Option<DraftPreview> {
        let draft = self.draft.as_ref()?;
        if self.unread_count > 0 {
            return None;
        }
        let text = draft.preview_text().replace('\n', " ").trim().to_string();
        let reply = draft.reply.is_some();
        (!text.is_empty() || reply).then_some(DraftPreview { text, reply })
    }
}
