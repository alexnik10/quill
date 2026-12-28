//! Payload handlers: messages and stories.
use super::*;

impl Session {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_messages(
        &mut self,
        messages: Vec<ParsedMessage>,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        seq: u64,
    ) {
        // The pull to the next channel preloaded this chat's history: TDLib
        // now has it, the chat is not open, so nothing else changes.
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::PreloadHistory
        {
            if let Some(chat_id) = pending.chat_id
                && self.chat_list.history_preloads.get(&chat_id.0)
                    == Some(&HistoryPreload::Loading(pending.id))
            {
                self.chat_list
                    .history_preloads
                    .insert(chat_id.0, HistoryPreload::Ready);
            }
            return;
        }
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::SendMessageAlbum
        {
            for message in messages {
                self.record_send_answer(pending.id, message.chat_id, message.id);
                self.upsert_message(message, true);
            }
            return;
        }
        // M1: scheduled sends go to the scheduled list, not history.
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::GetChatScheduledMessages
        {
            // The list holds each chat's rows; an answer replaces only the
            // rows of the chat it was asked for, and only the ask the chat
            // waits for.
            for message in &messages {
                self.remember_message_files(&message.files);
            }
            self.messages
                .scheduled_messages
                .answered(pending, &messages);
            return;
        }
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::ForwardMessages
        {
            self.finish_forward(pending, &messages, false);
            return;
        }
        // Comment / reply thread page.
        if let Some(pending) = pending
            && matches!(
                pending.purpose,
                RequestPurpose::GetMessageThreadHistory { .. }
                    | RequestPurpose::Threads(ThreadsPurpose::GetMessageThreadHistoryNewer { .. })
            )
        {
            self.apply_thread_history(messages, Some(pending));
            return;
        }
        // The page around a jump's target in a topic or thread.
        if let Some(pending) = pending
            && matches!(
                pending.purpose,
                RequestPurpose::Threads(
                    ThreadsPurpose::GetViewAround | ThreadsPurpose::GetThreadAround { .. }
                )
            )
        {
            self.apply_view_around(messages, pending);
            return;
        }
        // Saved Messages sublist page.
        if let Some(pending) = pending
            && matches!(
                pending.purpose,
                RequestPurpose::GetSavedMessagesTopicHistory { .. }
            )
        {
            self.apply_saved_topic_history(messages, Some(pending));
            if let RequestPurpose::GetSavedMessagesTopicHistory { topic_id } = pending.purpose {
                self.advance_sublist_seek(pending.id, topic_id);
            }
            return;
        }
        // Slice CL: chat-list peek preview — cache the latest
        // messages for the previewed (unopened) chat.
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::GetChatPreview
            && let Some(chat_id) = pending.chat_id
        {
            // By chat: a late answer for another chat's peek never
            // replaces the one on screen.
            self.chat_list
                .chat_preview_fetch
                .entry(chat_id)
                .or_default()
                .answered(Some(pending.id), messages.to_vec());
            return;
        }
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::GetHistoryAround
        {
            self.apply_history_around(pending, &messages, seq);
            return;
        }
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::GetHistoryNewer
        {
            self.apply_history_newer(pending, messages, seq);
            return;
        }
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::GetHistory
        {
            if self.history_page_detached(pending, seq) {
                return;
            }
            if let Some(chat_id) = pending.chat_id {
                // TDLib may answer with fewer messages than asked ("the
                // number of returned messages is chosen by TDLib", schema
                // 1.8.67, line 11822) — that is not the end; the UI keeps
                // paging. The end is a page with nothing older than the
                // request's `from_message_id` (stamped by `fetch_history`):
                // empty (Telegram X `ListManager.processData`), or only the
                // boundary message itself, which the identical next request
                // would return again forever.
                let from = pending.around_message_id().map_or(0, |id| id.0);
                let reached_start = !messages.iter().any(|m| from == 0 || m.id.0 < from);
                if from == 0 {
                    self.store_first_page(chat_id, &messages);
                } else {
                    for message in messages {
                        self.upsert_message(message, false);
                    }
                }
                if reached_start {
                    self.history_entry(chat_id).set_loaded_complete(true);
                }
                // R6: scrolling far back — drop the newest end of the
                // window instead of growing it without bound.
                self.trim_history_window(chat_id, WindowEnd::Newest);
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_stories(
        &mut self,
        total_count: i32,
        stories: Vec<(ParsedStory, Vec<ParsedFile>)>,
        pinned_story_ids: Vec<i32>,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        // Phase 9.7: `getStoryAlbumStories` /
        // `getChatArchivedStories` /
        // `getChatPostedToChatPageStories` — stories are cached in
        // `Session::stories` (like `getStory`); the id lists
        // accumulate per purpose.
        for (story, files) in &stories {
            self.remember_files(files);
            self.stories
                .stories
                .insert((story.poster_chat_id, story.id), story.clone());
        }
        let ids: Vec<i32> = stories.iter().map(|(story, _)| story.id).collect();
        match pending.map(|p| p.purpose) {
            Some(RequestPurpose::GetStoryAlbumStories) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id)
                    && let Some(album_id) = pending.and_then(|p| p.story_album_id())
                {
                    let list = self
                        .stories
                        .album_stories
                        .entry((chat_id.0, album_id))
                        .or_default();
                    // Phase 9.7: preserve server order (the
                    // album's own order) — append new ids,
                    // dedupe, never re-sort.
                    for id in ids {
                        if !list.contains(&id) {
                            list.push(id);
                        }
                    }
                    self.clear_story_page_op(pending);
                }
            }
            Some(RequestPurpose::GetChatArchivedStories) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id)
                    && let Some(request) = pending.map(|p| p.id)
                {
                    // Only the page the list waits for lands; TDLib
                    // returns archive stories newest first (decreasing id).
                    if let Some(entry) = self.stories.archived_stories.get_mut(&chat_id.0) {
                        entry.land(request, &ids, total_count);
                    }
                    self.clear_story_page_op(pending);
                }
            }
            Some(RequestPurpose::GetChatPostedToChatPageStories) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id)
                    && let Some(request) = pending.map(|p| p.id)
                {
                    // A page the gallery asked for before it was closed and
                    // reopened (it is no longer the request the Stories tab
                    // waits for) is dropped whole, so it neither shows alone
                    // nor lands ahead of the new first page.
                    if pending.is_some_and(|p| p.is_gallery_tab_page())
                        && !self.media.shared_media.accepts_profile(
                            chat_id,
                            SharedMediaTab::Stories,
                            request,
                        )
                    {
                        self.clear_story_page_op(pending);
                        return;
                    }
                    // Only the page the list waits for lands (newest first
                    // across pages); the first page also carries the pins.
                    if let Some(entry) = self.stories.chat_page_stories.get_mut(&chat_id.0)
                        && let Some(first) = entry.land(request, &ids, total_count)
                        && first
                    {
                        entry.pinned_story_ids = pinned_story_ids;
                    }
                    self.clear_story_page_op(pending);
                    // The shared-media gallery's Stories tab lists the same
                    // chat-page stories.
                    self.apply_profile_stories(chat_id, request, &ids, total_count);
                }
            }
            _ => {}
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_found_chat_messages(
        &mut self,
        messages: Vec<ParsedMessage>,
        total_count: i32,
        next_from_message_id: MessageId,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::SearchSavedMessages { .. })
        ) {
            self.apply_saved_tag_page(messages, total_count, next_from_message_id, pending);
            return;
        }
        if let Some(pending) = pending.filter(|p| p.purpose == RequestPurpose::GetChatPhotoHistory)
        {
            self.apply_chat_photo_history(messages, total_count, next_from_message_id, pending);
            return;
        }
        if let Some(pending) = pending.filter(|p| {
            matches!(
                p.purpose,
                RequestPurpose::GetTopicHistory | RequestPurpose::GetTopicHistoryNewer
            )
        }) {
            self.apply_topic_page(messages, total_count, next_from_message_id, pending);
            return;
        }
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::Messages(
                MessagesPurpose::JumpToUnread { .. }
            ))
        ) {
            self.accept_unread_jump(oldest_message_id(messages.iter().map(|m| m.id)), pending);
            return;
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetPinnedMessages) {
            if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                for message in &messages {
                    self.remember_message_files(&message.files);
                }
                let rows: Vec<HistoryMessage> = messages
                    .into_iter()
                    .map(|message| history_message(message, false))
                    .collect();
                let page =
                    PinnedMessagesData::from_first_page(rows, total_count, next_from_message_id);
                // Only the request the bar waits for lands: an older one,
                // answered after a newer fetch began, is dropped.
                let topic = pending.map(|p| p.topic_scope()).unwrap_or_default();
                if let Some(fetch) = self.messages.pinned_messages.get_mut(&(chat_id.0, topic)) {
                    fetch.answered(pending.map(|p| p.id), page);
                }
            }
            return;
        }
        if pending.map(|p| p.purpose)
            == Some(RequestPurpose::Messages(
                MessagesPurpose::GetPinnedMessagesMore,
            ))
        {
            if let Some(pending) = pending
                && let Some(chat_id) = pending.chat_id
            {
                for message in &messages {
                    self.remember_message_files(&message.files);
                }
                let rows: Vec<HistoryMessage> = messages
                    .into_iter()
                    .map(|message| history_message(message, false))
                    .collect();
                if let Some(page) = self
                    .messages
                    .pinned_messages
                    .get_mut(&(chat_id.0, pending.topic_scope()))
                    .and_then(|fetch| fetch.data_mut())
                {
                    page.accept_older_page(pending.id, rows, total_count, next_from_message_id);
                }
            }
            return;
        }
        if self.search.chat_search.waits_for_more(pending)
            && pending.map(|p| p.purpose) == Some(RequestPurpose::SearchChatMessagesMore)
        {
            for message in &messages {
                self.remember_message_files(&message.files);
            }
            let hits = messages.iter().map(SearchMessageHit::from_parsed).collect();
            if let Some(pending) = pending {
                self.search.chat_search.append_hits(
                    pending.id,
                    hits,
                    total_count,
                    next_from_message_id,
                );
            }
        }
        if self.search.chat_search.waits_for_search(pending)
            && pending.map(|p| p.purpose) == Some(RequestPurpose::SearchChatMessages)
        {
            for message in &messages {
                self.remember_message_files(&message.files);
            }
            let hits = messages.iter().map(SearchMessageHit::from_parsed).collect();
            self.search
                .chat_search
                .accept_hits(hits, total_count, next_from_message_id, false);
        }
        // Slice media-shared-gallery: one gallery-tab page.
        // Correlated by chat + tab + the request the tab waits for; late
        // answers drop in `accept`.
        if let Some(RequestPurpose::GetSharedMedia { tab }) = pending.map(|p| p.purpose)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
            && let Some(request) = pending.map(|p| p.id)
        {
            for message in &messages {
                self.remember_message_files(&message.files);
            }
            let items: Vec<SharedMediaItem> = messages
                .iter()
                .map(|message| SharedMediaItem::from_parsed(tab, message))
                .collect();
            self.media.shared_media.accept(
                chat_id,
                tab,
                request,
                items,
                total_count,
                next_from_message_id,
            );
        }
        if let Some(RequestPurpose::Media(MediaPurpose::GetSharedMediaMore { tab })) =
            pending.map(|p| p.purpose)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
            && let Some(request) = pending.map(|p| p.id)
        {
            for message in &messages {
                self.remember_message_files(&message.files);
            }
            let items: Vec<SharedMediaItem> = messages
                .iter()
                .map(|message| SharedMediaItem::from_parsed(tab, message))
                .collect();
            self.media.shared_media.accept_more(
                chat_id,
                tab,
                request,
                items,
                total_count,
                next_from_message_id,
            );
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_update_message_ephemeral_content(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        ephemeral: Option<EphemeralMessageContent>,
        _pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        // `parity:msg-ephemeral-updates` (schema 1.8.67 line 10424,
        // secret-chat lane): replace the stored ephemeral content in
        // place; the row re-renders via `effective_content` (ephemeral
        // wins) and the chat-list preview refreshes when it's the
        // last message.
        let updated = self.edit_loaded_message(chat_id, message_id, |message| {
            message.ephemeral = ephemeral.clone();
        });
        if updated && self.is_chat_last_message(chat_id, message_id) {
            let styled = self.loaded_message(chat_id, message_id).map(|message| {
                let content = effective_content(&message.content, message.ephemeral.as_ref());
                let preview = content.preview();
                let style = preview_style(content, &preview);
                (preview, style)
            });
            if let Some((preview, style)) = styled
                && let Some(chat) = self.chats.get_mut(&chat_id.0)
                && let Some(last) = chat.last.as_mut()
            {
                last.restyle(preview, style);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_update_message_content(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        content: MessageContent,
        files: Vec<ParsedFile>,
    ) {
        self.remember_message_files(&files);
        let preview = content.preview();
        // Slice chatlist-list-style: style inputs for the new
        // content, before `content` moves into the history below.
        let style = preview_style(&content, &preview);
        // M1 fix-up: the edited message may be a scheduled send —
        // refresh the scheduled-list entry too, not just history.
        if let Some(slot) = self
            .messages
            .scheduled_messages
            .rows
            .iter_mut()
            .find(|m| m.chat_id == chat_id && m.id == message_id)
        {
            slot.content = content.clone();
        }
        self.note_conference_invite_content(chat_id, message_id, &content);
        // An edit of the text drops its translations; a poll's votes keep
        // them (the content changes, the question does not).
        let mut same_text = false;
        self.edit_loaded_message(chat_id, message_id, |message| {
            same_text |= message.content == content
                || matches!(
                    (&message.content, &content),
                    (MessageContent::Poll(_), MessageContent::Poll(_))
                );
        });
        if !same_text {
            self.forget_message_translations(chat_id, message_id);
            self.forget_message_summary(chat_id, message_id);
        }
        self.messages
            .ai_compose
            .forget_transcript_fix_if_text_changed(chat_id, message_id, &content);
        let loaded = self.edit_loaded_message(chat_id, message_id, |message| {
            message.content = content.clone();
        });
        if loaded && let MessageContent::Poll(poll) = &content {
            self.messages
                .poll_messages
                .entry(poll.poll.id)
                .or_default()
                .insert((chat_id.0, message_id.0));
        }
        // The row preview follows the chat's last message, loaded or not
        // (Telegram X `TGChat.updateMessageContent`). The newest loaded
        // row is not it after a jump, and while TDLib reports the last
        // message as unknown there is nothing to refresh.
        if self.is_chat_last_message(chat_id, message_id)
            && let Some(last) = self
                .chats
                .get_mut(&chat_id.0)
                .and_then(|chat| chat.last.as_mut())
        {
            last.restyle(preview, style);
        }
    }

    /// Whether `message_id` is the chat's `last_message` as TDLib last
    /// reported it (`updateChatLastMessage`).
    fn is_chat_last_message(&self, chat_id: ChatId, message_id: MessageId) -> bool {
        self.chats
            .get(&chat_id.0)
            .and_then(|chat| chat.last_message())
            .is_some_and(|last| last.id == message_id)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_update_new_message(&mut self, message: ParsedMessage) {
        // A scheduled send: no notification, no history row, only its list.
        if message.scheduling_state.is_some() {
            self.upsert_message(message, false);
            return;
        }
        self.note_conference_invite(&message, crate::local_time::now_unix());
        if !message.is_outgoing {
            self.messages
                .pending_bot_messages
                .remove(&(message.chat_id.0, message.topic_id().unwrap_or(0)));
        }
        // Phase 8.1: decide before upserting; the queue is drained by
        // the UI for OS dispatch. The sound decision is made at the
        // same moment (parity slice: notification sounds).
        let decision = self.notification_decision(&message);
        if decision.is_some() && self.settings.badge_prefs.flash_bounce {
            self.settings.queue_alert(OsAlert::Attention);
        }
        let notification = decision.filter(|_| self.settings.desktop_notifications);
        let sound = notification.as_ref().and_then(|_| {
            self.chats
                .get(&message.chat_id.0)
                .and_then(|chat| self.notification_sound_for(chat))
        });
        let photo = notification
            .as_ref()
            .and_then(|_| self.notification_photo(&message));
        // B1: an incoming message demanding a reply (force-reply
        // markup) arms the composer's reply-to; the UI drains
        // `pending_force_reply` on the next render. Computed before
        // `upsert_message` moves `message`.
        let force_reply = (!message.is_outgoing
            && message
                .reply_markup
                .as_ref()
                .is_some_and(reply_markup_demands_reply))
        .then_some(ForceReplyTarget {
            chat_id: message.chat_id,
            message_id: message.id,
        });
        // A comment / reply thread open in any window shows its own replies.
        self.in_every_view(|session| {
            if session.thread_accepts(&message) {
                session.remember_message_files(&message.files);
                session.index_poll_parsed(&message);
                session.thread_upsert(history_message(message.clone(), false));
            }
        });
        let (chat_id, topic_id) = (message.chat_id, message.topic_id());
        // Inline buttons ride the message and leave the chat's keyboard alone
        // (tdesktop `definesReplyKeyboard()` is false for them).
        let has_markup = message.reply_markup.as_ref().is_some_and(|markup| {
            !matches!(
                markup,
                crate::telegram::envelope::ReplyMarkup::InlineKeyboard(_)
            )
        });
        let is_outgoing_msg = message.is_outgoing;
        if self.route_new_message_into_window(&message) {
            self.upsert_message(message, false);
        } else {
            // Outside the loaded window: keep its files and any loaded
            // forum-topic copy, but leave the main history alone.
            self.remember_message_files(&message.files);
            self.note_message_effect(&message, false);
            if let Some(topic_id) = topic_id
                && self
                    .threads
                    .topic_histories
                    .contains_key(&(chat_id.0, topic_id))
            {
                self.index_poll_parsed(&message);
                let row = history_message(message, false);
                self.note_live_topic_message(chat_id, topic_id, row);
            }
        }
        self.trim_live_windows(chat_id, topic_id);
        // A later bot message carrying keyboard markup replaces the chat's
        // keyboard, so a force reply still waiting for its chat is gone
        // (tdesktop takes it from the chat's current keyboard on open).
        if !is_outgoing_msg && has_markup {
            self.bots.pending_force_replies.remove(&chat_id);
        }
        if let Some(target) = force_reply {
            self.bots
                .pending_force_replies
                .insert(target.chat_id, target);
        }
        if let Some(notification) = notification {
            self.queue_notification_with_sound(notification, sound, photo);
        }
    }
}

impl Session {
    /// When the first pending bot message expires (unix ms), if any.
    pub fn next_pending_bot_expiry_ms(&self) -> Option<u64> {
        self.messages
            .pending_bot_messages
            .values()
            .map(|pending| pending.expires_at_ms)
            .min()
    }

    pub fn expire_pending_bot_messages(&mut self, now_ms: u64) -> bool {
        let before = self.messages.pending_bot_messages.len();
        self.messages
            .pending_bot_messages
            .retain(|_, pending| pending.expires_at_ms > now_ms);
        before != self.messages.pending_bot_messages.len()
    }

    pub(crate) fn finish_pending_bot_stop(
        &mut self,
        chat_id: ChatId,
        topic_id: i32,
        draft_id: i64,
    ) {
        let key = (chat_id.0, topic_id);
        if let Some(pending) = self.messages.pending_bot_messages.get_mut(&key)
            && pending.draft_id == draft_id
        {
            if pending.keep_on_stop {
                pending.stop = BotStopStage::Stopped;
            } else {
                self.messages.pending_bot_messages.remove(&key);
            }
        }
    }
}
