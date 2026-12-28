//! Update application: auth, positions, message upserts.
use super::*;

impl Session {
    pub(crate) fn set_auth(&mut self, state: AuthorizationState) {
        if self.auth != state {
            self.requests.invalidate_auth();
            // Download requests were dropped and files may be cleared
            // below: every avatar gets one fresh look.
            self.media.avatar_due = AvatarDue::Everything;
        }
        if matches!(
            state,
            AuthorizationState::LoggingOut
                | AuthorizationState::Closing
                | AuthorizationState::Closed
        ) {
            self.settings.account_export = None;
            self.settings.chat_export = None;
            self.settings.rich_html_exports.clear();
        }
        // List paging belongs to one authorization. TDLib only leaves Ready
        // through LoggingOut / Closing / Closed, so a later Ready (another
        // login in this Session) must page every list from the start; the
        // Ready entry resets too in case the leaving state was missed.
        let entering_ready =
            matches!(state, AuthorizationState::Ready) && self.auth != AuthorizationState::Ready;
        if entering_ready
            || matches!(
                state,
                AuthorizationState::LoggingOut | AuthorizationState::Closed
            )
        {
            self.chat_list.main_paging = ListPaging::More;
            self.chat_list.archive_paging = ListPaging::More;
            self.chat_list.folder_paging.clear();
        }
        if matches!(state, AuthorizationState::Closed) {
            self.shutdown = ShutdownPhase::Closed;
            self.settle_account_requests();
            self.account_generation.bump();
            self.media.files.clear();
            self.media.originals.clear();
            self.media.downloads.clear();
            self.media.folder_saves.clear();
            self.media.download_extras.clear();
            self.search.search.close();
            self.search.chat_search.close();
            self.chats_state.chat_message_sender.clear();
            self.chats_state.send_as_options.clear();
            self.messages.share_search = ShareSearch::default();
            self.calls.add_people_search = ShareSearch::default();
            self.calls.clear_invite_results();
            self.calls.packet_recovery_model.reset();
            self.messages.forwards.clear();
            self.messages.draft_saves.clear();
            self.messages.own_draft_dates.clear();
            self.newsfeed.reset();
            self.auth_state.login_email_requirement = LoginEmailRequirement::Unknown;
            self.auth_state.incoming_oauth = None;
            self.auth_state.oauth.clear();
        }
        if matches!(state, AuthorizationState::LoggingOut) {
            self.settle_account_requests();
            self.media.folder_saves.clear_persisted();
            self.calls.add_people_search = ShareSearch::default();
            self.calls.clear_invite_results();
            self.calls.packet_recovery_model.reset();
            self.search.search.close();
            self.search.chat_search.close();
            self.messages.forwards.forget_flights();
            self.auth_state.login_email_requirement = LoginEmailRequirement::Unknown;
            self.auth_state.incoming_oauth = None;
            self.auth_state.oauth.clear();
        }
        if matches!(state, AuthorizationState::Closing) {
            self.shutdown = ShutdownPhase::WaitingClosed;
        }
        if matches!(
            state,
            AuthorizationState::WaitPhoneNumber
                | AuthorizationState::WaitPremiumPurchase { .. }
                | AuthorizationState::WaitEmailAddress
                | AuthorizationState::WaitEmailCode { .. }
                | AuthorizationState::WaitCode { .. }
                | AuthorizationState::WaitOtherDeviceConfirmation { .. }
                | AuthorizationState::WaitRegistration { .. }
                | AuthorizationState::WaitPassword { .. }
        ) {
            // TDLib asks for these only of a client that is not signed in.
            self.sign_in_origin = crate::account_data::SignInOrigin::Fresh;
        }
        if !matches!(state, AuthorizationState::WaitPassword { .. }) {
            self.cancel_password_recovery();
        }
        if !matches!(
            state,
            AuthorizationState::WaitPhoneNumber
                | AuthorizationState::WaitOtherDeviceConfirmation { .. }
        ) {
            // The passkey link lives on the QR screen only.
            self.settings.passkeys.login.leave_sign_in();
        }
        self.auth = state;
        self.auth_view = view_for(&self.auth);
        self.auth_state.last_auth_error = None;
    }

    pub(crate) fn apply_position_fields(&mut self, pos: ChatPositionUpdate) {
        // A position on one list is not an eviction from the other.
        // A single `updateChatPosition` updates only that list. A full
        // `updateChatLastMessage` positions set replaces both memberships.
        let chat = self
            .chats
            .entry(pos.chat_id.0)
            .or_insert_with(|| placeholder_chat(pos.chat_id));
        match pos.list {
            ChatList::Main => {
                match pos.promotion.filter(|_| pos.order != 0) {
                    Some(promotion) => {
                        self.chat_list
                            .promoted_chats
                            .insert(pos.chat_id.0, promotion);
                    }
                    None => {
                        self.chat_list.promoted_chats.remove(&pos.chat_id.0);
                    }
                }
                let before = chat.main.map(|position| position.order);
                chat.main = (pos.order != 0).then_some(ListPosition {
                    order: pos.order,
                    is_pinned: pos.is_pinned,
                });
                if before != chat.main.map(|position| position.order) {
                    self.chat_order_sync.moved.insert(pos.chat_id.0);
                }
            }
            ChatList::Archive => {
                let before = chat.archive.map(|position| position.order);
                chat.archive = (pos.order != 0).then_some(ListPosition {
                    order: pos.order,
                    is_pinned: pos.is_pinned,
                });
                if before != chat.archive.map(|position| position.order) {
                    self.chat_order_sync.moved.insert(pos.chat_id.0);
                }
            }
            // Phase 7.1: folder membership is positional, like Main/Archive.
            // `getChatListsToAddChat` is *not* folder membership — it lists
            // chat lists a chat can be added to for `addChatToList`.
            ChatList::Folder(folder_id) => {
                let previous = if pos.order == 0 {
                    chat.folder_positions.remove(&folder_id)
                } else {
                    chat.folder_positions.insert(folder_id, pos.order)
                };
                if previous != Some(pos.order).filter(|order| *order != 0) {
                    self.chat_order_sync.folder_orders.invalidate(folder_id);
                }
            }
            ChatList::Unknown => {}
        }
    }

    pub(crate) fn replace_main_list_from_positions(
        &mut self,
        chat_id: ChatId,
        positions: &[ChatPositionUpdate],
    ) {
        match positions
            .iter()
            .find(|pos| pos.list == ChatList::Main)
            .cloned()
        {
            Some(pos) => self.apply_position_fields(pos),
            None => {
                self.chat_list.promoted_chats.remove(&chat_id.0);
                if let Some(chat) = self.chats.get_mut(&chat_id.0)
                    && chat.main.take().is_some()
                {
                    self.chat_order_sync.moved.insert(chat_id.0);
                }
            }
        }
        match positions
            .iter()
            .find(|pos| pos.list == ChatList::Archive)
            .cloned()
        {
            Some(pos) => self.apply_position_fields(pos),
            None => {
                if let Some(chat) = self.chats.get_mut(&chat_id.0)
                    && chat.archive.take().is_some()
                {
                    self.chat_order_sync.moved.insert(chat_id.0);
                }
            }
        }
        // Folder positions are a full set too: drop folder ids that are no
        // longer present, then apply the ones that are.
        let folder_ids: HashSet<i32> = positions
            .iter()
            .filter_map(|pos| match pos.list {
                ChatList::Folder(id) => Some(id),
                _ => None,
            })
            .collect();
        if let Some(chat) = self.chats.get_mut(&chat_id.0) {
            let folder_orders = &mut self.chat_order_sync.folder_orders;
            chat.folder_positions.retain(|id, _| {
                let kept = folder_ids.contains(id);
                if !kept {
                    folder_orders.invalidate(*id);
                }
                kept
            });
        }
        for pos in positions {
            if matches!(pos.list, ChatList::Folder(_)) {
                self.apply_position_fields(pos.clone());
            }
        }
    }

    pub(crate) fn upsert_message(&mut self, message: ParsedMessage, pending: bool) {
        self.remember_message_files(&message.files);
        // A scheduled send is not in the chat yet: it lives in the
        // scheduled list until TDLib sends it at its time (tdesktop keeps
        // it out of the history too).
        if message.scheduling_state.is_some() {
            self.messages.scheduled_messages.upsert(message);
            return;
        }
        self.note_message_effect(&message, pending);
        self.note_unread_reactions(&message);
        let chat_id = message.chat_id;
        // Slice bots-games: remember games seen in a bot's chat so the bot
        // info panel can offer to send them. Keyed by the chat's bot user
        // id — only short names TDLib actually delivered are cached, so
        // `inputMessageGame` never gets an invented short name.
        if let MessageContent::Game(game) = &message.content
            && !game.short_name.is_empty()
            && let Some(bot_id) = self.bot_user_id_for_chat(chat_id)
        {
            let games = self.bots.bot_games.entry(bot_id).or_default();
            if !games.iter().any(|g| g.short_name == game.short_name) {
                games.push(GameInfo {
                    short_name: game.short_name.clone(),
                    title: game.title.clone(),
                });
            }
        }
        if self.outside_open_direct_topic(chat_id, message.extras.direct_messages_topic_id()) {
            return;
        }
        let topic_id = message.topic_id();
        let row = history_message(message, pending);
        self.index_poll(&row);
        let history = self.history_entry(chat_id);
        history.upsert(row.clone());
        if !self.chat_is_shown(chat_id) {
            if self.chat_history_in_use(chat_id) || self.history_pruning.release_pending(chat_id) {
                self.trim_history_window(chat_id, WindowEnd::Oldest);
            } else {
                self.note_closed_chat_update(chat_id);
            }
        }
        // Parity slice 4: a message addressed to a forum topic also lands
        // in that topic's history when the topic is loaded (the topic view
        // reads `topic_histories`, never the chat's main history). Missing
        // entries are left alone so the paging cursor stays fetch-owned.
        if let Some(topic_id) = topic_id {
            self.note_live_topic_message(chat_id, topic_id, row);
        }
    }

    /// Apply `edit` to every loaded copy of one message: the row in the
    /// chat's main history, the row in any loaded forum-topic history of
    /// that chat (the topic view reads `topic_histories` only, and
    /// per-message updates carry no topic id), and the rows of every
    /// window's comment thread and Saved Messages views. Returns whether
    /// any copy was found.
    pub(crate) fn edit_loaded_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        mut edit: impl FnMut(&mut HistoryMessage),
    ) -> bool {
        let mut found = false;
        if let Some(message) = self
            .histories
            .get_mut(&chat_id.0)
            .and_then(|history| history.messages.get_mut(&message_id.0))
        {
            edit(message);
            found = true;
        }
        for ((topic_chat_id, _), topic) in self.threads.topic_histories.iter_mut() {
            if *topic_chat_id == chat_id.0
                && let Some(message) = topic.messages.get_mut(&message_id.0)
            {
                edit(message);
                found = true;
            }
        }
        self.in_every_view(|session| {
            found |= session.edit_view_copy(chat_id, message_id, &mut edit);
        });
        // A reply's original fetched with getRepliedMessage, kept beside the
        // histories: its strip shows the edit too. Not counted as loaded.
        for target in self.messages.reply_targets.values_mut() {
            if let ReplyTarget::Loaded(message) = target
                && message.chat_id == chat_id
                && message.id == message_id
            {
                edit(message);
            }
        }
        // The copy fetched for the composer's reply bar shows an edit too.
        if let Some(message) = self
            .messages
            .composer_reply_fetch
            .loaded_mut((chat_id.0, message_id.0))
        {
            edit(message);
        }
        found
    }

    /// Record a loaded poll row in `poll_messages` (see `apply_update_poll`).
    pub(crate) fn index_poll(&mut self, message: &HistoryMessage) {
        self.index_poll_content(message.chat_id, message.id, &message.content);
    }

    /// [`Self::index_poll`] for a message not yet made a row.
    pub(crate) fn index_poll_parsed(&mut self, message: &ParsedMessage) {
        self.index_poll_content(message.chat_id, message.id, &message.content);
    }

    fn index_poll_content(&mut self, chat_id: ChatId, id: MessageId, content: &MessageContent) {
        if let MessageContent::Poll(content) = content {
            self.messages
                .poll_messages
                .entry(content.poll.id)
                .or_default()
                .insert((chat_id.0, id.0));
        }
    }

    pub(crate) fn remember_files(&mut self, files: &[ParsedFile]) {
        for file in files {
            // Nested message files can still be idle while a download is in flight.
            self.upsert_file(file.clone(), false);
        }
    }
}
