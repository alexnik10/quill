//! Channel comments and group reply threads (tdesktop `RepliesWidget`).
use super::*;
use crate::lang::{keys, tr, trn};
use crate::telegram::envelope::ServiceAction;

/// The window that asked for a thread: only its frame takes the resolved
/// thread on, not whichever window draws first. It lives on the thread, so
/// it ends with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadAsker {
    /// Nobody asked (a link): the first frame takes the thread.
    Nobody,
    /// The main window.
    Main,
    /// The window of this chat.
    ChatWindow(ChatId),
}

impl ThreadAsker {
    /// The asker for the window `scope` (`None`: the main one).
    pub fn of(scope: Option<ChatId>) -> Self {
        scope.map_or(Self::Main, Self::ChatWindow)
    }
}

/// Where the open thread view is in its load sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadStatus {
    /// `getMessageThread` is in flight as `request`; only its answer
    /// resolves the thread, so a request of an earlier view of the same
    /// origin message (closed and reopened) cannot. The error line leaves it
    /// as `Failed`.
    Resolving {
        request: RequestId,
    },
    /// The thread is known but lives in another chat (a channel post's
    /// discussion group): the driver still has to open that chat. Leaves
    /// by `switch_to_thread_chat` (`ChatOpen`, or `Failed` when the chat
    /// is unknown) or by closing the thread.
    SwitchingChat,
    /// The thread's chat is open; reading and the first
    /// `getMessageThreadHistory` page are still to be started.
    ChatOpen,
    /// The first `getMessageThreadHistory` page is in flight. The request
    /// is the window's older end (`history.older`), which matches its
    /// answer; this stage only says the thread has no page to show yet.
    /// The answer makes the thread `Ready`, the error `Failed`; it is
    /// entered only once the send succeeded.
    LoadingHistory,
    Ready,
    /// The reducer replaced the window (an own send while newer replies
    /// were unloaded); the driver has to request the newest page, which
    /// makes the thread `Ready` again.
    ReloadNeeded,
    Failed(String),
    /// The post the thread starts from was deleted, every part of it:
    /// nothing is left to load, and the view is left.
    RootGone,
}

impl ThreadStatus {
    /// Whether `request` is the `getMessageThread` this thread waits for.
    pub(crate) fn waits_for_resolve(&self, request: RequestId) -> bool {
        matches!(self, Self::Resolving { request: waiting } if *waiting == request)
    }

    /// The thread chat still has to be opened.
    pub fn needs_chat_switch(&self) -> bool {
        matches!(self, Self::SwitchingChat)
    }

    /// The thread chat is open and its first page was not requested yet.
    pub fn needs_start(&self) -> bool {
        matches!(self, Self::ChatOpen)
    }

    /// The thread is known but its first page has not landed: the driver
    /// still has to open its chat or request the page (the UI polls this
    /// each frame).
    pub fn is_opening(&self) -> bool {
        matches!(
            self,
            Self::SwitchingChat | Self::ChatOpen | Self::LoadingHistory
        )
    }

    /// A newer history page may be applied: not while the first page is
    /// out (a newer one then is from a view that is gone).
    pub fn takes_newer_page(&self) -> bool {
        !matches!(self, Self::LoadingHistory)
    }

    /// The first page landed: the thread shows rows (or the reload of its
    /// window is due).
    pub fn is_loaded(&self) -> bool {
        matches!(self, Self::Ready | Self::ReloadNeeded)
    }
}

/// The open comment / reply thread. `chat_id` is the chat that holds the
/// replies: the linked discussion group for a channel post, the chat itself
/// for a group message. While a thread is open the session's `open_chat` is
/// that chat, so the composer, typing, read marks and menus work unchanged;
/// `origin_*` is where "back" returns to.
#[derive(Debug)]
pub struct ThreadView {
    pub origin_chat_id: ChatId,
    pub origin_message_id: MessageId,
    pub chat_id: ChatId,
    /// `messageThreadInfo.message_thread_id`; 0 until resolved.
    pub thread_id: i64,
    pub status: ThreadStatus,
    /// The window whose frame takes the thread on once it resolved.
    pub asker: ThreadAsker,
    pub reply_count: i32,
    /// Unread replies, as tdesktop's `RepliesList` keeps it: TDLib's
    /// `unread_message_count` at open, then counted locally as rows are
    /// viewed (`read_till`) and live replies arrive (`note_live`).
    pub unread_count: i32,
    pub last_read_inbox_message_id: i64,
    /// `messageReplyInfo.last_message_id`: the newest reply the server
    /// knows (in `chat_id`); 0 when unknown.
    pub last_message_id: i64,
    /// Ids (in `chat_id`) of the messages the thread starts from: the root
    /// post that is pinned at the top of the view.
    pub root_ids: Vec<i64>,
    /// Root post and replies, keyed by message id. One contiguous window:
    /// `loaded_complete` once it reaches the root, `has_newer` while it
    /// stops short of `last_message_id` (opened at the first unread).
    pub history: TopicHistory,
    /// The unread divider goes above the first incoming reply after this id.
    pub unread_anchor: Option<MessageId>,
    /// The forum topic the thread was opened from. Sends and typing stay in
    /// that topic (`messageTopicForum`) and reply to the thread root;
    /// `None` outside forums, where a thread is its own `messageTopicThread`.
    pub forum_topic_id: Option<i32>,
    /// The comment a link named, until the view has landed on it.
    pub linked_message: Option<MessageId>,
    /// `messageThreadInfo.draft_message`: the thread's text draft
    /// (`DraftTopic::Thread`), restored into the composer when the thread
    /// view opens and shown nowhere else (threads have no list row).
    pub draft: Option<ChatDraft>,
}

impl ThreadView {
    pub(crate) fn resolving(
        origin_chat_id: ChatId,
        origin_message_id: MessageId,
        request: RequestId,
    ) -> Self {
        Self {
            origin_chat_id,
            origin_message_id,
            chat_id: origin_chat_id,
            thread_id: 0,
            status: ThreadStatus::Resolving { request },
            asker: ThreadAsker::Nobody,
            reply_count: 0,
            unread_count: 0,
            last_read_inbox_message_id: 0,
            last_message_id: 0,
            root_ids: Vec::new(),
            history: TopicHistory::default(),
            unread_anchor: None,
            forum_topic_id: None,
            linked_message: None,
            draft: None,
        }
    }

    /// The chat and message `getMessageThreadHistory` is asked for: the
    /// root where the replies live (tdesktop asks `messages.getReplies` of
    /// the discussion group). Asked for the channel post instead, TDLib
    /// learns the group only from the page's messages, so an empty page (the
    /// start of the thread, or a post with no comments) fails with "Receive
    /// messages in an unexpected chat".
    pub fn history_target(&self) -> (ChatId, MessageId) {
        (self.chat_id, MessageId(self.thread_id))
    }

    /// The replies live in another chat than the one the thread was opened
    /// from (a channel post's discussion group).
    pub fn is_comments(&self) -> bool {
        self.chat_id != self.origin_chat_id
    }

    /// The rows in chronological order. The root post joins the rows once
    /// the replies are loaded down to it; until then it stays in the
    /// pinned bar, so older pages prepend to the list cleanly.
    pub fn ordered(&self) -> Vec<&HistoryMessage> {
        let complete = self.history.loaded_complete();
        self.history
            .messages
            .values()
            .filter(|message| complete || !self.root_ids.contains(&message.id.0))
            .collect()
    }

    /// The list rows: `ordered()` plus, once the root is in, tdesktop's
    /// divider right after it (`RepliesList::injectRootDivider`): "Discussion
    /// started" when replies follow, "No comments here yet..." otherwise.
    /// The divider takes the root's date so no day label separates them.
    pub fn rows(&self) -> Vec<HistoryMessage> {
        let ordered = self.ordered();
        let mut rows: Vec<HistoryMessage> = Vec::with_capacity(ordered.len() + 1);
        let last_root = ordered
            .iter()
            .rposition(|message| self.root_ids.contains(&message.id.0));
        for (ix, message) in ordered.iter().enumerate() {
            rows.push((*message).clone());
            if Some(ix) == last_root {
                rows.push(synthetic_service_row(
                    self.chat_id,
                    THREAD_DIVIDER_ROW_ID,
                    message.date,
                    ServiceAction::ThreadDivider {
                        with_comments: ix + 1 < ordered.len(),
                    },
                ));
            }
        }
        rows
    }

    /// The root post, when it is loaded.
    pub fn root_message(&self) -> Option<&HistoryMessage> {
        self.root_ids
            .iter()
            .find_map(|id| self.history.messages.get(id))
    }

    pub fn is_root(&self, id: MessageId) -> bool {
        self.root_ids.contains(&id.0)
    }

    /// Whether this thread's view leaves out `message`'s reply strip: it
    /// replies to the root, which heads the view anyway. Every comment on a
    /// channel post replies to the post's copy in the discussion group.
    /// A reply with a quote keeps its strip (tdesktop
    /// `ChatWidget::listElementHideReply`).
    pub fn hides_reply(&self, message: &HistoryMessage) -> bool {
        let Some(reply) = message.reply_to.as_ref() else {
            return false;
        };
        if reply.is_story() || reply.has_quote() {
            return false;
        }
        let target = reply.message_id();
        if target.0 == 0 {
            return false;
        }
        let target_chat = reply.target_chat(message.chat_id);
        (target_chat == self.chat_id
            && ((self.thread_id != 0 && target.0 == self.thread_id) || self.is_root(target)))
            || (target_chat == self.origin_chat_id && target == self.origin_message_id)
    }

    /// Whether an incoming message belongs to this thread.
    pub fn accepts(&self, message: &ParsedMessage) -> bool {
        if message.chat_id != self.chat_id || self.thread_id == 0 {
            return false;
        }
        message.thread_id() == Some(self.thread_id)
            || message.reply_to.as_ref().is_some_and(|reply| {
                reply.is_same_chat(self.chat_id)
                    && (reply.message_id().0 == self.thread_id
                        // A reply to a reply stays in the thread (forum
                        // topics tag their messages with the topic, not the
                        // thread).
                        || (self.forum_topic_id.is_some()
                            && message.topic_id() == self.forum_topic_id
                            && self.history.messages.contains_key(&reply.message_id().0)))
            })
    }

    /// Header subtitle: "N comments" for channel posts, "N replies" for
    /// groups (tdesktop `lng_comments_header` / `lng_replies_header`).
    pub fn subtitle(&self) -> String {
        thread_count_label(self.reply_count, self.is_comments())
    }

    /// Whether any reply (not the root) is loaded.
    pub fn has_reply_rows(&self) -> bool {
        self.history
            .messages
            .keys()
            .any(|id| !self.root_ids.contains(id))
    }

    /// Newest server message in the window (pending sends excluded: their
    /// temporary ids are not positions in the thread).
    pub fn newest_loaded_id(&self) -> Option<MessageId> {
        self.history
            .messages
            .values()
            .rev()
            .find(|message| message.id.0 > 0 && !message.pending() && !message.failed())
            .map(|message| message.id)
    }

    /// Recompute `has_newer` after a page landed: the window stops short of
    /// the newest reply the server reported.
    pub(crate) fn refresh_has_newer(&mut self) {
        // No last reply known (`messageReplyInfo` absent, or without one):
        // what the pages said stands.
        if self.last_message_id <= 0 {
            return;
        }
        self.history.newer_exists(
            self.newest_loaded_id()
                .is_some_and(|newest| newest.0 < self.last_message_id),
        );
    }

    /// Incoming replies in the window newer than `till` (the root and own
    /// messages never count).
    fn incoming_after(&self, till: i64) -> usize {
        self.history
            .messages
            .values()
            .filter(|message| {
                message.id.0 > till
                    && message.id.0 > 0
                    && !message.is_outgoing
                    && !self.root_ids.contains(&message.id.0)
            })
            .count()
    }

    /// Rows up to `id` were viewed (or the server reported them read):
    /// advance the read position and recount the unread replies the way
    /// tdesktop's `RepliesList::computeUnreadCountLocally` does — by the
    /// loaded rows when the window reaches the newest reply, else by
    /// subtracting the rows just read. Returns whether anything changed.
    pub(crate) fn read_till(&mut self, id: i64) -> bool {
        if id <= self.last_read_inbox_message_id {
            return false;
        }
        let was = self.last_read_inbox_message_id;
        self.last_read_inbox_message_id = id;
        if self.history.has_newer() {
            let read_now = self.incoming_after(was) - self.incoming_after(id);
            self.unread_count = (self.unread_count - read_now as i32).max(0);
        } else {
            self.unread_count = self.incoming_after(id) as i32;
        }
        true
    }

    /// A reply arrived live (update or own send). Inside a complete window
    /// it joins the rows; while newer replies are still unloaded an
    /// incoming reply only moves the counters, and an own send replaces the
    /// window so the newest page shows it (tdesktop `finishSending` →
    /// `showAtEnd`). Returns whether the row was stored.
    pub(crate) fn note_live(&mut self, row: HistoryMessage) -> bool {
        let incoming = !row.is_outgoing;
        if row.id.0 > 0 {
            self.last_message_id = self.last_message_id.max(row.id.0);
            if incoming
                && row.id.0 > self.last_read_inbox_message_id
                && !self.history.messages.contains_key(&row.id.0)
            {
                self.unread_count += 1;
            }
        }
        if self.history.has_newer() {
            if incoming {
                return false;
            }
            self.reset_window();
        }
        self.history.upsert(row);
        true
    }

    /// Whether the older (or first) page answered by `request` is the one
    /// the thread waits for: the window's older end holds it. Any other is
    /// from a window that is gone.
    pub(crate) fn takes_older_page(&self, request: RequestId) -> bool {
        self.history.older == OlderEnd::Asking(request)
    }

    /// Drop the loaded replies so the newest page can load; the root rows
    /// stay (they are the pinned bar), own sends still in flight stay (they
    /// belong to the newest end, as tdesktop's `appendClientSideMessages`),
    /// the counters stay.
    pub(crate) fn reset_window(&mut self) {
        let root_ids = &self.root_ids;
        self.history
            .messages
            .retain(|id, _| *id < 0 || root_ids.contains(id));
        self.history.reopen_oldest();
        self.history.next_from_message_id = MessageId(0);
        self.history.reader = ReaderPosition::Tail;
        self.history.newer = NewerEnd::AtLatest;
        // Every way out of the older end: the page out is forgotten, a
        // failure is forgiven.
        self.history.forget_older();
        self.history.reopen_older();
        if self.status == ThreadStatus::Ready {
            self.status = ThreadStatus::ReloadNeeded;
        }
        self.history.window_epoch = self.history.window_epoch.wrapping_add(1);
    }
}

/// The context-menu entry of a group message with replies (tdesktop
/// `lng_replies_view` / `lng_replies_view_thread`).
pub fn replies_menu_label(count: i32) -> String {
    if count <= 0 {
        tr(keys::REPLIES_VIEW_THREAD).to_owned()
    } else {
        trn(keys::REPLIES_VIEW, count)
    }
}

/// tdesktop `lng_comments_header*` / `lng_replies_header*`.
pub fn thread_count_label(count: i32, comments: bool) -> String {
    match (count, comments) {
        (n, true) if n <= 0 => tr(keys::COMMENTS_HEADER_NONE).to_owned(),
        (n, false) if n <= 0 => tr(keys::REPLIES_HEADER_NONE).to_owned(),
        (n, true) => trn(keys::COMMENTS_HEADER, n),
        (n, false) => trn(keys::REPLIES_HEADER, n),
    }
}

/// The label of the bar under a channel post (tdesktop
/// `lng_comments_open_count*` / `lng_comments_open_none`).
pub fn comments_bar_label(count: i32) -> String {
    if count <= 0 {
        tr(keys::COMMENTS_OPEN_NONE).to_owned()
    } else {
        trn(keys::COMMENTS_OPEN_COUNT, count)
    }
}

/// The label of the replies link under a group message.
pub fn replies_link_label(count: i32) -> String {
    trn(keys::REPLIES_HEADER, count)
}
