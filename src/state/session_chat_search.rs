//! In-chat search.
use super::*;

impl Session {
    /// Resolve a hit: already loaded, tombstoned/deleted, or needs `getChatHistory` around.
    pub fn begin_chat_search_jump(&mut self, message_id: MessageId) -> ChatSearchJumpNeed {
        self.begin_jump(message_id, JumpLanding::Message)
    }

    /// The jump of [`Self::begin_chat_search_jump`], landing as `then`
    /// once the window around `message_id` is loaded.
    pub(crate) fn begin_jump(
        &mut self,
        message_id: MessageId,
        then: JumpLanding,
    ) -> ChatSearchJumpNeed {
        self.search.chat_search.jump_serial += 1;
        let Some(chat_id) = self.search.chat_search.chat_id().or(self.open_chat_id()) else {
            self.search.chat_search.jump = ChatSearchJump::Missing { message_id };
            return ChatSearchJumpNeed::Missing;
        };
        self.search.chat_search.select_message(message_id);
        let history = self.history_entry(chat_id);
        if history.is_tombstone(message_id) {
            self.search.chat_search.jump = ChatSearchJump::Missing { message_id };
            return ChatSearchJumpNeed::Missing;
        }
        if history.contains(message_id) {
            self.search.chat_search.jump = ChatSearchJump::Ready { message_id };
            return ChatSearchJumpNeed::AlreadyReady;
        }
        // The target is outside the loaded window: replace the window
        // instead of dropping a disconnected slice into it, then ask for the
        // page around the target under the epoch of the new window.
        self.reset_history_window(chat_id);
        let request = self.request_history_around(chat_id, message_id);
        self.search.chat_search.jump = ChatSearchJump::Loading {
            request,
            message_id,
            then,
        };
        ChatSearchJumpNeed::LoadAround { request, chat_id }
    }

    pub fn apply_local_chat_search_filter(&mut self, query: &str) {
        let Some(chat_id) = self.open_chat_id() else {
            return;
        };
        if !self.search.chat_search.is_open() {
            self.search.chat_search.open_for(chat_id);
        }
        let trimmed = query.trim();
        if trimmed.is_empty() {
            self.search.chat_search.clear_query();
            return;
        }
        self.search.chat_search.begin_query(trimmed);
        let needle = trimmed.to_lowercase();
        let hits: Vec<SearchMessageHit> = self
            .histories
            .get(&chat_id.0)
            .map(|history| {
                history
                    .ordered()
                    .into_iter()
                    .rev()
                    .filter(|message| message.content.preview().to_lowercase().contains(&needle))
                    .map(|message| SearchMessageHit {
                        sender: message.sender,
                        chat_id: message.chat_id,
                        message_id: message.id,
                        preview: effective_preview(message),
                        is_outgoing: message.is_outgoing,
                        content: message.content.clone(),
                        author_signature: message.author_signature.clone(),
                        reply_to: message.reply_to.clone(),
                        forward_info: message.forward_info.clone(),
                        extras: message.extras.clone(),
                        interaction_info: message.interaction_info.clone(),
                        is_pinned: message.is_pinned,
                        media_album_id: message.media_album_id,
                        reply_markup: message.reply_markup.clone(),
                        self_destruct: message.self_destruct,
                        auto_delete: message.auto_delete,
                        date: message.date,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let total = hits.len() as i32;
        self.search
            .chat_search
            .accept_hits(hits, total, MessageId(0), false);
        if let Some(id) = self
            .search
            .chat_search
            .selected_hit()
            .map(|hit| hit.message_id)
        {
            let _ = self.begin_chat_search_jump(id);
        }
    }

    /// Newest pinned message in the open chat's loaded history.
    pub fn open_chat_pinned_message(&self) -> Option<&HistoryMessage> {
        let chat_id = self.open_chat_id()?;
        self.histories.get(&chat_id.0)?.newest_pinned()
    }

    /// Insert a found message into that chat's history so open-chat can show it
    /// without a separate history pagination scheme.
    pub fn promote_search_message(&mut self, chat_id: ChatId, message_id: MessageId) {
        let Some(hit) = self
            .search
            .search
            .messages
            .iter()
            .find(|hit| hit.chat_id == chat_id && hit.message_id == message_id)
            .cloned()
        else {
            return;
        };
        let row = hit.into_history();
        self.index_poll(&row);
        self.history_entry(chat_id).upsert(row);
    }

    /// Display title for `chat`, showing the localized "Saved Messages"
    /// label for the self chat (TDLib stores the user's profile name in
    /// `chat.title`).
    pub fn chat_display_title(&self, chat: &ChatSummary) -> String {
        if self.is_saved_messages(chat.id) {
            crate::lang::tr(crate::lang::keys::SAVED_MESSAGES).to_string()
        } else {
            chat.title.clone()
        }
    }

    /// Display title for `chat_id`, falling back to `"Saved Messages"` for the
    /// self chat even before its `chat` object is loaded, or `"chat <id>"`.
    pub fn chat_title_for_id(&self, chat_id: ChatId) -> String {
        if self.is_saved_messages(chat_id) {
            return crate::lang::tr(crate::lang::keys::SAVED_MESSAGES).to_string();
        }
        self.chats
            .get(&chat_id.0)
            .map(|chat| chat.title.clone())
            .unwrap_or_else(|| format!("chat {}", chat_id.0))
    }

    /// Whether `query` matches Saved Messages by its English name, the active
    /// translation, or the signed-in user's own name or usernames.
    pub fn saved_messages_matches_query(&self, query: &str) -> bool {
        let Some(my_id) = self.my_user_id else {
            return false;
        };
        let trimmed = query.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('$') {
            return false;
        }
        let query_words = search_words(trimmed.trim_start_matches('@'));
        if query_words.is_empty() {
            return false;
        }
        let mut indexed_words = Vec::new();
        indexed_words.extend(search_words(crate::lang::english(
            crate::lang::keys::SAVED_MESSAGES,
        )));
        indexed_words.extend(search_words(crate::lang::tr(
            crate::lang::keys::SAVED_MESSAGES,
        )));
        if let Some(chat) = self.chats.get(&my_id) {
            indexed_words.extend(search_words(&chat.title));
        }
        if let Some(user) = self.users.get(&my_id) {
            indexed_words.extend(search_words(&user.first_name));
            indexed_words.extend(search_words(&user.last_name));
            indexed_words.extend(search_words(&user.username));
            for username in &user.active_usernames {
                indexed_words.extend(search_words(username));
            }
        }
        query_words
            .iter()
            .all(|q| indexed_words.iter().any(|w| w.starts_with(q)))
    }

    /// Whether the current global search filters allow Saved Messages.
    pub(crate) fn saved_messages_allowed_in_global_search(&self) -> bool {
        let Some(my_id) = self.my_user_id else {
            return false;
        };
        !self.search.search.is_recents()
            && self.search.search.community_filter.is_none()
            && self.search.search.filters.scope() == crate::search_filters::SearchScope::MyMessages
            && matches!(
                self.search.search.filters.chat_type(),
                crate::search_filters::SearchChatType::All
                    | crate::search_filters::SearchChatType::Private
            )
            && (!self.search.search.filters.archived
                || self.chats.get(&my_id).is_some_and(|chat| chat.in_archive()))
    }

    /// Record a `searchChats` answer, prepending Saved Messages when the query
    /// matches it and the active global search filters allow a private self
    /// chat (TDLib indexes only the user's name, not "Saved Messages").
    pub(crate) fn accept_global_search_chats(&mut self, mut chat_ids: Vec<ChatId>) {
        if self.saved_messages_allowed_in_global_search()
            && self.saved_messages_matches_query(&self.search.search.query)
            && let Some(my_id) = self.my_user_id
        {
            let saved_id = ChatId(my_id);
            if !chat_ids.contains(&saved_id) {
                chat_ids.insert(0, saved_id);
            }
        }
        self.search.search.accept_chats(chat_ids, false);
    }

    /// Main-list chats matching `query` (case-insensitive), plus Saved Messages
    /// (even when archived or not yet positioned in the main list) when `query`
    /// matches its localized title, English title, or the user's name/username.
    pub fn local_search_chats(&self, query: &str) -> Vec<&ChatSummary> {
        let trimmed = query.trim();
        let needle = trimmed.to_lowercase();
        let saved_match = !trimmed.is_empty() && self.saved_messages_matches_query(trimmed);
        let mut result: Vec<&ChatSummary> = self
            .ordered_chats()
            .into_iter()
            .filter(|chat| {
                needle.is_empty()
                    || chat.title.to_lowercase().contains(&needle)
                    || (saved_match && self.is_saved_messages(chat.id))
            })
            .collect();
        if saved_match
            && let Some(my_id) = self.my_user_id
            && let Some(saved) = self.chats.get(&my_id)
            && !result.iter().any(|chat| chat.id == saved.id)
        {
            result.insert(0, saved);
        }
        result
    }

    pub fn apply_local_search_filter(&mut self, query: &str) {
        if query.trim().is_empty() {
            self.search.search.begin_recents();
        } else {
            self.search.search.begin_query(query);
        }
        let chat_ids: Vec<ChatId> = if query.trim().is_empty() {
            Vec::new()
        } else {
            let allow_saved = self.saved_messages_allowed_in_global_search();
            let mut ids: Vec<ChatId> = self
                .local_search_chats(query)
                .into_iter()
                .filter(|chat| allow_saved || !self.is_saved_messages(chat.id))
                .map(|chat| chat.id)
                .collect();
            if allow_saved
                && self.saved_messages_matches_query(query)
                && let Some(my_id) = self.my_user_id
            {
                let saved_id = ChatId(my_id);
                if !ids.contains(&saved_id) {
                    ids.insert(0, saved_id);
                }
            }
            ids
        };
        // Nothing is asked of TDLib: all three requests count as answered,
        // so the derived status settles at once.
        self.search.search.accept_chats(chat_ids, false);
        self.search.search.accept_messages(Vec::new(), false);
        self.search.search.accept_public_chats(Vec::new(), false);
    }

    pub fn begin_close(&mut self) {
        // A close asked for now replaces a `logOut` stage: a refusal of it
        // no longer undoes the close.
        self.shutdown = ShutdownPhase::CloseRequested;
    }

    /// The refusal of a `logOut`, once: the session is running again and
    /// the UI says why.
    pub fn take_logout_refusal(&mut self) -> Option<TdError> {
        let ShutdownPhase::LogoutRefused(err) = &self.shutdown else {
            return None;
        };
        let err = err.clone();
        self.shutdown = ShutdownPhase::Active;
        Some(err)
    }

    /// `logOut` went out as `request`: the account's other requests settle
    /// and its generation moves on, while `request` itself stays under the
    /// new generation so TDLib's answer to it still lands.
    pub fn logout_sent(&mut self, request: RequestId) {
        let sent = self.requests.take(request);
        self.begin_logout();
        self.shutdown = ShutdownPhase::LogoutRequested(request);
        if let Some(mut sent) = sent {
            sent.account_generation = self.account_generation;
            self.requests.readmit(sent);
        }
    }

    pub fn begin_logout(&mut self) {
        self.settings.account_export = None;
        self.settings.chat_export = None;
        self.settings.rich_html_exports.clear();
        self.settle_account_requests();
        self.account_generation.bump();
        self.shutdown = ShutdownPhase::CloseRequested;
    }
}

/// The history row of `message`. `pending`: it answers this app's own send
/// request; TDLib also marks a message this app is still sending in
/// `updateNewMessage` and history pages.
pub(crate) fn history_message(message: ParsedMessage, pending: bool) -> HistoryMessage {
    use crate::telegram::envelope::MessageSendState;
    let send = match message.send_state {
        MessageSendState::Failed { can_retry } => SendState::Failed { can_retry },
        MessageSendState::Pending => SendState::Unconfirmed,
        MessageSendState::Sent if pending => SendState::Unconfirmed,
        MessageSendState::Sent => SendState::Delivered,
    };
    HistoryMessage {
        sender: message.sender,
        id: message.id,
        chat_id: message.chat_id,
        is_outgoing: message.is_outgoing,
        date: message.date,
        content: message.content,
        send,
        reply_to: message.reply_to,
        forward_info: message.forward_info,
        extras: message.extras,
        interaction_info: message.interaction_info,
        is_pinned: message.is_pinned,
        media_album_id: message.media_album_id,
        reply_markup: message.reply_markup,
        self_destruct: message.self_destruct,
        auto_delete: message.auto_delete,
        author_signature: message.author_signature,
        ephemeral: message.ephemeral,
    }
}

fn search_words(text: &str) -> Vec<String> {
    use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
    let mut words = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        if c.general_category() == GeneralCategory::NonspacingMark {
            continue;
        }
        if c.is_alphanumeric() {
            current.extend(c.to_lowercase());
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}
