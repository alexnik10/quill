//! Applies TDLib updates and answers for history, sending, editing, reactions, polls, translation and message menus.
use crate::state::*;
use crate::telegram::envelope::{MessageContent, MessagesPayload};

impl Session {
    /// Keep the temporary message TDLib made for send `request`, so the
    /// composer's ack finds the clear of the send it ends. Nobody may be
    /// looking (an agent session): keep the newest 64.
    pub(crate) fn record_send_answer(
        &mut self,
        request: RequestId,
        chat_id: ChatId,
        message_id: MessageId,
    ) {
        if self.messages.sent_answers.len() >= 64 {
            self.messages.sent_answers.remove(0);
        }
        self.messages.sent_answers.push(SendAnswered {
            request,
            chat_id,
            message_id,
        });
    }

    /// A send's error notice: no right to send, or a rate limit (the
    /// failed row keeps its retry affordance; `can_retry` comes from TDLib,
    /// which marks rate limits retryable).
    fn note_send_error(&mut self, error: &crate::telegram::envelope::TdError) {
        if let Some(notice) = error.send_permission_notice() {
            self.messages.send_permission_error.push(notice.into());
        } else if let Some(notice) = error.flood_notice() {
            self.messages.flood_notice.push(notice);
        }
    }

    /// TDLib answered the media edit `pending`: its upload is over.
    pub(crate) fn forget_edit_upload(&mut self, pending: Option<&PendingRequest>) {
        if let Some(file) = pending.and_then(|p| self.media.edit_uploads.file_of(p.id)) {
            self.media.files.forget_upload(file.0);
        }
    }

    /// The send that uploaded `content`'s files is over.
    fn forget_uploads(&mut self, content: &MessageContent) {
        for file in crate::upload_view::upload_file_ids(content) {
            self.media.files.forget_upload(file.0);
        }
    }

    /// A video's picture stays on screen across the swap of the pending row
    /// for the sent one (`FileMap::sent_picture`).
    fn keep_sent_picture(
        &mut self,
        chat_id: ChatId,
        old_message_id: MessageId,
        sent: &HistoryMessage,
    ) {
        let Some(path) = self
            .loaded_message(chat_id, old_message_id)
            .and_then(|pending| still_thumb(&pending.content))
            .and_then(|thumb| self.media.files.get(&thumb.0))
            .and_then(|file| file.usable_path())
            .map(str::to_owned)
        else {
            return;
        };
        if let Some(file) = crate::upload_view::upload_file_id(&sent.content) {
            self.media.files.keep_sent_picture(file.0, &path);
        }
    }

    /// The send of a scheduled message ended. It stays in the scheduled
    /// list (never the chat's history, where it would show as sent), and
    /// the slot it went from lets its draft go, or keeps it on failure.
    fn settle_scheduled_send(
        &mut self,
        message: ParsedMessage,
        old_message_id: MessageId,
        failed: bool,
    ) {
        let chat_id = message.chat_id;
        let slot = self.draft_slot_of_message(
            chat_id,
            message.topic_id(),
            message.thread_id(),
            message.extras.direct_messages_topic_id(),
        );
        let ack = SendAck {
            chat_id,
            slot,
            old_message_id,
        };
        if failed {
            self.messages.failed_sends.push(ack);
        } else {
            self.messages.draft_clears.push(ack);
        }
        self.remember_message_files(&message.files);
        self.messages
            .scheduled_messages
            .replace_id(old_message_id, message);
    }

    /// Applies one messages payload; called by
    /// [`Session::apply_payload`].
    pub(crate) fn apply_messages_payload(
        &mut self,
        payload: MessagesPayload,
        pending: Option<&PendingRequest>,
        extra: Option<RequestId>,
        seq: u64,
    ) {
        match payload {
            MessagesPayload::UpdateChatDraftMessage {
                chat_id,
                draft,
                positions,
            } => {
                self.chats
                    .entry(chat_id.0)
                    .or_insert_with(|| placeholder_chat(chat_id));
                self.set_remote_draft(chat_id, crate::composer::DraftTopic::Chat, draft);
                self.replace_main_list_from_positions(chat_id, &positions);
                self.sync_chat_order();
            }
            MessagesPayload::UpdateChatHasScheduledMessages {
                chat_id,
                has_scheduled_messages,
            } => self.set_chat_has_scheduled(chat_id, has_scheduled_messages),
            MessagesPayload::UpdateChatMessageSender {
                chat_id,
                message_sender,
            } => self.set_chat_message_sender(chat_id, message_sender),
            MessagesPayload::ChatMessageSenders { senders } => {
                if let Some(RequestPurpose::Stories(StoriesPurpose::Live(
                    LiveStoryPurpose::GetMessageSenders { group_call_id },
                ))) = pending.map(|p| p.purpose)
                {
                    self.set_live_story_senders(group_call_id, pending.map(|p| p.id), senders);
                } else if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.accept_message_senders(chat_id, pending.map(|p| p.id), senders);
                }
            }
            MessagesPayload::UpdateChatIsTranslatable {
                chat_id,
                is_translatable,
            } => self.set_chat_translatable(chat_id, is_translatable),
            MessagesPayload::AiCompose(payload) => self.apply_ai_compose_payload(payload, pending),
            // B4: `getPollVoters` answer — a first page (offset 0)
            // replaces the cached list for this (chat, message, option);
            // a later page appends, deduped by sender, keeping server
            // order (the list is per-option; `option_id` is part of the
            // key so switching options refetches).
            MessagesPayload::PollVoters {
                total_count,
                voters,
            } => self.apply_poll_voters(total_count, voters, pending, extra, seq),
            MessagesPayload::UpdateActiveLiveLocationMessages { shares } => {
                self.sync.set_live_shares(shares)
            }
            MessagesPayload::UpdateMessageLiveLocationViewed {
                chat_id,
                message_id,
            } => self.sync.mark_live_viewed(chat_id, message_id),
            // B15: `getPollVoteStatistics` answer — cached per message.
            MessagesPayload::PollVoteStatistics { graph } => {
                if let Some(p) = pending
                    && let RequestPurpose::Messages(MessagesPurpose::GetPollVoteStatistics {
                        chat_id,
                        message_id,
                    }) = p.purpose
                    && let Some(slot) = self.messages.poll_stats.get_mut(&(chat_id.0, message_id.0))
                    && matches!(slot, PollStatsFetch::Loading(asked) if *asked == p.id)
                {
                    // Only the request the dialog waits for lands.
                    if let Some(pending) = pending
                        && let Some(slot) =
                            self.messages.poll_stats.get_mut(&(chat_id.0, message_id.0))
                        && *slot == PollStatsFetch::Loading(pending.id)
                    {
                        *slot = PollStatsFetch::Loaded(graph);
                    }
                }
            }
            MessagesPayload::UpdateMessageUnreadReactions {
                chat_id,
                message_id,
                unread_reaction_count,
                unread,
            } => {
                self.keep_unread_reaction_notices(chat_id, message_id, &unread);
                let newest = unread.into_iter().next_back();
                if newest.is_some() {
                    self.reaction_unread(chat_id, message_id);
                }
                let previous = self
                    .chats
                    .get(&chat_id.0)
                    .map_or(0, |chat| chat.unread_reaction_count);
                self.chats
                    .entry(chat_id.0)
                    .or_insert_with(|| placeholder_chat(chat_id))
                    .unread_reaction_count = unread_reaction_count;
                // A grown counter with a visible newest reaction is a new
                // reaction on one of our messages.
                if unread_reaction_count > previous
                    && let Some(reaction) = newest
                {
                    self.queue_reaction_notification(
                        chat_id,
                        message_id,
                        &reaction,
                        crate::clock::Instant::now(),
                    );
                    // Its chip plays once, when it is next seen
                    // (tdesktop `Element::animateUnreadReactions`).
                    if let Some(choice) = ReactionChoice::from_type(&reaction.reaction_type) {
                        self.stickers
                            .reaction_art
                            .added(chat_id, message_id, choice);
                    }
                }
            }
            // The message menu's "N Seen" / "Seen at" / "N Reacted" rows.
            MessagesPayload::MessageViewers(viewers) => {
                if let Some(pending) = pending
                    && let RequestPurpose::Messages(MessagesPurpose::GetMessageViewers {
                        chat_id,
                        message_id,
                    }) = pending.purpose
                {
                    self.accept_message_viewers(pending.id, chat_id, message_id, viewers);
                }
            }
            MessagesPayload::MessageReadDate(date) => {
                if let Some(pending) = pending
                    && let RequestPurpose::Messages(MessagesPurpose::GetMessageReadDate {
                        chat_id,
                        message_id,
                    }) = pending.purpose
                {
                    self.accept_message_read_date(pending.id, chat_id, message_id, date);
                }
            }
            MessagesPayload::AddedReactions(page) => {
                if let Some(pending) = pending
                    && let RequestPurpose::Messages(MessagesPurpose::GetMessageAddedReactions {
                        chat_id,
                        message_id,
                        filter,
                        ..
                    }) = pending.purpose
                {
                    self.accept_added_reactions(pending.id, chat_id, message_id, filter, page);
                }
            }
            MessagesPayload::UpdatePendingMessage {
                chat_id,
                forum_topic_id,
                draft_id,
                can_stop,
                keep_on_stop,
                content,
                files,
            } => {
                if chat_id.0 != 0
                    && draft_id != 0
                    && forum_topic_id >= 0
                    && matches!(
                        content,
                        MessageContent::Text(_) | MessageContent::RichMessage(_)
                    )
                {
                    // An update of the same draft keeps a Stop that is
                    // stopped or on its way.
                    let carried = self
                        .messages
                        .pending_bot_messages
                        .get(&(chat_id.0, forum_topic_id))
                        .filter(|old| old.draft_id == draft_id)
                        .map(|old| old.stop)
                        .filter(|stop| {
                            matches!(stop, BotStopStage::Stopped | BotStopStage::Stopping(_))
                        });
                    self.remember_files(&files);
                    self.messages.pending_bot_messages.insert(
                        (chat_id.0, forum_topic_id),
                        PendingBotMessage {
                            draft_id,
                            keep_on_stop,
                            content,
                            stop: carried.unwrap_or(BotStopStage::Streaming { can_stop }),
                            expires_at_ms: unix_ms_now().saturating_add(
                                self.messages.pending_bot_period_secs.saturating_mul(1000),
                            ),
                        },
                    );
                }
            }
            MessagesPayload::UpdateStopMessageDraft {
                chat_id,
                forum_topic_id,
                draft_id,
            } => {
                self.finish_pending_bot_stop(chat_id, forum_topic_id, draft_id);
            }
            MessagesPayload::UpdateNewMessage(message) => {
                self.note_forum_topic_message(&message);
                self.apply_update_new_message(message);
            }
            MessagesPayload::UpdateMessageSendSucceeded {
                message,
                old_message_id,
            } => {
                if message.scheduling_state.is_some() {
                    self.settle_scheduled_send(message, old_message_id, false);
                    return;
                }
                let chat_id = message.chat_id;
                let topic_id = message.topic_id();
                let thread_id = message.thread_id();
                let direct_topic = message.extras.direct_messages_topic_id();
                self.note_last_message_send_state(
                    chat_id,
                    old_message_id,
                    message.id,
                    crate::telegram::envelope::MessageSendState::Sent,
                );
                self.remember_message_files(&message.files);
                self.stickers.effects.watch.renamed(
                    crate::ids::ChatMessage::new(chat_id, old_message_id),
                    crate::ids::ChatMessage::new(chat_id, message.id),
                );
                self.stickers
                    .interactions
                    .renamed((chat_id.0, old_message_id.0), (chat_id.0, message.id.0));
                let row = history_message(message, false);
                self.keep_sent_picture(chat_id, old_message_id, &row);
                if let Some(pending) = self.loaded_message(chat_id, old_message_id) {
                    let content = pending.content.clone();
                    self.forget_uploads(&content);
                }
                self.forget_uploads(&row.content);
                self.index_poll(&row);
                let history = self.history_entry(chat_id);
                history.replace_id(old_message_id, row.clone());
                // Parity slice 4: the pending row in the topic's history
                // resolves the same way (the succeeded message carries its
                // topic).
                if let Some(topic_id) = topic_id
                    && let Some(topic_history) =
                        self.threads.topic_histories.get_mut(&(chat_id.0, topic_id))
                {
                    topic_history.replace_id(old_message_id, row.clone());
                }
                // A reply sent from a thread in any window resolves there.
                self.in_every_view(|session| session.replace_view_copy(old_message_id, &row));
                // The draft of the slot the message went to (topic, thread
                // or chat) is cleared once the composer is seen idle.
                let slot = self.draft_slot_of_message(chat_id, topic_id, thread_id, direct_topic);
                self.messages.draft_clears.push(SendAck {
                    chat_id,
                    slot,
                    old_message_id,
                });
            }
            MessagesPayload::UpdateMessageSendFailed {
                message,
                old_message_id,
                error,
            } => {
                self.note_send_error(&error);
                self.forget_uploads(&message.content);
                if message.scheduling_state.is_some() {
                    self.settle_scheduled_send(message, old_message_id, true);
                    return;
                }
                let chat_id = message.chat_id;
                let topic_id = message.topic_id();
                // The send never became a message: whatever waited on its
                // ack to clear the draft must let the draft stay.
                let slot = self.draft_slot_of_message(
                    chat_id,
                    topic_id,
                    message.thread_id(),
                    message.extras.direct_messages_topic_id(),
                );
                self.messages.failed_sends.push(SendAck {
                    chat_id,
                    slot,
                    old_message_id,
                });
                let failed = crate::telegram::envelope::MessageSendState::Failed {
                    can_retry: matches!(
                        message.send_state,
                        crate::telegram::envelope::MessageSendState::Failed { can_retry: true }
                    ),
                };
                self.note_last_message_send_state(chat_id, old_message_id, message.id, failed);
                self.remember_message_files(&message.files);
                self.stickers.effects.watch.renamed(
                    crate::ids::ChatMessage::new(chat_id, old_message_id),
                    crate::ids::ChatMessage::new(chat_id, message.id),
                );
                self.stickers
                    .interactions
                    .renamed((chat_id.0, old_message_id.0), (chat_id.0, message.id.0));
                // M1: mark the row failed. The retry affordance is gated
                // separately on `can_retry` (`resendMessages` via
                // `driver.resend_failed_message`) — not every failed send
                // may be retried.
                let can_retry = matches!(
                    failed,
                    crate::telegram::envelope::MessageSendState::Failed { can_retry: true }
                );
                let mut row = history_message(message, true);
                row.send = SendState::Failed { can_retry };
                self.index_poll(&row);
                let history = self.history_entry(chat_id);
                history.replace_id(old_message_id, row.clone());
                // Parity slice 4: the failed pending row shows in the topic
                // view too.
                if let Some(topic_id) = topic_id
                    && let Some(topic_history) =
                        self.threads.topic_histories.get_mut(&(chat_id.0, topic_id))
                {
                    topic_history.replace_id(old_message_id, row.clone());
                }
                // A reply sent from a thread in any window resolves there.
                self.in_every_view(|session| session.replace_view_copy(old_message_id, &row));
            }
            MessagesPayload::UpdateMessageSendAcknowledged { .. } => {
                // Not success. Keep the pending row until Succeeded/Failed.
            }
            MessagesPayload::UpdateMessageFactCheck {
                chat_id,
                message_id,
                fact_check,
            } => {
                self.edit_loaded_message(chat_id, message_id, |message| {
                    message.extras.fact_check = fact_check.clone();
                });
            }
            MessagesPayload::UpdateMessageInteractionInfo {
                chat_id,
                message_id,
                interaction_info,
            } => {
                self.edit_loaded_message(chat_id, message_id, |message| {
                    message.interaction_info = interaction_info.clone();
                });
                let reply_info = interaction_info
                    .as_ref()
                    .and_then(|info| info.reply_info.as_ref());
                self.in_every_view(|session| {
                    session.sync_thread_reply_info(chat_id, message_id, reply_info);
                });
            }
            MessagesPayload::UpdateMessageIsPinned {
                chat_id,
                message_id,
                is_pinned,
            } => {
                self.edit_loaded_message(chat_id, message_id, |message| {
                    message.is_pinned = is_pinned;
                });
                // An unpin leaves the pinned list at once, also from the
                // answer a fetch in flight is holding; a pin is added by the
                // refetch the driver sends for the open chat. A fetch in
                // flight asked before the unpin: its answer would bring the
                // message back, so it is outdated and asked again.
                // The update does not name the topic, so every list may
                // have gained it: each is asked for again when a view
                // next shows it.
                for (_, fetch) in self.messages.pinned_pages_of(chat_id.0) {
                    if is_pinned {
                        fetch.outdate();
                        continue;
                    }
                    if let Some(page) = fetch.data_mut() {
                        page.remove_messages(&[message_id]);
                    }
                    if fetch.is_loading() {
                        fetch.outdate();
                    }
                }
            }
            MessagesPayload::UpdateMessageContentOpened {
                chat_id,
                message_id,
            } => {
                let now_ms = unix_ms_now();
                self.edit_loaded_message(chat_id, message_id, |message| {
                    message.content.mark_content_opened();
                    // Opening starts a timed message's countdown. TDLib
                    // sets the end to now plus the timer (`ttl_on_open`),
                    // but sends no new `self_destruct_in` with the update.
                    if let Some(sd) = message.self_destruct.as_mut()
                        && let crate::telegram::envelope::SelfDestructKind::Timer { secs } = sd.kind
                        && !sd.is_counting()
                    {
                        sd.clock = crate::telegram::envelope::SelfDestructClock::from_ms(
                            i64::from(secs) * 1000,
                            now_ms,
                        );
                    }
                });
            }
            MessagesPayload::UpdateMessageEdited {
                chat_id,
                message_id,
                edit_date,
                reply_markup,
            } => {
                // Phase 3.2: bots edit inline keyboards via `updateMessageEdited`
                // (schema 1.8.67 line 10431) — the new `reply_markup` (possibly
                // None) replaces the message's keyboard.
                // The same update stamps the edit date shown as "edited".
                self.edit_loaded_message(chat_id, message_id, |message| {
                    message.reply_markup = reply_markup.clone();
                    message.extras.edit_date = edit_date;
                });
            }
            MessagesPayload::UpdatePoll { poll, files } => {
                self.remember_files(&files);
                // Phase 4.2: `updatePoll` (schema 1.8.67 line 11179) carries
                // only the new `poll` — no chat or message id — so its rows
                // are found through the poll-id index and the poll is
                // replaced in place.
                self.apply_update_poll(poll);
            }
            MessagesPayload::UpdateMessageContent {
                chat_id,
                message_id,
                content,
                files,
            } => {
                self.apply_update_message_content(chat_id, message_id, content, files);
            }
            MessagesPayload::UpdateMessageEphemeralContent {
                chat_id,
                message_id,
                ephemeral,
            } => self.apply_update_message_ephemeral_content(
                chat_id, message_id, ephemeral, pending, extra, seq,
            ),
            MessagesPayload::UpdateDeleteMessages {
                chat_id,
                message_ids,
                is_permanent,
                from_cache,
            } => {
                // `from_cache`: TDLib only dropped its in-memory copy; the
                // messages "can possibly be retrieved again" (schema 1.8.67,
                // line 10699). Telegram X ignores these
                // (`Tdlib.updateMessagesDeleted`); dropping the rows here
                // would punch holes that oldest-first paging never refills.
                let message_ids = if from_cache && !is_permanent {
                    Vec::new()
                } else {
                    message_ids
                };
                for (_, fetch) in self.messages.pinned_pages_of(chat_id.0) {
                    if let Some(page) = fetch.data_mut() {
                        page.remove_messages(&message_ids);
                    }
                }
                self.forget_conference_invite(chat_id, &message_ids);
                // A scheduled send leaves its list when it goes out at its
                // time (TDLib deletes the scheduled copy) or is deleted.
                self.messages
                    .scheduled_messages
                    .forget(chat_id, &message_ids);
                if !message_ids.is_empty() {
                    self.history_entry(chat_id)
                        .forget_deleted_latest(&message_ids);
                    self.messages
                        .ai_compose
                        .forget_transcript_fixes(chat_id, &message_ids);
                }
                for id in message_ids.iter().copied() {
                    if is_permanent {
                        self.forget_deleted_widget(chat_id, id);
                    }
                    // Permanent or "became inaccessible": either way the
                    // row must not come back from a stale page.
                    if let Some(history) = self.histories.get_mut(&chat_id.0) {
                        history.remove(id, true);
                    }
                }
                // Parity slice 4: the topic view reads only
                // `topic_histories`, so deletions must reach its rows too.
                for ((topic_chat_id, _), topic) in self.threads.topic_histories.iter_mut() {
                    if *topic_chat_id == chat_id.0 {
                        for id in &message_ids {
                            topic.remove(*id, true);
                        }
                    }
                }
                // Every window's thread, Saved Messages views and gallery.
                self.in_every_view(|session| {
                    if is_permanent {
                        session.miss_search_jump(chat_id, &message_ids);
                    }
                    session.thread_remove(chat_id, &message_ids);
                    session.saved_remove_messages(chat_id, &message_ids);
                    session
                        .media
                        .shared_media
                        .remove_messages(chat_id, &message_ids);
                });
            }
            MessagesPayload::Messages {
                messages,
                total_count,
            } => {
                self.note_direct_topic_count(pending, total_count);
                self.apply_messages(messages, pending, extra, seq)
            }
            MessagesPayload::Message(message) => {
                if let Some(pending) = pending
                    && pending.purpose == RequestPurpose::Messages(MessagesPurpose::LocateJump)
                {
                    self.accept_located_jump(&message, pending);
                    return;
                }
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatReplyMarkupMessage) {
                    // An update that named the keyboard while this ran
                    // is newer than the fetched message.
                    if pending.is_some_and(|p| self.awaits_reply_markup(message.chat_id, p.id)) {
                        self.set_chat_reply_keyboard(
                            message.chat_id,
                            Some(message.id),
                            message.reply_markup.clone(),
                        );
                    }
                    return;
                }
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatMessageByDate) {
                    self.accept_date_message(message.id, pending);
                    return;
                }
                if let Some(pending) = pending
                    && let RequestPurpose::Groups(GroupsPurpose::GetStatsPost {
                        chat_id,
                        message_id,
                    }) = pending.purpose
                {
                    self.remember_message_files(&message.files);
                    self.groups
                        .stats
                        .accept_post(chat_id, message_id, pending.id, &message);
                    return;
                }
                if let Some(pending) = pending
                    && let RequestPurpose::GetRepliedMessage {
                        chat_id,
                        message_id,
                    } = pending.purpose
                {
                    self.accept_replied_message(pending.id, chat_id, message_id, message);
                    return;
                }
                if let Some(p) = pending
                    && let RequestPurpose::Messages(MessagesPurpose::GetComposerReplyTarget {
                        chat_id,
                        message_id,
                    }) = p.purpose
                {
                    self.accept_composer_reply_target(chat_id, message_id, p.id, message);
                    return;
                }
                if let Some(p) = pending
                    && let RequestPurpose::Messages(MessagesPurpose::GetReactedMessage) = p.purpose
                {
                    self.accept_reacted_message(p.id, Some(&message));
                    return;
                }
                self.forget_edit_upload(pending);
                // M1 fix-up: editing a scheduled send returns the edited
                // `message` with `scheduling_state` set — refresh the
                // scheduled-list entry instead of inserting a phantom row
                // into chat history (which also left the scheduled list
                // showing the stale pre-edit text).
                if matches!(
                    pending.map(|p| p.purpose),
                    Some(RequestPurpose::EditMessage | RequestPurpose::EditMessageChecklist)
                ) && message.scheduling_state.is_some()
                {
                    self.remember_message_files(&message.files);
                    self.messages.scheduled_messages.upsert(message);
                } else if let Some(request) =
                    pending.filter(|p| p.purpose == RequestPurpose::SendMessage)
                {
                    self.record_send_answer(request.id, message.chat_id, message.id);
                    self.upsert_message(message, true);
                } else if matches!(
                    pending.map(|p| p.purpose),
                    Some(RequestPurpose::Payments(PaymentsPurpose::SuggestedPost(_)))
                ) {
                    self.settle_suggested_send(pending);
                    self.upsert_message(message, false);
                } else if pending.map(|p| p.purpose) == Some(RequestPurpose::SendBotStartMessage) {
                    // TDLib took the start: only now does the START
                    // parameter go (a refusal keeps it for the next press).
                    if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                        self.bots.bot_start_params.remove(&chat_id.0);
                    }
                    self.upsert_message(message, false);
                } else if let Some(request) = pending.filter(|p| {
                    matches!(
                        p.purpose,
                        RequestPurpose::Bots(BotsPurpose::SharePhoneWithMiniApp { .. })
                    )
                }) {
                    self.bots
                        .web_apps
                        .phone_share
                        .push(PhoneShare::Sent(request.id));
                    self.upsert_message(message, true);
                } else {
                    self.upsert_message(message, false);
                }
            }
            MessagesPayload::SponsoredMessages {
                messages,
                files,
                messages_between,
            } => {
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatSponsoredMessages)
                    && let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    // view-in-place: the answer applies in the view that asked
                    // (`lands_in_view`), so this is the asking window's chat.
                    if self.open_chat_id() != Some(chat_id) {
                        self.diagnostics.record(Diagnostic {
                            category: "reducer",
                            type_name: Some("sponsoredMessages".into()),
                            extra: Some(pending.id.0),
                            seq: Some(seq),
                            note: "stale-chat-sponsored",
                        });
                        return;
                    }
                    self.accept_sponsored_messages(chat_id, messages, messages_between, &files);
                }
            }
            MessagesPayload::ReportSponsoredResult(result) => {
                if pending.map(|p| p.purpose) == Some(RequestPurpose::ReportChatSponsoredMessage)
                    && let Some(pending) = pending
                {
                    self.accept_sponsored_report(pending, result);
                }
            }
            MessagesPayload::MessageAutoDeleteTime { seconds } => {
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetDefaultAutoDelete) {
                    self.settings
                        .default_auto_delete
                        .answered(pending.map(|p| p.id), seconds);
                }
            }
            // M1: `getMessageLink` returns `messageLink`. The driver
            // stashes the link in `Session::message_link_result` before
            // `apply` takes the pending request; nothing to reduce here.
            MessagesPayload::MessageLink { .. } => {}
            // M2: handled by the driver before `apply` for `getFullRichMessage`
            // and draft rich AI methods; `translateRichMessage`,
            // `translateMessageRichMessage`, and `fixRecognizedRichMessageWithAi`
            // settle strictly by `RequestId` here.
            MessagesPayload::RichMessage { rich } => match pending {
                Some(p)
                    if p.purpose == RequestPurpose::Messages(MessagesPurpose::TranslateRichJob) =>
                {
                    self.finish_translation(p.id, Translation::DoneRich(rich));
                }
                Some(p)
                    if p.purpose
                        == RequestPurpose::Messages(MessagesPurpose::AiCompose(
                            AiComposePurpose::FixRecognizedRichMessage,
                        )) =>
                {
                    if let Some(chat) = p.chat_id {
                        self.messages.ai_answers.push(AiAnswer {
                            request: p.id,
                            window: p.asked_in.chat(),
                            chat,
                            result: super::AiResult::Blocks(
                                rich,
                                "AI cleaned up recognized speech",
                            ),
                        });
                    }
                }
                _ => {}
            },
            // MED4: `webPageInstantView` — captured by the driver before
            // `apply` into `Session::instant_view` (success) or
            // `MessagesState::instant_view_fallbacks` (error); nothing to
            // reduce here.
            MessagesPayload::WebPageInstantView { .. } => {}
            // MED4b: `linkPreview` (`getLinkPreview` answer) — captured
            // by the driver before `apply` into
            // `Session::composer_previews`; nothing to reduce here.
            MessagesPayload::LinkPreview { .. } => {}
            // M1 fix-up: `getMessageProperties` returns
            // `messageProperties`. The driver gates the chained
            // `getMessageLink` on `can_get_link` before `apply` takes
            // the pending request; nothing to reduce here.
            MessagesPayload::PollOptionProperties(properties) => {
                if let Some(RequestPurpose::Messages(MessagesPurpose::GetPollOptionProperties {
                    chat_id,
                    message_id,
                    option_key,
                })) = pending.map(|p| p.purpose)
                    && let Some(menu) = self.messages.poll_option_menu.as_mut()
                    && menu.chat_id == chat_id
                    && menu.message_id == message_id
                    && poll_option_key(&menu.option_id) == option_key
                {
                    menu.properties.answered(pending.map(|p| p.id), properties);
                }
            }
            MessagesPayload::MessageProperties(actions) => match pending.map(|p| p.purpose) {
                Some(RequestPurpose::Messages(MessagesPurpose::GetMessageMenuActions {
                    chat_id,
                    message_id,
                })) => {
                    let landed = pending.is_some_and(|p| {
                        self.messages
                            .menu_actions
                            .answered(chat_id, message_id, p.id, actions)
                    });
                    // A ticked gallery row learns its answer as it lands.
                    if landed {
                        self.media
                            .shared_media
                            .refresh_from_answer(Some((chat_id, message_id, actions)));
                    }
                }
                Some(RequestPurpose::Messages(MessagesPurpose::GetSharingProtection {
                    ..
                })) => {
                    if let Some(pending) = pending {
                        self.groups
                            .private_sharing
                            .answered(pending.id, actions.has_protected_content_by_other_user);
                    }
                }
                _ => {}
            },
        }
    }
}

/// The still thumbnail of a video, GIF or round video.
fn still_thumb(content: &MessageContent) -> Option<FileId> {
    match content {
        MessageContent::Video(video) => video.still_thumb(),
        MessageContent::Animation(animation) => animation.still_thumb(),
        MessageContent::VideoNote(note) => note.thumb_file_id(),
        _ => None,
    }
}
