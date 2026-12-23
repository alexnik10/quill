//! Chat-list management: pins, open chat, views, ordering.
use super::*;

/// Whether a poll batch is open. While it is, order changes are only
/// recorded; closing the batch brings the lists up to date once.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BatchOrder {
    /// No batch: order changes bring the lists up to date at once.
    #[default]
    Live,
    /// A batch is open (`begin_update_batch`). `resort`: the lists need a
    /// full sort (changes made outside the position updates).
    InBatch { resort: bool },
}

/// Whether `Session::main_order` / `archive_order` are stale.
#[derive(Debug, Default)]
pub(crate) struct ChatOrderSync {
    pub(crate) batch: BatchOrder,
    /// Chats whose main or archive position changed since the last flush.
    pub(crate) moved: HashSet<i64>,
    /// Stored folder tab orders, dropped whenever a folder position changes.
    pub(crate) folder_orders: super::folder_order_cache::FolderOrderCache,
}

impl Session {
    /// Demo: clear the unread marks of every chat `in_list` picks, as the
    /// server's updates do after `readChatList`, and bump the revision the
    /// unread badges recount on.
    pub fn mark_chats_read_locally(&mut self, in_list: impl Fn(&ChatSummary) -> bool) {
        for chat in self.chats.values_mut().filter(|chat| in_list(chat)) {
            chat.unread_count = 0;
            chat.is_marked_as_unread = false;
        }
        self.touch_unread();
    }

    pub fn request_download(&mut self, file_id: FileId) -> RequestId {
        let extra = self
            .requests
            .register_download(self.account_generation, file_id);
        self.media.download_extras.insert(extra.0, file_id.0);
        extra
    }

    /// Slice CL2: optimistic pinned-chat reorder for `setPinnedChats`.
    /// `new_ids` is the desired full pinned order (chat ids) of the
    /// list, highest first. The pinned chats swap `order` values among
    /// themselves so the new sequence survives `rebuild_main_order`
    /// until authoritative `updateChatPosition` orders arrive (TDLib
    /// `order` is opaque — new values can't be minted, only the
    /// existing ones permuted). Returns the previous `(chat_id,
    /// order)` pairs for rollback; returns an empty vec and changes
    /// nothing when the id set doesn't match the currently pinned set.
    /// Slice CL2: ordered pinned chat ids for a list (main or archive),
    /// highest first — the canonical order `setPinnedChats` expects.
    pub fn pinned_chat_ids(&self, archived: bool) -> Vec<i64> {
        let mut pinned: Vec<(i64, i64)> = self
            .chats
            .values()
            .filter(|c| Self::is_pinned_in(c, archived))
            .map(|c| {
                let order = if archived {
                    c.archive_order()
                } else {
                    c.order()
                };
                (c.id.0, order)
            })
            .collect();
        // Canonical current order: highest order first, matching
        // `rebuild_main_order`'s sort.
        pinned.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
        pinned.into_iter().map(|(id, _)| id).collect()
    }

    fn is_pinned_in(chat: &ChatSummary, archived: bool) -> bool {
        if archived {
            chat.in_archive() && chat.archive_is_pinned()
        } else {
            chat.in_main_list() && chat.is_pinned()
        }
    }

    /// Whether `pinned_chat_ids(archived)` would hold at least two chats
    /// (the pin drag needs a pair), without sorting them.
    pub fn has_two_pinned_chats(&self, archived: bool) -> bool {
        self.chats
            .values()
            .filter(|c| Self::is_pinned_in(c, archived))
            .nth(1)
            .is_some()
    }

    pub fn reorder_pinned_chats(&mut self, archived: bool, new_ids: &[i64]) -> Vec<(i64, i64)> {
        let current: Vec<(i64, i64)> = self
            .pinned_chat_ids(archived)
            .into_iter()
            .map(|id| {
                let order = self.chats.get(&id).map(|c| {
                    if archived {
                        c.archive_order()
                    } else {
                        c.order()
                    }
                });
                (id, order.unwrap_or(0))
            })
            .collect();
        let mut current_ids: Vec<i64> = current.iter().map(|(id, _)| *id).collect();
        let mut new_sorted: Vec<i64> = new_ids.to_vec();
        current_ids.sort_unstable();
        new_sorted.sort_unstable();
        if current_ids != new_sorted || new_ids.is_empty() {
            return Vec::new();
        }
        let orders: Vec<i64> = current.iter().map(|(_, order)| *order).collect();
        for (id, order) in new_ids.iter().zip(orders.iter()) {
            if let Some(position) = self
                .chats
                .get_mut(id)
                .and_then(|chat| chat.position_mut(archived))
            {
                position.order = *order;
            }
        }
        self.rebuild_main_order();
        current
    }

    pub(crate) fn rebuild_main_order(&mut self) {
        match &mut self.chat_order_sync.batch {
            BatchOrder::InBatch { resort } => *resort = true,
            BatchOrder::Live => self.flush_chat_order(true),
        }
    }

    /// Open a poll batch: chat-order sorts wait for `end_update_batch`.
    pub fn begin_update_batch(&mut self) {
        if self.chat_order_sync.batch == BatchOrder::Live {
            self.chat_order_sync.batch = BatchOrder::InBatch { resort: false };
        }
    }

    /// Whether a poll batch is open.
    pub fn in_update_batch(&self) -> bool {
        self.chat_order_sync.batch != BatchOrder::Live
    }

    /// Close a poll batch and update the chat lists if anything moved.
    pub fn end_update_batch(&mut self) {
        let resort = matches!(
            std::mem::take(&mut self.chat_order_sync.batch),
            BatchOrder::InBatch { resort: true }
        );
        self.flush_chat_order(resort);
    }

    /// Bring the lists up to date with the positions recorded by
    /// `apply_position_fields`, now or when the open batch closes.
    pub(crate) fn sync_chat_order(&mut self) {
        if self.chat_order_sync.batch == BatchOrder::Live {
            self.flush_chat_order(false);
        }
    }

    fn flush_chat_order(&mut self, resort: bool) {
        if !resort {
            if !self.chat_order_sync.moved.is_empty() {
                self.place_moved_chats();
            }
            return;
        }
        self.chat_order_sync.moved.clear();
        // Sort the `(order, chat_id)` keys TDLib orders by (descending,
        // schema 1.8.67 `chatPosition.order`), never clones of whole
        // summaries.
        let mut rows: Vec<(i64, ChatId)> = self
            .chats
            .values()
            .filter(|c| c.in_main_list())
            .map(|c| (c.order(), c.id))
            .collect();
        rows.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(b.1.0.cmp(&a.1.0)));
        self.main_order = rows.into_iter().map(|(_, id)| id).collect();
        let mut archived: Vec<(i64, ChatId)> = self
            .chats
            .values()
            .filter(|c| c.in_archive())
            .map(|c| (c.archive_order(), c.id))
            .collect();
        archived.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(b.1.0.cmp(&a.1.0)));
        self.archive_order = archived.into_iter().map(|(_, id)| id).collect();
    }

    pub fn open_chat(&mut self, chat_id: ChatId) {
        if self.search.chat_search.chat_id() != Some(chat_id) {
            self.search.chat_search.close();
        }
        // Slice media-shared-gallery: switching chats closes the gallery so
        // its title and rows can't outlive the chat they belong to. `close`
        // also bumps the generation, dropping in-flight fetches for the old
        // chat. Same-chat re-select never reaches this method (see
        // `ConnectDriver::select_chat`), so the gallery survives it.
        if self.open_chat_id() != Some(chat_id) {
            self.leave_topic_media();
        }
        let before = std::mem::replace(&mut self.open, OpenView::Chat { chat: chat_id });
        let previous = before.chat();
        // The Jump to date box and a date jump in the making belong to the
        // chat that was open.
        if let Some(left) = previous.filter(|previous| *previous != chat_id) {
            self.clear_sponsored_placements(left);
            self.clear_date_jump_ui(Some(left));
        }
        // Phase 5.1: switching chats leaves the topic view (re-selecting the
        // chat leaves it too); the topic's history is released against the
        // chat it was open in.
        if let (Some(previous), Some(topic)) = (previous, before.topic()) {
            self.release_topic_history(previous, topic);
        }
        // ... and the Saved Messages sublist / tag filter.
        self.threads.saved.close_views();
        // Opening Saved Messages again asks again for a first page or tags
        // that failed while online (FLOOD_WAIT, a server error), which no
        // reconnect follows.
        if previous != Some(chat_id) && self.is_saved_messages(chat_id) {
            self.threads.saved.retry_after_reconnect();
        }
        // ... and any comment thread that lives elsewhere.
        let left_thread_chat = self
            .threads
            .thread
            .as_ref()
            .map(|thread| thread.chat_id)
            .filter(|thread_chat| *thread_chat != chat_id);
        if left_thread_chat.is_some() {
            self.threads.thread = None;
        }
        self.view_generation.bump();
        if let Some(thread_chat) = left_thread_chat {
            self.release_chat_history(thread_chat);
        }
        if let Some(previous) = previous.filter(|previous| *previous != chat_id) {
            self.release_chat_history(previous);
        }
        self.prepare_history_view(chat_id);
        self.show_promotion_about(chat_id, crate::clock::Instant::now());
    }

    /// Start a fresh view of `chat_id`'s history: nothing viewed or
    /// reported yet, and the unread anchor the view opens at. Shared by
    /// the main window (`open_chat`) and a chat opened in its own window.
    pub fn prepare_history_view(&mut self, chat_id: ChatId) {
        let unread_anchor = self.direct_topic_unread_anchor(chat_id).unwrap_or_else(|| {
            self.chats
                .get(&chat_id.0)
                .and_then(ChatSummary::unread_anchor)
        });
        self.reclaim_chat_history(chat_id);
        let view_generation = self.view_generation;
        let history = self.history_entry(chat_id);
        history.view_generation = view_generation;
        history.views.restart();
        history.reader = ReaderPosition::Tail;
        history.unread_open = UnreadOpen::opened_at(unread_anchor);
    }

    /// Message ids of the open history that are due for `viewMessages`
    /// and not yet sent: the rows the UI reported as shown
    /// (`report_visible_messages`), or — until the UI has reported anything
    /// this open generation — only the newest sent row. A chat opens at
    /// its bottom, and viewing that message with `force_read` reads the
    /// history up to it (Telegram X `Tdlib.markChatAsRead` views
    /// `chat.lastMessage`; its `MessagesManager.viewMessages` reports only
    /// on-screen rows). Older loaded rows are never viewed just for being
    /// loaded.
    pub fn message_ids_to_view(&self, chat_id: ChatId) -> Vec<MessageId> {
        if self.leaving_marked_chat(chat_id) || self.mark_under_view(chat_id) {
            return Vec::new();
        }
        let Some(history) = self.histories.get(&chat_id.0) else {
            return Vec::new();
        };
        let due = |id: i64| history.views.is_due(id);
        if history.views.reported() {
            let view = self.history_view_id(chat_id);
            return history
                .views
                .due_ids(&view)
                .into_iter()
                .map(MessageId)
                .collect();
        }
        // Opened at the first unread message: nothing is read until the
        // UI reports what is actually on screen.
        if history.opened_with_unread() {
            return Vec::new();
        }
        history
            .messages
            .values()
            .rev()
            .find(|message| message.id.0 > 0 && !message.pending() && !message.failed())
            .map(|message| message.id)
            .filter(|id| due(id.0))
            .into_iter()
            .collect()
    }

    /// The UI shows `ids` of the open chat `chat_id`: they become due for
    /// `viewMessages`, and from now on this open generation views only
    /// reported rows. Returns whether `chat_id` is on screen (the open
    /// chat or one shown in its own window).
    pub fn report_visible_messages(&mut self, chat_id: ChatId, ids: &[MessageId]) -> bool {
        if !self.chat_is_shown(chat_id) {
            return false;
        }
        // Under a marked chat's cover the rows are not its history's.
        if self.mark_under_view(chat_id) {
            return true;
        }
        let view = self.history_view_id(chat_id);
        let history = self.history_entry(chat_id);
        history.views.report(view, ids.iter().map(|id| id.0));
        // Thread rows on screen also move the thread's own read position.
        self.thread_read_till(chat_id, ids);
        true
    }

    pub fn mark_viewed(&mut self, chat_id: ChatId, ids: &[MessageId]) {
        let history = self.history_entry(chat_id);
        history.views.mark_done(ids.iter().map(|id| id.0));
    }

    /// The message "Mark as read" reads the chat till: the chat's last
    /// message (tdesktop `Histories::readInbox` reads till
    /// `lastServerMessage`), or the newest loaded row when that is newer.
    /// The loaded window alone is not enough: a chat opened at its first
    /// unread holds an older page, and reading till its end left the rest
    /// of the chat unread.
    pub fn mark_read_target(&self, chat_id: ChatId) -> Option<MessageId> {
        let last = self
            .chats
            .get(&chat_id.0)
            .and_then(|chat| chat.last_message())
            .map(|last| last.id.0);
        let loaded = self
            .histories
            .get(&chat_id.0)
            .and_then(|history| history.messages.keys().next_back().copied());
        last.into_iter()
            .chain(loaded)
            .filter(|id| *id > 0)
            .max()
            .map(MessageId)
    }

    /// The loaded forum topics of `chat_id` with unread messages, which
    /// "Mark as read" reads one by one (tdesktop `forum->enumerateTopics`).
    pub fn unread_forum_topics(&self, chat_id: ChatId) -> Vec<i32> {
        if !self.chat_has_topics(chat_id) {
            return Vec::new();
        }
        self.threads
            .forum_topics
            .get(&chat_id.0)
            .map(|topics| {
                topics
                    .iter()
                    .filter(|topic| topic.unread_count > 0 && topic.last_message_id != 0)
                    .map(|topic| topic.forum_topic_id)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// After a successful `viewMessages` send as `request`, hold its ids
    /// until TDLib answers that request (ok or error).
    pub fn begin_viewing(&mut self, chat_id: ChatId, request: RequestId, ids: &[MessageId]) {
        let history = self.history_entry(chat_id);
        history.views.begin(request, ids.iter().map(|id| id.0));
    }

    /// The UI no longer shows `chat_id`'s rows (its window went inactive):
    /// none of them reads a reaction until the next report.
    pub fn leave_screen(&mut self, chat_id: ChatId) {
        if let Some(history) = self.histories.get_mut(&chat_id.0) {
            history.views.leave_screen();
        }
    }

    /// A message of a shown chat got a new unread reaction: it is due for
    /// `viewMessages` again, which reads the reaction once the row is on
    /// screen. A view already in flight was sent before the reaction, so it
    /// no longer counts either.
    pub(crate) fn reaction_unread(&mut self, chat_id: ChatId, message_id: MessageId) {
        if let Some(history) = self.histories.get_mut(&chat_id.0) {
            history.views.forget(message_id.0);
        }
    }

    /// TDLib accepted `request`: its ids, and only its ids, are viewed. An
    /// answer whose ids a re-open of the chat already dropped finds none.
    pub(crate) fn commit_viewed(&mut self, chat_id: ChatId, request: RequestId) {
        let history = self.history_entry(chat_id);
        history.views.commit(request);
    }

    /// TDLib refused `request` (or it was lost): its ids, and only its ids,
    /// are due again.
    pub(crate) fn abort_viewing(&mut self, chat_id: ChatId, request: RequestId) {
        // Reported rows stay due so the retry re-sends them; before any
        // report the newest row is recomputed anyway.
        if let Some(history) = self.histories.get_mut(&chat_id.0) {
            history.views.abort(request);
        }
    }

    pub fn ordered_chats(&self) -> Vec<&ChatSummary> {
        self.main_order
            .iter()
            .filter_map(|id| self.chats.get(&id.0))
            .filter(|chat| chat.in_main_list())
            .collect()
    }

    /// Whether the archive holds a chat (what `ordered_archived_chats` would
    /// list is not empty), without collecting them.
    pub fn has_archived_chats(&self) -> bool {
        self.archive_order
            .iter()
            .filter_map(|id| self.chats.get(&id.0))
            .any(|chat| chat.in_archive())
    }

    /// Chats in `chatListArchive`, highest TDLib order first (same as main).
    pub fn ordered_archived_chats(&self) -> Vec<&ChatSummary> {
        self.archive_order
            .iter()
            .filter_map(|id| self.chats.get(&id.0))
            .filter(|chat| chat.in_archive())
            .collect()
    }

    /// What the chat list's "Archived chats" row shows (names of the
    /// newest archived chats, unread-chat badge); `None` when the archive
    /// is empty.
    pub fn archive_row_summary(&self) -> Option<crate::chatlist_archive::ArchiveRowSummary> {
        let chats: Vec<crate::chatlist_archive::ArchivedChat> = self
            .ordered_archived_chats()
            .into_iter()
            .map(|chat| crate::chatlist_archive::ArchivedChat {
                title: chat.title.clone(),
                date: chat.last_message().map_or(0, |m| m.date),
                unread: chat.is_unread(),
            })
            .collect();
        crate::chatlist_archive::ArchiveRowSummary::build(&chats)
    }

    /// Phase 7.1: display name of a folder tab, from `updateChatFolders`.
    pub fn folder_name(&self, folder_id: i32) -> Option<&str> {
        self.chat_list
            .chat_folders
            .iter()
            .find(|f| f.id == folder_id)
            .map(|f| f.name.as_str())
    }
}
