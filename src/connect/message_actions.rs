//! Connect driver: reactions, pins, links, instant view.
use super::*;
use crate::ids::{ChatId, MessageId, RequestId, TopicId};
use crate::settings::InstantViewMode;
use crate::state::MessagesPurpose;
use crate::state::fetch::Fetch;
use crate::state::{RequestPurpose, UnreadJumpKind};
use crate::telegram::requests::{
    add_message_reaction, get_link_preview, get_message_link, get_message_properties,
    get_replied_message, get_web_page_instant_view, pin_chat_message, read_all_chat_markers,
    remove_message_reaction, search_chat_messages, search_messages_filter_json, stop_live_location,
    unpin_all_chat_messages, unpin_chat_message,
};

impl<S: JsonSender> ConnectDriver<S> {
    /// Ask TDLib for the replied-to message of every open-chat row whose
    /// original is outside the loaded window (`getRepliedMessage`, like
    /// tdesktop `HistoryItem::requestReply`). The answers land in
    /// `Session::reply_targets` and the strips fill in on the next frame.
    pub fn maybe_fetch_replied_messages(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        for (chat_id, message_id) in self.session.reply_fetch_candidates() {
            let extra = self.session.begin_reply_fetch(chat_id, message_id);
            if let Err(err) = self
                .sender
                .send_json(&get_replied_message(extra, chat_id, message_id))
            {
                self.session.cancel_reply_fetch(extra);
                return Err(err);
            }
        }
        // The stories replied to: their picture fills the strip. `get_story`
        // skips cached and in-flight ones and those waiting out a failure,
        // so only a story actually asked for counts as attempted.
        let now = crate::clock::Instant::now();
        for (chat_id, story_id) in self.session.reply_story_candidates(now) {
            self.get_story(chat_id, story_id)?;
        }
        Ok(())
    }

    /// Ask TDLib for the message the composer's reply bar points at when it
    /// is not in memory (`getMessage`; tdesktop `FieldHeader` requests the
    /// replied-to item the same way). The answer lands in
    /// `MessagesState::composer_reply_fetch`. Returns whether a request was
    /// sent.
    pub fn fetch_composer_reply_target(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<bool, ConnectSendError> {
        if !self.chats_path_active()
            || !self
                .session
                .composer_reply_fetch_wanted(chat_id, message_id)
        {
            return Ok(false);
        }
        let extra = self.session.request(
            RequestPurpose::Messages(MessagesPurpose::GetComposerReplyTarget {
                chat_id,
                message_id,
            }),
            Some(chat_id),
        );
        self.session
            .begin_composer_reply_fetch(chat_id, message_id, extra);
        if let Err(err) = self
            .sender
            .send_json(&crate::telegram::requests::get_message(
                extra, chat_id, message_id,
            ))
        {
            self.session.requests.take(extra);
            self.session
                .fail_composer_reply_fetch(chat_id, message_id, extra);
            return Err(err);
        }
        Ok(true)
    }

    /// Add an emoji reaction (tdesktop InlineList / Unigram ReactionButton).
    /// `is_big: false`, `update_recent_reactions: true` — official picker click.
    pub fn add_message_reaction(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        emoji: &str,
    ) -> Result<RequestId, ConnectSendError> {
        self.send_message_reaction(chat_id, message_id, emoji, false)
    }

    /// Remove the current user's chosen emoji reaction.
    pub fn remove_message_reaction(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        emoji: &str,
    ) -> Result<RequestId, ConnectSendError> {
        self.send_message_reaction(chat_id, message_id, emoji, true)
    }

    /// Chip / picker toggle: chosen → `removeMessageReaction`, else add.
    pub fn toggle_message_reaction(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        emoji: &str,
    ) -> Result<RequestId, ConnectSendError> {
        let chosen = self
            .session
            .loaded_message(chat_id, message_id)
            .is_some_and(|message| message.chosen_emoji(emoji));
        self.send_message_reaction(chat_id, message_id, emoji, chosen)
    }

    fn send_message_reaction(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        emoji: &str,
        remove: bool,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if emoji.trim().is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supported = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(message) = self.session.loaded_message(chat_id, message_id) else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if !self.session.can_react_to(message) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = if remove {
            RequestPurpose::RemoveMessageReaction
        } else {
            RequestPurpose::AddMessageReaction
        };
        let extra = self.session.request(purpose, Some(chat_id));
        let json = if remove {
            remove_message_reaction(extra, chat_id, message_id, emoji)
        } else {
            add_message_reaction(extra, chat_id, message_id, emoji, false, true)
        };
        match self.sender.send_json(&json) {
            Ok(()) => {
                self.session.set_own_reaction_for(
                    extra,
                    chat_id,
                    message_id,
                    &crate::telegram::envelope::ReactionType::emoji(emoji),
                    !remove,
                );
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Pin a history message (tdesktop / Unigram Pin). `silent` maps to
    /// `pinChatMessage.disable_notification` (TDLib 1.8.67 line 13559);
    /// `only_for_self` stays false.
    pub fn pin_chat_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        silent: bool,
    ) -> Result<RequestId, ConnectSendError> {
        self.send_pin_chat_message(chat_id, message_id, false, silent, false)
    }

    /// Pin from the pin box: `silent` is "Notify all members" off,
    /// `only_for_self` is "Also pin for {user}" off.
    pub fn pin_chat_message_with(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        silent: bool,
        only_for_self: bool,
    ) -> Result<RequestId, ConnectSendError> {
        self.send_pin_chat_message(chat_id, message_id, false, silent, only_for_self)
    }

    /// Unpin one pinned message (tdesktop PinnedBar cancel / Unpin).
    pub fn unpin_chat_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        self.send_pin_chat_message(chat_id, message_id, true, false, false)
    }

    /// Toggle pin for an already-sent message.
    pub fn toggle_pin_chat_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        let pinned = self
            .session
            .loaded_message(chat_id, message_id)
            .is_some_and(|message| message.is_pinned);
        self.send_pin_chat_message(chat_id, message_id, pinned, false, false)
    }

    fn send_pin_chat_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        unpin: bool,
        silent: bool,
        only_for_self: bool,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supported = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(message) = self.session.pinned_message(chat_id, message_id) else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if !message.can_pin() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = if unpin {
            RequestPurpose::UnpinChatMessage
        } else {
            RequestPurpose::PinChatMessage
        };
        let extra = self.session.request(purpose, Some(chat_id));
        let json = if unpin {
            unpin_chat_message(extra, chat_id, message_id)
        } else {
            pin_chat_message(extra, chat_id, message_id, silent, only_for_self)
        };
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// M1: unpin every pinned message in a chat (tdesktop pinned-bar menu /
    /// context action; TDLib 1.8.67 `schema/td_api.tl:13565`).
    /// Fetch the chat's pinned messages (newest first) for the pinned bar
    /// — `searchChatMessages` with `searchMessagesFilterPinned`. One
    /// request per chat at a time.
    pub fn fetch_pinned_messages(&mut self, chat_id: ChatId) -> Result<(), ConnectSendError> {
        let purpose = RequestPurpose::GetPinnedMessages;
        let topic = self.session.pinned_topic(chat_id);
        if self
            .session
            .pinned_fetch(chat_id)
            .is_some_and(Fetch::is_loading)
        {
            return Ok(());
        }
        let extra = self.session.request_in_topic(purpose, chat_id, topic);
        let json = search_chat_messages(
            extra,
            chat_id,
            &topic,
            "",
            MessageId(0),
            0,
            100,
            Some(search_messages_filter_json("searchMessagesFilterPinned")),
        );
        let fetch = self
            .session
            .messages
            .pinned_messages
            .entry((chat_id.0, topic))
            .or_default();
        fetch.begin_with(extra);
        if let Err(err) = self.sender.send_json(&json) {
            self.session.requests.take(extra);
            self.session
                .messages
                .pinned_messages
                .entry((chat_id.0, topic))
                .or_default()
                .fail("could not send the pinned messages request");
            return Err(err);
        }
        Ok(())
    }

    /// Fetch the next older page of pinned messages for `chat_id` when
    /// `PinnedOlder::More` holds a cursor. Does NOT auto-retry `Failed`
    /// (use [`Self::retry_more_pinned_messages`] for an explicit Retry click).
    /// Returns `Ok(true)` if a request was sent.
    pub fn fetch_more_pinned_messages(
        &mut self,
        chat_id: ChatId,
    ) -> Result<bool, ConnectSendError> {
        self.send_more_pinned_messages(chat_id, false)
    }

    /// Explicitly retry a failed older-page pinned messages request.
    /// Returns `Ok(true)` if a request was sent.
    pub fn retry_more_pinned_messages(
        &mut self,
        chat_id: ChatId,
    ) -> Result<bool, ConnectSendError> {
        self.send_more_pinned_messages(chat_id, true)
    }

    fn send_more_pinned_messages(
        &mut self,
        chat_id: ChatId,
        allow_retry: bool,
    ) -> Result<bool, ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(false);
        }
        let topic = self.session.pinned_topic(chat_id);
        let cursor = {
            let Some(fetch) = self.session.pinned_fetch(chat_id) else {
                return Ok(false);
            };
            if fetch.is_loading() {
                return Ok(false);
            }
            let Some(cursor) = fetch.data().and_then(|page| {
                if allow_retry {
                    page.older.retry_cursor()
                } else {
                    page.older.auto_cursor()
                }
            }) else {
                return Ok(false);
            };
            cursor
        };
        let extra = self.session.request_in_topic(
            RequestPurpose::Messages(MessagesPurpose::GetPinnedMessagesMore),
            chat_id,
            topic,
        );
        let json = search_chat_messages(
            extra,
            chat_id,
            &topic,
            "",
            cursor,
            0,
            100,
            Some(search_messages_filter_json("searchMessagesFilterPinned")),
        );
        if let Some(page) = self
            .session
            .messages
            .pinned_messages
            .get_mut(&(chat_id.0, topic))
            .and_then(|fetch| fetch.data_mut())
        {
            if allow_retry {
                page.begin_older_retry(extra);
            } else {
                page.begin_older(extra);
            }
        }
        if let Err(err) = self.sender.send_json(&json) {
            self.session.requests.take(extra);
            if let Some(page) = self
                .session
                .messages
                .pinned_messages
                .get_mut(&(chat_id.0, topic))
                .and_then(|fetch| fetch.data_mut())
            {
                page.fail_older(extra);
            }
            return Err(err);
        }
        Ok(true)
    }

    /// The corner "@" / heart buttons (tdesktop `CornerButtons`): find the
    /// open chat's oldest unread mention or reaction. TDLib answers newest
    /// first, so the oldest of the page is taken when the answer lands and
    /// `ingest` jumps to it; viewing the row then reads it and TDLib
    /// lowers the chat's counter (`updateChatUnread*Count`).
    pub fn jump_to_unread_marker(&mut self, kind: UnreadJumpKind) -> Result<(), ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::Messages(MessagesPurpose::JumpToUnread { kind });
        // The window's own press is out already; the same chat in another
        // window asks for itself.
        let window = self.session.view_in_place();
        if let Some(asked) = self.session.search.jump_lookups.asked_in(window)
            && self.session.requests.get(asked).is_some_and(|pending| {
                pending.purpose == purpose && pending.chat_id == Some(chat_id)
            })
        {
            return Ok(());
        }
        // In a topic view the buttons count and walk that topic (Telegram
        // Desktop `ChatWidget::cornerButtonsThread`).
        let topic = self.session.corner_topic(chat_id);
        let extra = match topic {
            Some(topic) => self
                .session
                .request_for_topic(purpose, Some(chat_id), topic),
            None => self.session.request(purpose, Some(chat_id)),
        };
        let json = search_chat_messages(
            extra,
            chat_id,
            &topic.map_or(TopicId::None, |forum_topic_id| TopicId::Forum {
                forum_topic_id: forum_topic_id.into(),
            }),
            "",
            MessageId(0),
            0,
            100,
            Some(search_messages_filter_json(kind.filter_constructor())),
        );
        if let Err(err) = self.sender.send_json(&json) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.begin_jump_ask(extra);
        Ok(())
    }

    /// Corner button context menu "Mark all as read".
    pub fn read_all_unread_markers(
        &mut self,
        kind: UnreadJumpKind,
    ) -> Result<(), ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if let Some(topic) = self.session.corner_topic(chat_id) {
            return match kind {
                UnreadJumpKind::Mention => self.read_all_forum_topic_mentions(chat_id, topic),
                UnreadJumpKind::Reaction => self.read_all_forum_topic_reactions(chat_id, topic),
                UnreadJumpKind::PollVote => self.read_all_forum_topic_poll_votes(chat_id, topic),
            }
            .map(|_| ());
        }
        self.read_all_chat_unread_markers(chat_id, kind)
    }

    /// Chat row menu: mark every mention, reaction or poll vote of any
    /// chat (not only the open one) as read.
    pub fn read_all_chat_unread_markers(
        &mut self,
        chat_id: ChatId,
        kind: UnreadJumpKind,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Messages(MessagesPurpose::ReadAllUnreadMarkers { kind }),
            Some(chat_id),
        );
        let json = match kind {
            // B15: `readAllChatPollVotes` (schema 1.8.67, line 13308).
            UnreadJumpKind::PollVote => {
                crate::telegram::requests::read_all_chat_poll_votes(extra, chat_id)
            }
            _ => read_all_chat_markers(extra, chat_id, kind == UnreadJumpKind::Reaction),
        };
        if let Err(err) = self.sender.send_json(&json) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(())
    }

    /// "Stop sharing" on your own running live location
    /// (`editMessageLiveLocation` with a null location). The guard checks
    /// the message is an outgoing live location with time left; the
    /// message then updates through `updateMessageContent`.
    pub fn stop_live_location(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let running_share = self
            .session
            .sync
            .live_shares_at(crate::local_time::now_unix())
            .any(|share| share.chat_id == chat_id && share.message_id == message_id);
        let can_stop = running_share
            || self
                .session
                .loaded_message(chat_id, message_id)
                .filter(|message| !message.pending() && message.id.0 > 0)
                .is_some_and(|message| match &message.content {
                    crate::telegram::envelope::MessageContent::Location(location) => {
                        location.live.is_some_and(|live| {
                            live.can_stop_at(message.is_outgoing, crate::local_time::now_unix())
                        })
                    }
                    _ => false,
                });
        if !can_stop {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::StopLiveLocation, Some(chat_id));
        let json = stop_live_location(extra, chat_id, message_id);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// The pinned list the view in place shows (its topic's, else the
    /// chat's) is asked for when none is held, or a pin changed since. A
    /// refused ask is left to the next opening or pin.
    pub fn sync_shown_pins(&mut self) {
        let Some(chat_id) = self.session.open_chat_id() else {
            return;
        };
        if !self.chats_path_active() {
            return;
        }
        if self
            .session
            .pinned_fetch(chat_id)
            .is_none_or(|fetch| fetch.is_idle() || fetch.is_outdated())
        {
            let _ = self.fetch_pinned_messages(chat_id);
        }
    }

    /// "Unpin all" from the pinned bar or list: the open topic's pins when
    /// that is what they show, else the chat's.
    pub fn unpin_all_shown_messages(&mut self, chat_id: ChatId) -> Result<(), ConnectSendError> {
        match self.session.pinned_topic(chat_id) {
            TopicId::Forum { forum_topic_id } => {
                let topic =
                    i32::try_from(forum_topic_id).map_err(|_| ConnectSendError::InvalidRequest)?;
                self.unpin_all_forum_topic_messages(chat_id, topic)
                    .map(|_| ())
            }
            _ => self.unpin_all_chat_messages(chat_id).map(|_| ()),
        }
    }

    pub fn unpin_all_chat_messages(
        &mut self,
        chat_id: ChatId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supported = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::UnpinAllChatMessages, Some(chat_id));
        let json = unpin_all_chat_messages(extra, chat_id);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// M1: share a message link (tdesktop context menu "Copy Message Link").
    /// M1 fix-up: `getMessageLink` is only valid when
    /// `messageProperties.can_get_link` (schema 1.8.67 line 12056), so
    /// this sends `getMessageProperties` first; `ingest` chains to the
    /// actual `getMessageLink` only when the gate passes, and otherwise
    /// stashes `Session::message_link_error` for the UI status note.
    /// The parsed `messageLink.link` lands in
    /// `session.messages.message_link_result` for the UI to copy to the clipboard.
    pub fn get_message_link(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let message = self.session.loaded_message(chat_id, message_id);
        let Some(message) = message else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if message.pending() || message.id.0 <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Messages(MessagesPurpose::GetMessageLinkProperties {
                chat_id,
                message_id,
            }),
            Some(chat_id),
        );
        let json = get_message_properties(extra, chat_id, message_id);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// M1 fix-up: the second half of the "Share link" gate — sent from
    /// `ingest` only after `messageProperties.can_get_link` passed.
    pub(crate) fn send_message_link_request(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::GetMessageLink, Some(chat_id));
        let json = get_message_link(extra, chat_id, message_id);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// A failed `getWebPageInstantView` (TDLib 404: the page has no
    /// Instant View) as the link the asking window opens in the browser, like
    /// TGX. Taken before `apply` drops the pending request; `None` for any
    /// other envelope and for a window that closed since asking.
    pub(crate) fn take_instant_view_fallback(
        &mut self,
        envelope: &crate::telegram::envelope::Envelope,
    ) -> Option<crate::state::InstantViewFallback> {
        if !matches!(envelope.payload, crate::telegram::EnvelopePayload::Error(_)) {
            return None;
        }
        let id = envelope.extra?;
        let pending = self.session.requests.get(id)?;
        if pending.purpose != RequestPurpose::GetWebPageInstantView {
            return None;
        }
        let window = pending.asked_in.chat();
        let messages = &mut self.session.messages;
        let ask = messages.instant_view_requests.remove(&id)?;
        window
            .is_none_or(|chat| self.session.window_chats.contains(&chat))
            .then_some(crate::state::InstantViewFallback {
                window,
                url: ask.url,
                from_agent: ask.from_agent,
            })
    }

    /// MED4: outcome of an Instant View open attempt (TGX
    /// `TdlibUi.fetchInstantView` + browser fallback).
    pub fn open_instant_view(&mut self, url: &str) -> InstantViewOutcome {
        // Mode Off (or a send failure) means the caller opens the URL in
        // the browser directly — never a fake reader.
        if !matches!(
            self.session.settings.media_prefs.instant_view_mode,
            InstantViewMode::Telegram | InstantViewMode::All
        ) {
            return InstantViewOutcome::Browser;
        }
        let extra = self
            .session
            .request(RequestPurpose::GetWebPageInstantView, None);
        let json = get_web_page_instant_view(extra, url);
        match self.sender.send_json(&json) {
            Ok(()) => {
                self.session.messages.instant_view_requests.insert(
                    extra,
                    crate::state::InstantViewAsk {
                        url: url.to_string(),
                        from_agent: crate::agent::ui_driver::guard::injecting(),
                    },
                );
                InstantViewOutcome::Requested
            }
            Err(_) => {
                self.session.requests.take(extra);
                InstantViewOutcome::Browser
            }
        }
    }

    /// MED4b: `getLinkPreview` prefetch for the composer chip (TGX
    /// `LinkPreview.loadLinkPreview`: `GetLinkPreview(FormattedText(url),
    /// null)`). The UI debounces (schema: "Do not call this function too
    /// often"); the answer (or 404) lands in
    /// `Session::composer_previews` for the chip.
    pub fn request_composer_link_preview(&mut self, url: &str) -> Result<(), ConnectSendError> {
        let extra = self.session.request(RequestPurpose::GetLinkPreview, None);
        let json = get_link_preview(extra, url);
        match self.sender.send_json(&json) {
            Ok(()) => {
                // Loading state — the chip shows "Getting link info…"
                // (TGX `LinkPreview.isLoading`).
                self.session.messages.composer_previews.asked(url, extra);
                Ok(())
            }
            Err(err) => {
                self.session.requests.take(extra);
                self.session.messages.composer_previews.send_failed(url);
                Err(err)
            }
        }
    }
}
