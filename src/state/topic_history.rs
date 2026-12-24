//! Per-topic history of a forum supergroup.
use super::*;

/// Phase 5.1: per-topic history for a forum supergroup, fetched with
/// `searchChatMessages` (`topic_id = messageTopicForum`, empty query).
/// `next_from_message_id` pages older messages the same way `foundChatMessages`
/// does for in-chat search; `loaded_complete` once a page returns
/// `next_from_message_id` 0 (or an empty page). The window is capped at
/// both ends like the main history (`topic_window`).
#[derive(Debug)]
pub struct TopicHistory {
    pub messages: HistoryMessages,
    pub next_from_message_id: MessageId,
    /// Subsection tabs: `foundChatMessages.total_count` of the latest
    /// page — the topic header's "N messages".
    pub total_count: i32,
    /// Ids deleted while this history was loaded (or when it was not): a
    /// stale page cannot bring them back, and the composer reads them as
    /// "the message is gone" (`Session::message_deleted`).
    pub tombstones: HashSet<i64>,
    pub reader: ReaderPosition,
    /// The newer end: while it stops short of the newest message, newer
    /// pages load as the reader scrolls down and live messages wait
    /// outside the window; a failed page stops auto-paging until a jump.
    pub newer: NewerEnd,
    /// The older end: reached the start, or the last older page failed
    /// and auto-paging stops until a jump.
    pub older: OlderEnd,
    /// The newest server id known to lie past the window's newest end
    /// (trimmed away or held out while `has_newer`).
    pub latest_seen: i64,
    /// Bumped whenever the window is replaced, so the UI re-anchors its
    /// scroll.
    pub window_epoch: u64,
    /// The unread divider goes above the first incoming message after this
    /// id: set by the jump-down button, gone with the window or the topic.
    pub unread_anchor: Option<MessageId>,
}

impl Default for TopicHistory {
    fn default() -> Self {
        Self {
            messages: HistoryMessages::default(),
            next_from_message_id: MessageId(0),
            total_count: 0,
            tombstones: HashSet::new(),
            reader: ReaderPosition::Tail,
            newer: NewerEnd::AtLatest,
            older: OlderEnd::Open,
            latest_seen: 0,
            window_epoch: 0,
            unread_anchor: None,
        }
    }
}

impl TopicHistory {
    /// A page reached the start of the topic.
    pub fn loaded_complete(&self) -> bool {
        self.older == OlderEnd::Complete
    }

    /// The window stops short of the newest message.
    pub fn has_newer(&self) -> bool {
        self.newer != NewerEnd::AtLatest
    }

    /// The last newer page failed.
    pub fn newer_failed(&self) -> bool {
        self.newer == NewerEnd::Failed
    }

    /// A page reached the start of the topic: nothing older to ask for.
    pub fn mark_complete(&mut self) {
        self.older = OlderEnd::Complete;
    }

    /// The oldest end was trimmed away: scrolling up pages it again.
    pub fn reopen_oldest(&mut self) {
        if self.older == OlderEnd::Complete {
            self.older = OlderEnd::Open;
        }
    }

    /// The last older page failed (nothing to fail once the start is
    /// reached). Callers settle the page they wait for first
    /// ([`Self::settle_older`]), so only that page's failure gets here.
    pub fn fail_older(&mut self) {
        if matches!(self.older, OlderEnd::Open | OlderEnd::Asking(_)) {
            self.older = OlderEnd::Failed;
        }
    }

    /// The older page that was out is forgotten (its end of the window
    /// moved): the end is open again.
    pub fn forget_older(&mut self) {
        if matches!(self.older, OlderEnd::Asking(_)) {
            self.older = OlderEnd::Open;
        }
    }

    /// An older page went out as request `id`.
    pub fn ask_older(&mut self, id: RequestId) {
        if self.older == OlderEnd::Open {
            self.older = OlderEnd::Asking(id);
        }
    }

    /// The older page `id` answered or failed: whether it is the one this
    /// window waits for (a stale one is dropped). The end is open again.
    pub fn settle_older(&mut self, id: RequestId) -> bool {
        if self.older == OlderEnd::Asking(id) {
            self.older = OlderEnd::Open;
            return true;
        }
        false
    }

    /// An older page request is out.
    pub fn asking_older(&self) -> bool {
        matches!(self.older, OlderEnd::Asking(_))
    }

    /// Reopen the older end after a failure (a retry, a landed page or
    /// re-selecting the topic).
    pub fn reopen_older(&mut self) {
        if self.older == OlderEnd::Failed {
            self.older = OlderEnd::Open;
        }
    }

    /// Whether a message past the window's newest end is known: the window
    /// stops short of it (`true`), or reaches the latest (`false`). A
    /// failed newer page stays failed while newer messages remain.
    pub fn newer_exists(&mut self, exists: bool) {
        self.newer = match (exists, self.newer) {
            (true, NewerEnd::Failed) => NewerEnd::Failed,
            (true, _) => NewerEnd::More,
            (false, _) => NewerEnd::AtLatest,
        };
    }

    /// The newer page failed: paging stops until a jump.
    pub fn fail_newer(&mut self) {
        self.newer = NewerEnd::Failed;
    }

    /// A jump asks for newer pages again.
    pub fn retry_newer(&mut self) {
        if self.newer == NewerEnd::Failed {
            self.newer = NewerEnd::More;
        }
    }

    /// Drop a deleted row and remember the id.
    pub(crate) fn remove(&mut self, id: MessageId, permanent: bool) {
        self.messages.remove(&id.0);
        if permanent {
            self.tombstones.insert(id.0);
        }
    }

    pub fn is_tombstone(&self, id: MessageId) -> bool {
        self.tombstones.contains(&id.0)
    }

    pub fn ordered(&self) -> Vec<&HistoryMessage> {
        self.messages.values().collect()
    }

    /// Parity slice 4: live topic messages (incoming updates and own
    /// sends) land here when the topic is loaded. Entries are only ever
    /// created by the `GetTopicHistory` fetch — upserting into a missing
    /// topic would corrupt the paging cursor.
    pub(crate) fn upsert(&mut self, message: HistoryMessage) {
        if self.tombstones.contains(&message.id.0) {
            return;
        }
        self.messages.insert(message.id.0, message);
    }

    /// Parity slice 4: `updateMessageSendSucceeded` / `Failed` replace the
    /// pending row, mirroring `HistoryState::replace_id`.
    pub(crate) fn replace_id(&mut self, old: MessageId, new_message: HistoryMessage) {
        self.messages.remove(&old.0);
        // The window stops short of the newest (a jump landed while the send
        // was out): stored now, the message would sit past a gap and pass for
        // the newest row. The newer pages bring it.
        let sent = new_message.id.0 > 0 && !new_message.pending() && !new_message.failed();
        if sent
            && self.has_newer()
            && self
                .newest_loaded_id()
                .is_none_or(|newest| new_message.id.0 > newest.0)
        {
            self.latest_seen = self.latest_seen.max(new_message.id.0);
            return;
        }
        self.upsert(new_message);
    }
}
