//! Connect driver: composer drafts and open-chat bookkeeping.
use super::*;
use crate::composer::{
    DraftContent, DraftSaveClock, DraftSaveStep, DraftTopic, schedule_draft_save,
};
use crate::ids::{ChatId, MessageId, RequestId};
use crate::state::RequestPurpose;
use crate::suggested_posts::SuggestTerms;
use crate::telegram::envelope::ChatDraft;
use crate::telegram::requests::{
    SendReply, close_chat, open_chat, set_rich_draft_message, set_suggested_draft_message,
    view_messages,
};
use std::time::Duration;

impl<S: JsonSender> ConnectDriver<S> {
    /// Composer edit in the open chat, saved to the slot the composer is
    /// writing to now (`Session::open_draft_topic`): the chat, the open
    /// forum topic or the open reply thread. `delayed` follows tdesktop
    /// `saveDraft(true)` (1s quiet, 5s cap). `delayed == false` is the
    /// flush on leaving the chat, topic or thread.
    pub fn note_composer_draft(
        &mut self,
        chat_id: ChatId,
        text: &str,
        reply_to: Option<SendReply>,
        now_ms: u64,
        delayed: bool,
    ) -> Result<DraftSaveOutcome, ConnectSendError> {
        let topic = self.session.open_draft_topic(chat_id);
        self.note_composer_draft_in(chat_id, topic, text, reply_to, now_ms, delayed)
    }

    /// [`Self::note_composer_draft`] for an explicit slot. The UI passes
    /// the slot it read before switching away, so a flush after the
    /// switch still lands where the text was typed.
    pub fn note_composer_draft_in(
        &mut self,
        chat_id: ChatId,
        topic: DraftTopic,
        text: &str,
        reply_to: Option<SendReply>,
        now_ms: u64,
        delayed: bool,
    ) -> Result<DraftSaveOutcome, ConnectSendError> {
        self.note_composer_content_in(
            chat_id,
            topic,
            DraftContent::Text(text.to_string()),
            reply_to,
            now_ms,
            delayed,
        )
    }

    /// [`Self::note_composer_draft_in`] for either kind of content. A rich
    /// draft with a block Quill cannot write back (media or buttons another
    /// app saved) is never saved: the save would drop that block.
    pub fn note_composer_content_in(
        &mut self,
        chat_id: ChatId,
        topic: DraftTopic,
        content: DraftContent,
        reply_to: Option<SendReply>,
        now_ms: u64,
        delayed: bool,
    ) -> Result<DraftSaveOutcome, ConnectSendError> {
        if !self.chats_path_active() || !self.session.accepts_composer_draft(chat_id, topic) {
            return Ok(DraftSaveOutcome::Skipped);
        }
        if content.rich().is_some_and(|rich| rich.input().is_none()) {
            return Ok(DraftSaveOutcome::Skipped);
        }
        // One save waits at a time: another slot's (a chat window's, typed
        // within this quiet window) goes out now instead of being replaced.
        if self
            .pending_draft
            .armed()
            .is_some_and(|held| (held.draft().chat_id, held.draft().topic) != (chat_id, topic))
        {
            self.settle_pending_draft()?;
        }
        let terms = self.draft_suggestion(chat_id, topic);
        let stored = content.to_store(reply_to.is_some() || terms.is_some());
        let reply_to = stored.as_ref().and(reply_to);
        if self.draft_matches(chat_id, topic, stored.as_ref(), reply_to.as_ref(), terms) {
            self.pending_draft.take();
            let existing = self.session.draft_for(chat_id, topic).cloned();
            self.session.store_composer_draft(chat_id, topic, existing);
            return Ok(DraftSaveOutcome::Skipped);
        }
        self.session.mark_draft_dirty(chat_id, topic);
        let clock = self
            .pending_draft
            .armed()
            .map_or(DraftSaveClock::idle(), HeldDraft::clock);
        match schedule_draft_save(clock, now_ms, delayed) {
            DraftSaveStep::Wait {
                delay_ms,
                started_ms,
            } => {
                let token = self.pending_draft.arm(HeldDraft::Quiet {
                    started_ms,
                    draft: PendingDraft {
                        chat_id,
                        topic,
                        content: stored.unwrap_or(DraftContent::Text(String::new())),
                        reply_to,
                    },
                });
                Ok(DraftSaveOutcome::Debounced {
                    token,
                    delay: Duration::from_millis(delay_ms),
                })
            }
            DraftSaveStep::Write => {
                self.pending_draft.take();
                let sent =
                    self.send_draft(chat_id, topic, stored.as_ref(), reply_to.as_ref(), terms);
                if let Err(err) = sent {
                    // The slot stays dirty, so the draft waits for the next
                    // flush instead of being forgotten.
                    self.keep_failed_draft(
                        err,
                        PendingDraft {
                            chat_id,
                            topic,
                            content: stored.unwrap_or(DraftContent::Text(String::new())),
                            reply_to,
                        },
                    );
                    return Err(err);
                }
                Ok(DraftSaveOutcome::Sent)
            }
        }
    }

    /// Timer fired. Sends only if `token` is still the latest quiet window.
    pub fn commit_debounced_draft(
        &mut self,
        token: u64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(pending) = self.pending_draft.take_if(token).map(HeldDraft::into_draft) else {
            return Ok(None);
        };
        let terms = self.draft_suggestion(pending.chat_id, pending.topic);
        let content = pending
            .content
            .clone()
            .to_store(pending.reply_to.is_some() || terms.is_some());
        let reply_to = content.as_ref().and(pending.reply_to.clone());
        if self.draft_matches(
            pending.chat_id,
            pending.topic,
            content.as_ref(),
            reply_to.as_ref(),
            terms,
        ) {
            let existing = self
                .session
                .draft_for(pending.chat_id, pending.topic)
                .cloned();
            self.session
                .store_composer_draft(pending.chat_id, pending.topic, existing);
            return Ok(None);
        }
        match self.send_draft(
            pending.chat_id,
            pending.topic,
            content.as_ref(),
            reply_to.as_ref(),
            terms,
        ) {
            Ok(request) => Ok(Some(request)),
            Err(err) => {
                self.keep_failed_draft(err, pending);
                Err(err)
            }
        }
    }

    /// A draft save that did not go out: its slot is still dirty (drafts
    /// saved from other devices are ignored meanwhile), so the save waits
    /// for the next flush, typing or chat leave. A request TDLib can never
    /// take is not kept.
    fn keep_failed_draft(&mut self, err: ConnectSendError, pending: PendingDraft) {
        if err != ConnectSendError::InvalidRequest && self.pending_draft.is_idle() {
            self.pending_draft.arm(HeldDraft::Kept(pending));
            return;
        }
        // Not kept: the slot's unsaved mark must not outlive its save, or
        // drafts written on another device would never show there.
        let slot = (pending.chat_id, pending.topic);
        if !self
            .pending_draft
            .armed()
            .is_some_and(|waiting| (waiting.draft().chat_id, waiting.draft().topic) == slot)
        {
            self.session.clear_draft_dirty(slot.0, slot.1);
        }
    }

    /// Successful send into `topic` of `chat_id`: drop that slot's draft
    /// when the composer is still idle.
    pub fn clear_draft_after_send(
        &mut self,
        chat_id: ChatId,
        topic: DraftTopic,
        composer_idle: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !composer_idle || self.session.draft_is_dirty(chat_id, topic) {
            return Ok(None);
        }
        if !self.session.accepts_composer_draft(chat_id, topic) {
            return Ok(None);
        }
        if self.session.draft_for(chat_id, topic).is_none() {
            return Ok(None);
        }
        self.cancel_pending_draft_of(chat_id);
        self.send_draft(chat_id, topic, None, None, None).map(Some)
    }

    /// [`Self::clear_draft_after_send`] for a send that left TDLib's draft
    /// behind after the local copy went (media, a recording): there is
    /// nothing local to look at, and TDLib is still told.
    pub fn clear_draft_left_by_send(
        &mut self,
        chat_id: ChatId,
        topic: DraftTopic,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if self.session.draft_is_dirty(chat_id, topic)
            || !self.session.accepts_composer_draft(chat_id, topic)
        {
            return Ok(None);
        }
        self.cancel_pending_draft_of(chat_id);
        self.send_draft(chat_id, topic, None, None, None).map(Some)
    }

    /// The agent path sent the composer's text (the window never sends it
    /// itself): clear the slot's draft here and in TDLib. The debounced
    /// save of the typed text can land after the send, so this clears
    /// whatever the slot holds rather than checking it first.
    pub fn clear_draft_after_agent_send(
        &mut self,
        chat_id: ChatId,
        topic: DraftTopic,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.cancel_pending_draft_of(chat_id);
        if !self.session.accepts_composer_draft(chat_id, topic) {
            self.session.store_composer_draft(chat_id, topic, None);
            return Ok(None);
        }
        self.send_draft(chat_id, topic, None, None, None).map(Some)
    }

    /// Send the draft waiting for its quiet window now.
    pub fn flush_pending_draft(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        match self.pending_draft.token() {
            Some(token) => self.commit_debounced_draft(token),
            None => Ok(None),
        }
    }

    pub fn cancel_pending_draft(&mut self) {
        if let Some(held) = self.pending_draft.take() {
            let pending = held.draft();
            self.session
                .clear_draft_dirty(pending.chat_id, pending.topic);
        }
    }

    /// [`Self::cancel_pending_draft`] when the waiting save is `chat_id`'s
    /// (a send there, its draft dropped): another chat's waiting save, a
    /// chat window's, still goes.
    pub fn cancel_pending_draft_of(&mut self, chat_id: ChatId) {
        if self
            .pending_draft
            .armed()
            .is_none_or(|held| held.draft().chat_id == chat_id)
        {
            self.cancel_pending_draft();
        }
    }

    /// The waiting save goes out now and the next slot starts a quiet
    /// window of its own: the main window's chat changes, or another slot
    /// is typed in. Dropping it would lose text typed in a chat window.
    pub(crate) fn settle_pending_draft(&mut self) -> Result<(), ConnectSendError> {
        self.flush_pending_draft().map(|_| ())
    }

    /// The suggest bar's terms a chat draft carries (only the chat slot
    /// of a channel's direct messages has a bar).
    fn draft_suggestion(&self, chat_id: ChatId, topic: DraftTopic) -> Option<SuggestTerms> {
        (topic == DraftTopic::Chat)
            .then(|| self.session.payments.suggested_posts.draft_terms(chat_id))
            .flatten()
    }

    fn draft_matches(
        &self,
        chat_id: ChatId,
        topic: DraftTopic,
        content: Option<&DraftContent>,
        reply_to: Option<&SendReply>,
        terms: Option<SuggestTerms>,
    ) -> bool {
        let current = self.session.draft_for(chat_id, topic);
        match (current, content) {
            (None, None) => true,
            (Some(draft), Some(content)) => {
                draft.text() == content.text()
                    && draft.rich() == content.rich()
                    && draft.reply_to_message_id() == reply_to.map(|reply| reply.message_id)
                    // The same part of the message: TDLib may echo the
                    // formatting in another shape.
                    && match (draft.quote(), reply_to.and_then(|reply| reply.quote.as_ref())) {
                        (None, None) => true,
                        (Some(saved), Some(quote)) => saved.same_part(quote),
                        _ => false,
                    }
                    && draft.item() == reply_to.map(|reply| reply.item.clone()).unwrap_or_default()
                    && draft.suggested_post == terms
            }
            _ => false,
        }
    }

    fn send_draft(
        &mut self,
        chat_id: ChatId,
        topic: DraftTopic,
        content: Option<&DraftContent>,
        reply_to: Option<&SendReply>,
        terms: Option<SuggestTerms>,
    ) -> Result<RequestId, ConnectSendError> {
        let rich_input = match content {
            Some(DraftContent::Rich(rich)) => {
                Some(rich.input().ok_or(ConnectSendError::InvalidRequest)?)
            }
            _ => None,
        };
        let extra = self
            .session
            .request(RequestPurpose::SetChatDraftMessage, Some(chat_id));
        let terms = content.and(terms);
        let request = match rich_input {
            Some(input) => set_rich_draft_message(extra, chat_id, topic, input, reply_to, terms),
            None => set_suggested_draft_message(
                extra,
                chat_id,
                topic,
                content.map(DraftContent::text),
                reply_to,
                terms,
            ),
        };
        match self.sender.send_json(&request) {
            Ok(()) => {
                self.session.note_draft_save(extra, chat_id, topic);
                let draft = content
                    .filter(|content| {
                        content.rich().is_some()
                            || !content.text().trim().is_empty()
                            || reply_to.is_some()
                            || terms.is_some()
                    })
                    .map(|content| ChatDraft::of(content, reply_to, terms));
                self.session.store_composer_draft(chat_id, topic, draft);
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    pub(crate) fn close_open_chat(&mut self) -> Result<(), ConnectSendError> {
        let Some(prev) = self.session.open_chat_id() else {
            return Ok(());
        };
        // A chat that is also shown in its own window stays open in TDLib
        // (`openChat` is a per-chat flag there: one `closeChat` would end it
        // for that window too). That window's close sends it.
        if self.session.window_chats.contains(&prev) {
            return Ok(());
        }
        // No `supported()` gate: `select_chat` sends `openChat` for every
        // chat, so every opened chat gets its paired `closeChat` (Telegram
        // X `Tdlib.closeChatImpl`).
        let extra = self.session.request(RequestPurpose::CloseChat, Some(prev));
        self.send_json_request(extra, &close_chat(extra, prev))?;
        Ok(())
    }

    pub(crate) fn send_open_chat(
        &mut self,
        chat_id: ChatId,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self
            .session
            .request(RequestPurpose::OpenChat, Some(chat_id));
        if let Err(err) = self.sender.send_json(&open_chat(extra, chat_id)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(extra)
    }

    /// `viewMessages` for the open chat's due rows (TDLib 1.8.67): the
    /// newest message until the UI reports visible rows, then only those
    /// (`Session::message_ids_to_view`). Unread counts change only when
    /// `updateChatReadInbox` arrives.
    pub fn maybe_view_open_messages(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Ok(None);
        };
        self.maybe_view_messages_for(chat_id)
    }

    /// [`Self::maybe_view_open_messages`] for a chat on screen: the open
    /// chat or one shown in its own window.
    pub fn maybe_view_messages_for(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || !self.session.chat_is_shown(chat_id) {
            return Ok(None);
        }
        if !self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported())
        {
            return Ok(None);
        }
        if self
            .session
            .requests
            .has_purpose_for_chat(RequestPurpose::ViewMessages, chat_id)
        {
            return Ok(None);
        }
        let ids = self.session.message_ids_to_view(chat_id);
        if ids.is_empty() {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::ViewMessages, Some(chat_id));
        // A topic view reads its rows as topic history
        // (`messageSourceForumTopicHistory`, schema 1.8.67 line 3213), so
        // TDLib advances that topic's read position — as Telegram Desktop
        // does when a topic's messages are on screen.
        let source = if let Some(source) = self.direct_view_messages_source(chat_id) {
            source
        } else if self.session.thread_for_chat(chat_id).is_some() {
            "messageSourceMessageThreadHistory"
        } else if self.session.open_chat_id() == Some(chat_id)
            && self.session.open_forum_topic().is_some()
        {
            "messageSourceForumTopicHistory"
        } else {
            "messageSourceChatHistory"
        };
        match self
            .sender
            .send_json(&view_messages(extra, chat_id, &ids, source, true))
        {
            Ok(()) => {
                self.session.begin_viewing(chat_id, extra, &ids);
                Ok(Some(extra))
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// The UI reports the rows of the open chat it is showing (call it when
    /// the visible range settles: after layout, after a scroll stops, and
    /// when a new row appears on screen). The ids become due for
    /// `viewMessages` (`force_read`, `messageSourceChatHistory`) and are
    /// sent now, or after the in-flight `viewMessages` answers. From the
    /// first report on, this open generation views only reported rows
    /// (Telegram X `MessagesManager.viewMessages` →
    /// `TdlibMessageViewer.Viewport.viewMessages`). Reports for a chat that
    /// is not open are ignored (`Ok(None)`).
    pub fn view_messages(
        &mut self,
        chat_id: ChatId,
        message_ids: &[MessageId],
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || !self.session.report_visible_messages(chat_id, message_ids)
        {
            return Ok(None);
        }
        self.maybe_view_messages_for(chat_id)
    }

    /// Persist the open chat's composer before a search result switches chats.
    pub(crate) fn flush_leaving_composer(
        &mut self,
        next_chat: ChatId,
        leaving: DraftContent,
        leaving_reply: Option<SendReply>,
        now_ms: u64,
    ) -> Result<(), ConnectSendError> {
        let Some(prev) = self.session.open_chat_id() else {
            return Ok(());
        };
        if prev == next_chat {
            return Ok(());
        }
        let topic = self.session.open_draft_topic(prev);
        self.note_composer_content_in(prev, topic, leaving, leaving_reply, now_ms, false)?;
        Ok(())
    }
}

impl<S: JsonSender> ConnectDriver<S> {
    /// The open chat's `@` menu closed or completed: its search ends. Another
    /// window's search (another chat's) stays.
    pub fn end_mention_search(&mut self) {
        if let Some(chat_id) = self.session.open_chat_id() {
            self.session.end_mention_search(chat_id);
        }
    }

    /// The composer's `@query` for the open chat changed: search its members
    /// (groups only; private chats and channels have no one to mention).
    /// `None` clears the suggestions.
    pub fn search_mentions(&mut self, query: Option<&str>) -> Result<(), ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Ok(());
        };
        let is_group = self.session.chats.get(&chat_id.0).is_some_and(|chat| {
            matches!(
                chat.kind,
                crate::telegram::envelope::ChatKind::BasicGroup { .. }
                    | crate::telegram::envelope::ChatKind::Supergroup {
                        is_channel: false,
                        ..
                    }
            )
        });
        let Some(query) = query.filter(|_| is_group) else {
            self.session.end_mention_search(chat_id);
            return Ok(());
        };
        if self
            .session
            .messages
            .mention_search
            .as_ref()
            .is_some_and(|s| s.chat_id == chat_id && s.query == query)
        {
            return Ok(());
        }
        let extra = self
            .session
            .request(RequestPurpose::SearchMentionMembers, Some(chat_id));
        let previous = self.session.messages.mention_search.take();
        self.session.messages.mention_search = Some(crate::state::MentionSearch {
            chat_id,
            query: query.to_string(),
            // Keep showing the previous matches while the new query loads.
            members: crate::state::fetch::Fetch::Loading {
                stale: previous
                    .filter(|s| s.chat_id == chat_id)
                    .and_then(|mut s| s.members.take_data()),
                request: extra,
            },
        });
        if let Err(err) = self
            .sender
            .send_json(&crate::telegram::requests::search_chat_members(
                extra, chat_id, query, 20,
            ))
        {
            self.session.requests.take(extra);
            self.session.end_mention_search(chat_id);
            return Err(err);
        }
        Ok(())
    }
}

/// Status note for a rich AI answer. Create / fix / rewrite must not share
/// one label — only create actually created the draft.
pub(super) fn ai_rich_draft_note(purpose: RequestPurpose) -> &'static str {
    match purpose {
        RequestPurpose::FixRichMessageWithAi => "AI fixed the draft",
        RequestPurpose::ComposeRichMessageWithAi => "AI rewrote the draft",
        RequestPurpose::CreateRichMessageWithAi => "AI created the draft",
        _ => "AI updated the draft",
    }
}
