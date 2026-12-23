//! The messages a chat's view draws, in the view's own order: an open
//! comment thread, then an open forum topic, then the chat's main history.
//! Anything that picks rows (a drag selection, "Select up to this") reads
//! them from here. Saved Messages sublists and tag filters live in the UI
//! (`QuillApp::shown_history`), which asks here for every other view.
use super::*;

impl Session {
    /// Which view of `chat_id`'s history the view in place shows.
    pub fn history_view_id(&self, chat_id: ChatId) -> HistoryViewId {
        let open = self.open_chat_id() == Some(chat_id);
        let saved = (open && self.is_saved_messages(chat_id)).then_some(&self.threads.saved);
        let search = saved.and_then(|saved| saved.tag_search.as_ref());
        HistoryViewId {
            topic: open.then(|| self.open_forum_topic()).flatten(),
            thread: self.thread_for_chat(chat_id).map(|thread| thread.thread_id),
            direct_topic: self.open_direct_topic(chat_id),
            saved_topic: saved
                .and_then(|saved| saved.sublist.as_ref())
                .filter(|_| search.is_none())
                .map(|sublist| sublist.topic_id),
            saved_tag: search.map(|search| (search.topic_id, search.tag.clone())),
        }
    }

    /// The loaded messages `chat_id`'s view draws: the open thread's
    /// replies (a failed thread falls through, as the view does), else the
    /// open topic's page, else the chat's main history.
    pub fn shown_history(&self, chat_id: ChatId) -> Option<&HistoryMessages> {
        if self.open.chat() == Some(chat_id)
            && let Some(thread) = self
                .thread_for_chat(chat_id)
                .filter(|thread| !matches!(thread.status, ThreadStatus::Failed(_)))
        {
            return Some(&thread.history.messages);
        }
        if self.open.chat() == Some(chat_id)
            && let Some(topic) = self.open.topic()
        {
            return self
                .threads
                .topic_histories
                .get(&(chat_id.0, topic))
                .map(|history| &history.messages);
        }
        self.histories.get(&chat_id.0).map(|h| &h.messages)
    }

    /// The rows whose files the view in place needs: the open chat's main
    /// history, plus the rows it draws from somewhere else (an open forum or
    /// bot topic, a reply thread, a Saved Messages sublist or tag filter).
    /// The download passes read this; the main history alone leaves those
    /// views on their previews.
    pub fn view_messages(&self) -> impl Iterator<Item = &HistoryMessage> {
        let chat = self.open_chat_id();
        let main = chat
            .and_then(|chat| self.histories.get(&chat.0))
            .map(|history| &history.messages);
        let topic = chat
            .zip(self.open_forum_topic())
            .and_then(|(chat, topic)| self.threads.topic_histories.get(&(chat.0, topic)))
            .map(|history| &history.messages);
        let thread = chat
            .and_then(|chat| self.thread_for_chat(chat))
            .map(|thread| &thread.history.messages);
        let saved = chat.is_some_and(|chat| self.is_saved_messages(chat));
        let sublist = self.threads.saved.sublist.as_ref();
        let tags = self.threads.saved.tag_search.as_ref();
        let saved_rows = sublist
            .map(|view| &view.history.messages)
            .into_iter()
            .chain(tags.map(|search| &search.history.messages))
            .filter(move |_| saved);
        main.into_iter()
            .chain(topic)
            .chain(thread)
            .chain(saved_rows)
            .flat_map(|messages| messages.values())
    }

    /// The loaded rows of `chat_id` that hold `id`: the view's own first,
    /// then [`Self::loaded_history_holding`]. What steps between
    /// neighbouring messages (the media viewer) pages over these.
    pub fn history_holding(&self, chat_id: ChatId, id: MessageId) -> Option<&HistoryMessages> {
        self.shown_history(chat_id)
            .filter(|messages| messages.get(&id.0).is_some())
            .or_else(|| self.loaded_history_holding(chat_id, id))
    }

    /// The chat's main history if it holds `id`, else a loaded forum topic
    /// that does: the same answer whichever window asks, for the player,
    /// which outlives the view its track started in.
    pub fn loaded_history_holding(
        &self,
        chat_id: ChatId,
        id: MessageId,
    ) -> Option<&HistoryMessages> {
        let holds = |messages: &&HistoryMessages| messages.get(&id.0).is_some();
        let main = self.histories.get(&chat_id.0);
        main.map(|history| &history.messages)
            .filter(holds)
            .or_else(|| {
                self.threads
                    .topic_histories
                    .iter()
                    .filter(|((chat, _), _)| *chat == chat_id.0)
                    .map(|(_, topic)| &topic.messages)
                    .find(holds)
            })
    }

    /// One message of `chat_id` as the view draws it.
    pub fn shown_message(&self, chat_id: ChatId, id: MessageId) -> Option<&HistoryMessage> {
        self.shown_history(chat_id)?.get(&id.0)
    }
}
