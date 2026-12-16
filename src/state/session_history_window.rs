//! The open chat's loaded history window: one contiguous run of messages,
//! opened at the first unread message when there is one, paged in both
//! directions, and replaced (never patched) when a jump lands outside it.
use super::*;
use crate::state::fetch::Fetch;

/// The edge of the history window a page request extends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowEdge {
    /// The page that starts the window: the latest messages, or the run
    /// around a message.
    First,
    /// The page below the oldest loaded message, asked from it.
    Older(i64),
    /// The page from the newest loaded message on, asked from it.
    Newer(i64),
}

/// Every request that fills the main history window.
const WINDOW_PURPOSES: [RequestPurpose; 3] = [
    RequestPurpose::GetHistory,
    RequestPurpose::GetHistoryAround,
    RequestPurpose::GetHistoryNewer,
];

impl ChatSummary {
    /// The last read incoming message, when the chat has unread messages
    /// after it: where an opened chat should start reading.
    pub fn unread_anchor(&self) -> Option<MessageId> {
        let last_read = self.last_read_inbox_message_id;
        (self.unread_count > 0
            && last_read.0 > 0
            && self
                .last_message()
                .is_none_or(|last| last.id.0 > last_read.0))
        .then_some(last_read)
    }
}

/// The composer's `@` member suggestions for one chat and query.
#[derive(Debug, Clone, PartialEq)]
pub struct MentionSearch {
    pub chat_id: ChatId,
    pub query: String,
    /// Matching members (users only, excluding the current user), in
    /// TDLib's order. The in-flight `searchChatMembers` holds its request
    /// (answers for any other, an older query, are dropped) and the
    /// previous matches meanwhile.
    pub members: Fetch<Vec<i64>>,
}

impl MentionSearch {
    /// The matches to list: the answer, or the previous ones while the
    /// new query loads.
    pub fn user_ids(&self) -> &[i64] {
        self.members.data().map_or(&[], Vec::as_slice)
    }

    /// The `searchChatMembers` request the search waits for.
    pub fn asking(&self) -> Option<RequestId> {
        match self.members {
            Fetch::Loading { request, .. } => Some(request),
            _ => None,
        }
    }
}

impl Session {
    /// Apply a `searchChatMembers` answer to the current `@` search.
    pub(crate) fn apply_mention_members(
        &mut self,
        request: RequestId,
        members: &[crate::telegram::envelope::ParsedChatMember],
    ) {
        let me = self.my_user_id;
        let Some(search) = self
            .messages
            .mention_search
            .as_mut()
            .filter(|s| s.members.waits_for(request))
        else {
            return;
        };
        let user_ids = members
            .iter()
            .filter_map(|member| match member.member_id {
                MessageSender::User { user_id } if Some(user_id) != me => Some(user_id),
                _ => None,
            })
            .collect();
        search.members.answered(Some(request), user_ids);
    }

    /// `chat`'s `@` search ends (its menu closed or completed, or its
    /// query is gone). Another chat's search is another window's and stays.
    pub fn end_mention_search(&mut self, chat: ChatId) {
        if self
            .messages
            .mention_search
            .as_ref()
            .is_some_and(|search| search.chat_id == chat)
        {
            self.messages.mention_search = None;
        }
    }

    /// The `searchChatMembers` `request` failed: its search ends, so the
    /// same query is asked again. An older query's error changes nothing.
    pub(crate) fn fail_mention_search(&mut self, request: RequestId) {
        if self
            .messages
            .mention_search
            .as_ref()
            .is_some_and(|s| s.members.waits_for(request))
        {
            self.messages.mention_search = None;
        }
    }

    /// The chat's first history page failed or timed out and the window is
    /// still empty: the UI offers "Couldn't load messages · Retry".
    pub fn history_load_failed(&self, chat_id: ChatId) -> bool {
        self.histories
            .get(&chat_id.0)
            .is_some_and(|h| h.load_failed() && h.messages.is_empty())
    }

    /// The page request for `chat_id` could not be sent: the history ends in
    /// its failed stage (the Retry row) rather than being asked again from
    /// every render.
    pub fn fail_history_load(&mut self, chat_id: ChatId) {
        self.history_entry(chat_id).fail_load();
    }

    /// The open history waits for its first page (no entry yet, or a page
    /// that starts the window in flight): the UI shows a skeleton rather
    /// than "No messages". Live messages that arrived meanwhile don't show
    /// on their own either: where the history opens is decided by the page
    /// (tdesktop `HistoryWidget::_firstLoadRequest`).
    pub fn history_loading(&self, chat_id: ChatId) -> bool {
        match self.histories.get(&chat_id.0) {
            None => true,
            Some(history) => {
                !history.load_failed() && self.history_page_in_flight(chat_id, WindowEdge::First)
            }
        }
    }

    /// What Up in an empty composer edits (tdesktop `HistoryWidget`
    /// `keyPressEvent`): when the last message of the chat is still being
    /// sent, a media message opens its caption (the new caption goes out
    /// with the upload) and anything else leaves Up to scroll; otherwise
    /// the newest own message that can be edited in the composer.
    /// `None` when the loaded window doesn't reach the latest messages: its
    /// newest own message might not be the last one.
    pub fn last_editable_message(&self, chat_id: ChatId) -> Option<crate::composer::ComposerEdit> {
        if self.history_has_newer(chat_id) {
            return None;
        }
        let history = self.histories.get(&chat_id.0)?;
        if let Some(last) = history.messages.values().next_back()
            && last.pending()
            && !last.failed()
        {
            return crate::composer::ComposerEdit::from_pending_media(
                chat_id,
                last.id,
                &last.content,
            )
            .filter(|_| last.is_outgoing);
        }
        history
            .messages
            .values()
            .rev()
            // `HistoryItem::canBeEdited`: forwarded and via-bot messages
            // are skipped, the scan goes on to older ones.
            .filter(|message| {
                message.is_outgoing
                    && !message.pending()
                    && !message.failed()
                    && message.forward_info.is_none()
                    && message.extras.via_bot_user_id == 0
            })
            .find_map(|message| {
                crate::composer::ComposerEdit::from_own_content(
                    chat_id,
                    message.id,
                    message.is_outgoing,
                    message.pending(),
                    &message.content,
                )
                .map(|edit| edit.in_album(message.media_album_id != 0))
            })
    }

    /// Replace `chat_id`'s loaded window with an empty one. In-flight pages
    /// for the old window carry its epoch, so they read as stale when they
    /// answer.
    pub fn reset_history_window(&mut self, chat_id: ChatId) {
        self.histories.entry(chat_id.0).or_default().reset_window();
    }

    /// R5: drop sweepable requests that never got an answer (see
    /// [`RequestRegistry::sweep_stale`]) and settle the state they guarded:
    /// an empty history window switches from the skeleton to the retry
    /// row, a newer-page request stops auto-paging. Skipped while the
    /// connection is not up — TDLib legitimately queues requests until the
    /// network is back. Returns whether anything was dropped.
    pub fn sweep_stale_requests(
        &mut self,
        now: crate::clock::Instant,
        ttl: std::time::Duration,
        keep: impl Fn(RequestId) -> bool,
    ) -> bool {
        if !matches!(
            self.connection,
            ConnectionState::Ready | ConnectionState::Updating
        ) {
            return false;
        }
        let dropped = self.requests.sweep_stale(now, ttl, keep);
        let any = !dropped.is_empty();
        for pending in dropped {
            // The mute toggle only guards a local flag: dropping it is
            // the whole settlement, its errors would be user-facing.
            self.settle_participant_mute_toggle(Some(&pending));
            if pending.purpose.is_sweepable() {
                self.settle_lost_request(pending);
            }
        }
        any
    }

    /// Whether `pending` was issued for a window that has since been
    /// replaced.
    pub(crate) fn history_request_stale(&self, pending: &PendingRequest) -> bool {
        let Some(asked) = pending.window_epoch() else {
            return false;
        };
        let current = pending
            .chat_id
            .and_then(|chat| self.histories.get(&chat.0))
            .map_or(0, |history| history.window_epoch);
        asked != current
    }

    /// The newest message `chat_id` is known to have, from its summary
    /// (0 when unknown).
    fn chat_latest_id(&self, chat_id: ChatId) -> i64 {
        if let Some(latest) = self.direct_topic_latest_id(chat_id) {
            return latest;
        }
        self.chats
            .get(&chat_id.0)
            .and_then(|chat| chat.last_message())
            .map_or(0, |last| last.id.0)
    }

    /// The loaded window of `chat_id` stops short of the chat's latest
    /// message ([`HistoryState::stops_short_of`]).
    pub fn history_has_newer(&self, chat_id: ChatId) -> bool {
        // A session without a server (the screenshot demos) seeds the whole
        // history: there is nothing newer to load.
        if self.history_pruning.is_offline_copy() {
            return false;
        }
        let latest = self.chat_latest_id(chat_id);
        self.histories
            .get(&chat_id.0)
            .is_some_and(|history| history.stops_short_of(latest))
    }

    /// Which edge of the window a history page request extends.
    fn window_edge(pending: &PendingRequest) -> WindowEdge {
        let from = pending.around_message_id().map_or(0, |id| id.0);
        match pending.purpose {
            RequestPurpose::GetHistory if from != 0 => WindowEdge::Older(from),
            RequestPurpose::GetHistoryNewer => WindowEdge::Newer(from),
            _ => WindowEdge::First,
        }
    }

    /// Whether a page answering `pending` still extends the window as it
    /// is now. A first page fills an empty window; an older page continues
    /// below the message it was asked from, which must still be the oldest;
    /// a newer page starts with the message it was asked from, which must
    /// still be loaded. Anything else was asked for a window that has since
    /// been trimmed, released or replaced: storing it would leave a gap.
    fn page_attaches(&self, chat_id: ChatId, edge: WindowEdge) -> bool {
        let history = self.histories.get(&chat_id.0);
        match edge {
            WindowEdge::First => true,
            WindowEdge::Older(from) => {
                history.and_then(HistoryState::oldest_id) == Some(MessageId(from))
            }
            WindowEdge::Newer(from) => history.is_some_and(|h| h.contains(MessageId(from))),
        }
    }

    /// A page request for `edge` of `chat_id`'s window is on the way and
    /// will still extend the window when it answers. Requests for a window
    /// that was replaced, or that no longer attach, do not count: they
    /// must not hold back the page the window needs now.
    pub(crate) fn history_page_in_flight(&self, chat_id: ChatId, edge: WindowEdge) -> bool {
        self.requests
            .ids_for_chat(&WINDOW_PURPOSES, chat_id)
            .into_iter()
            .filter_map(|id| self.requests.get(id))
            .filter(|pending| !self.history_request_stale(pending))
            .map(Self::window_edge)
            .any(|pending_edge| {
                std::mem::discriminant(&pending_edge) == std::mem::discriminant(&edge)
                    && self.page_attaches(chat_id, pending_edge)
            })
    }

    /// Whether a window page answer must be dropped: the window it was
    /// asked for was replaced, the chat is no longer shown, or the page no
    /// longer attaches. Records why.
    pub(crate) fn history_page_detached(&mut self, pending: &PendingRequest, seq: u64) -> bool {
        let note = if self.history_request_stale(pending) {
            "stale-history-window"
        } else if pending.chat_id.is_none_or(|chat| !self.chat_is_shown(chat)) {
            "stale-chat-history"
        } else if pending
            .chat_id
            .is_some_and(|chat| !self.page_attaches(chat, Self::window_edge(pending)))
        {
            "detached-history-page"
        } else {
            return false;
        };
        self.diagnostics.record(Diagnostic {
            category: "reducer",
            type_name: Some("messages".into()),
            extra: Some(pending.id.0),
            seq: Some(seq),
            note,
        });
        true
    }

    /// Store a page that starts the window (the latest messages, or the
    /// run around a message). A window that is not empty holds live
    /// messages that arrived meanwhile, or the tail kept from an earlier
    /// visit: the page joins them when the two overlap, and replaces them
    /// otherwise (they are not adjacent to it).
    pub(crate) fn store_first_page(&mut self, chat_id: ChatId, messages: &[ParsedMessage]) {
        let (Some(low), Some(high)) = (
            messages.iter().map(|m| m.id.0).min(),
            messages.iter().map(|m| m.id.0).max(),
        ) else {
            return;
        };
        let history = self.history_entry(chat_id);
        let overlaps = match (history.oldest_id(), history.newest_id()) {
            (Some(oldest), Some(newest)) => low <= newest.0 && oldest.0 <= high,
            _ => true,
        };
        if !overlaps {
            let doomed: Vec<MessageId> = history
                .messages
                .values()
                .filter(|message| !message.pending() && !message.failed())
                .map(|message| message.id)
                .collect();
            for id in doomed {
                history.remove(id, false);
            }
            history.set_loaded_complete(false);
            history.window_epoch = history.window_epoch.wrapping_add(1);
        }
        for message in messages {
            self.upsert_message(message.clone(), false);
        }
    }

    /// Prepare the window when the driver opens `chat_id` (after
    /// `open_chat` recorded the unread anchor): with unread messages it must
    /// cover the read boundary (otherwise it is replaced and loads around
    /// it); a window left behind by an earlier jump is replaced so the chat
    /// opens at its latest messages.
    pub fn prepare_history_window(&mut self, chat_id: ChatId) {
        let has_newer = self.history_has_newer(chat_id);
        let history = self.histories.entry(chat_id.0).or_default();
        history.clear_newer_failed();
        // An older page that failed on a window with messages has no Retry
        // row (that is the empty window's), and a short window cannot be
        // scrolled away from its top: the chat opened again asks once more.
        if !history.messages.is_empty() {
            history.clear_load_failed();
        }
        let keep = !has_newer
            && match history.unread_anchor() {
                // A tail window that reaches back to the boundary shows the
                // unread run as is.
                Some(anchor) => {
                    history.loaded_complete()
                        || history
                            .oldest_id()
                            .is_some_and(|oldest| oldest.0 <= anchor.0)
                }
                None => true,
            };
        if !keep {
            self.reset_history_window(chat_id);
        }
    }

    /// The opened history could not bring the "Unread messages" bar to the
    /// top of the view: the unread run fits on the last screen. tdesktop
    /// then opens at the bottom without a bar
    /// (`HistoryWidget::countAutomaticScrollTop`). Only the bar goes; reads
    /// are held as before (`opened_with_unread`). The open thread of
    /// `chat_id`, if any, owns the bar.
    pub fn hide_unread_bar(&mut self, chat_id: ChatId) {
        if let Some(thread) = self
            .threads
            .thread
            .as_mut()
            .filter(|thread| thread.chat_id == chat_id && thread.thread_id != 0)
        {
            thread.unread_anchor = None;
        } else if let Some(history) = self.histories.get_mut(&chat_id.0) {
            history.unread_open.drop_bar();
        }
    }

    /// Bring back the bar above the first unread message of the open
    /// history for the jump-down button (tdesktop `CornerButtons::downClick`
    /// shows the history at `ShowAtUnreadMsgId`), and re-anchor the view at
    /// it. Returns `None` when nothing is unread. `Some(true)`: the window
    /// holds the first unread message; `Some(false)`: it was replaced and a
    /// window around the read boundary has to load.
    pub fn show_first_unread(&mut self, chat_id: ChatId) -> Option<bool> {
        let anchor = self
            .chats
            .get(&chat_id.0)
            .and_then(ChatSummary::unread_anchor)?;
        let history = self.histories.entry(chat_id.0).or_default();
        history.unread_open.show_bar(anchor);
        let covered = history.unread_bar_message().is_some()
            && (history.loaded_complete()
                || history
                    .oldest_id()
                    .is_some_and(|oldest| oldest.0 <= anchor.0));
        if covered {
            history.window_epoch = history.window_epoch.wrapping_add(1);
        } else {
            self.reset_history_window(chat_id);
        }
        Some(covered)
    }

    /// Apply a `GetHistoryNewer` page: everything at or after the request's
    /// `from_message_id` joins the window. A page with nothing newer than
    /// the boundary means the window now reaches the latest message.
    pub(crate) fn apply_history_newer(
        &mut self,
        pending: &PendingRequest,
        messages: Vec<ParsedMessage>,
        seq: u64,
    ) {
        if self.history_page_detached(pending, seq) {
            return;
        }
        let Some(chat_id) = pending.chat_id else {
            return;
        };
        let from = pending.around_message_id().map_or(0, |id| id.0);
        let any_newer = messages.iter().any(|m| m.id.0 > from);
        for message in messages {
            self.upsert_message(message, false);
        }
        if !any_newer {
            let latest = self.chat_latest_id(chat_id);
            if let Some(history) = self.histories.get_mut(&chat_id.0) {
                history.set_newer_exhausted(Some((latest.max(history.latest_seen), from)));
            }
        }
        // R6: reading forward through a long window — drop the oldest end.
        self.trim_history_window(chat_id, WindowEnd::Oldest);
    }

    /// A newer-page request failed: stop auto-paging this window.
    pub(crate) fn fail_history_newer(&mut self, pending: &PendingRequest) {
        if self.history_request_stale(pending) {
            return;
        }
        if let Some(chat_id) = pending.chat_id
            && let Some(history) = self.histories.get_mut(&chat_id.0)
        {
            history.fail_newer();
        }
    }

    /// `updateNewMessage` while the window stops short of the latest
    /// message: an incoming message stays out of the window (it is not
    /// adjacent to it); an outgoing one means the user just sent from the
    /// middle of the history, so the window jumps to the latest run, which
    /// starts with this message. Either way an outgoing message ends the
    /// unread bar. Returns whether the message still needs the normal
    /// upsert.
    pub(crate) fn route_new_message_into_window(&mut self, message: &ParsedMessage) -> bool {
        let chat_id = message.chat_id;
        // A send while the window waits for a page around an older message
        // would sit right after that page across a gap: open at the latest.
        let around_in_flight = message.is_outgoing
            && self
                .requests
                .ids_for_chat(&[RequestPurpose::GetHistoryAround], chat_id)
                .into_iter()
                .filter_map(|id| self.requests.get(id))
                .any(|pending| !self.history_request_stale(pending));
        if !around_in_flight && !self.history_has_newer(chat_id) {
            // tdesktop `History::newItemAdded`: an own message ends the
            // unread bar.
            if message.is_outgoing
                && let Some(history) = self.histories.get_mut(&chat_id.0)
            {
                history.end_unread_open();
            }
            return true;
        }
        // Incoming messages are always server messages; an outgoing one
        // may still carry a temporary id.
        if let Some(history) = self.histories.get_mut(&chat_id.0)
            && !message.is_outgoing
        {
            history.latest_seen = history.latest_seen.max(message.id.0);
        }
        if message.is_outgoing {
            self.reset_history_window(chat_id);
            if let Some(history) = self.histories.get_mut(&chat_id.0) {
                history.end_unread_open();
            }
            return true;
        }
        false
    }
}
