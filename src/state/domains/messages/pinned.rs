//! Per-chat pinned messages list, total count, and older-page cursor.
//!
//! The initial fetch (`RequestPurpose::GetPinnedMessages`) populates
//! [`PinnedMessagesData`] inside `Fetch<PinnedMessagesData>`. When a chat has
//! more than one page (>100) of pinned messages, scrolling up in the Pinned
//! Messages view requests older pages through `MessagesPurpose::GetPinnedMessagesMore`,
//! tracked by [`PinnedOlder`] with an explicit `RequestId`.
#![deny(clippy::indexing_slicing)]

use crate::ids::{MessageId, RequestId};
use crate::state::HistoryMessage;
use std::collections::HashSet;

/// Pagination state for older pinned messages beyond the first page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PinnedOlder {
    /// More older pinned messages exist starting at `next_from_message_id`.
    More { next_from_message_id: MessageId },
    /// An older-page request is in flight under `request`.
    Loading {
        request: RequestId,
        next_from_message_id: MessageId,
    },
    /// The last older-page request failed and can be retried.
    Failed { next_from_message_id: MessageId },
    /// Every pinned message has been loaded.
    #[default]
    Complete,
}

impl PinnedOlder {
    pub fn is_loading(self) -> bool {
        matches!(self, Self::Loading { .. })
    }

    pub fn is_failed(self) -> bool {
        matches!(self, Self::Failed { .. })
    }

    pub fn has_more(self) -> bool {
        !matches!(self, Self::Complete)
    }

    /// Whether scrolling to the top should automatically request the next
    /// older page (`More` only — never `Failed`, which requires an explicit
    /// user Retry click).
    pub fn can_auto_load(self) -> bool {
        matches!(
            self,
            Self::More {
                next_from_message_id
            } if next_from_message_id.0 != 0
        )
    }

    /// Cursor for an automatic scroll-triggered older page (`More` only).
    pub fn auto_cursor(self) -> Option<MessageId> {
        match self {
            Self::More {
                next_from_message_id,
            } if next_from_message_id.0 != 0 => Some(next_from_message_id),
            _ => None,
        }
    }

    /// Cursor for an explicit Retry click (`More` or `Failed`).
    pub fn retry_cursor(self) -> Option<MessageId> {
        match self {
            Self::More {
                next_from_message_id,
            }
            | Self::Failed {
                next_from_message_id,
            } if next_from_message_id.0 != 0 => Some(next_from_message_id),
            _ => None,
        }
    }
}

/// Fetched pinned messages of a chat, newest first, along with the server's
/// `total_count` and older-page cursor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PinnedMessagesData {
    /// Pinned messages loaded so far, sorted newest first (`id` descending).
    pub messages: Vec<HistoryMessage>,
    /// Server-reported total pinned message count (`foundChatMessages.total_count`),
    /// always at least `messages.len()`.
    pub total_count: usize,
    /// State of loading older pinned messages beyond the first page.
    pub older: PinnedOlder,
}

impl PinnedMessagesData {
    /// Build from the first `foundChatMessages` page.
    pub fn from_first_page(
        mut messages: Vec<HistoryMessage>,
        total_count: i32,
        next_from_message_id: MessageId,
    ) -> Self {
        messages.sort_by_key(|row| std::cmp::Reverse(row.id.0));
        dedup_sorted_desc(&mut messages);
        let total_count = usize::try_from(total_count)
            .unwrap_or(0)
            .max(messages.len());
        let older = if next_from_message_id.0 != 0 && !messages.is_empty() {
            PinnedOlder::More {
                next_from_message_id,
            }
        } else {
            PinnedOlder::Complete
        };
        Self {
            messages,
            total_count,
            older,
        }
    }

    /// Build a single-page complete list (for tests or cleared state).
    pub fn complete(mut messages: Vec<HistoryMessage>) -> Self {
        messages.sort_by_key(|row| std::cmp::Reverse(row.id.0));
        dedup_sorted_desc(&mut messages);
        let total_count = messages.len();
        Self {
            messages,
            total_count,
            older: PinnedOlder::Complete,
        }
    }

    /// Mark an automatic scroll-triggered older-page request as in flight
    /// under `request` (`More` only; returns `None` when `Failed`).
    pub fn begin_older(&mut self, request: RequestId) -> Option<MessageId> {
        let cursor = self.older.auto_cursor()?;
        self.older = PinnedOlder::Loading {
            request,
            next_from_message_id: cursor,
        };
        Some(cursor)
    }

    /// Mark an explicit user-triggered retry of a failed older-page request as
    /// in flight under `request`.
    pub fn begin_older_retry(&mut self, request: RequestId) -> Option<MessageId> {
        let cursor = self.older.retry_cursor()?;
        self.older = PinnedOlder::Loading {
            request,
            next_from_message_id: cursor,
        };
        Some(cursor)
    }

    /// Apply a `GetPinnedMessagesMore` answer only if its `RequestId` matches
    /// the in-flight older-page request.
    pub fn accept_older_page(
        &mut self,
        request: RequestId,
        rows: Vec<HistoryMessage>,
        total_count: i32,
        next_from_message_id: MessageId,
    ) -> bool {
        let PinnedOlder::Loading {
            request: waiting,
            next_from_message_id: prev_cursor,
        } = self.older
        else {
            return false;
        };
        if waiting != request {
            return false;
        }
        let mut seen: HashSet<i64> = self.messages.iter().map(|m| m.id.0).collect();
        let mut added = 0usize;
        for row in rows {
            if seen.insert(row.id.0) {
                self.messages.push(row);
                added = added.saturating_add(1);
            }
        }
        self.messages.sort_by_key(|row| std::cmp::Reverse(row.id.0));
        if let Ok(reported) = usize::try_from(total_count)
            && reported > 0
        {
            self.total_count = reported.max(self.messages.len());
        } else {
            self.total_count = self.total_count.max(self.messages.len());
        }
        self.older =
            if next_from_message_id.0 == 0 || added == 0 || next_from_message_id == prev_cursor {
                PinnedOlder::Complete
            } else {
                PinnedOlder::More {
                    next_from_message_id,
                }
            };
        true
    }

    /// Settle a failed older-page request matched by `request`.
    pub fn fail_older(&mut self, request: RequestId) -> bool {
        let PinnedOlder::Loading {
            request: waiting,
            next_from_message_id,
        } = self.older
        else {
            return false;
        };
        if waiting != request {
            return false;
        }
        self.older = PinnedOlder::Failed {
            next_from_message_id,
        };
        true
    }

    /// Remove unpinned or deleted messages from the loaded list and adjust
    /// `total_count`. Any in-flight older page is invalidated so its stale
    /// answer cannot re-introduce removed messages.
    pub fn remove_messages(&mut self, ids: &[MessageId]) {
        if ids.is_empty() {
            return;
        }
        let before = self.messages.len();
        self.messages.retain(|m| !ids.contains(&m.id));
        let removed = before.saturating_sub(self.messages.len());
        self.total_count = self
            .total_count
            .saturating_sub(removed)
            .max(self.messages.len());
        if let PinnedOlder::Loading {
            next_from_message_id,
            ..
        } = self.older
        {
            self.older = PinnedOlder::More {
                next_from_message_id,
            };
        }
    }
}

fn dedup_sorted_desc(messages: &mut Vec<HistoryMessage>) {
    messages.dedup_by_key(|row| row.id.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::ChatId;
    use crate::state::SendState;
    use crate::telegram::envelope::MessageContent;

    fn msg(id: i64) -> HistoryMessage {
        HistoryMessage {
            id: MessageId(id),
            chat_id: ChatId(10),
            sender: None,
            is_outgoing: false,
            is_pinned: true,
            date: 1_700_000_000 + id as i32,
            content: MessageContent::Text(crate::telegram::envelope::TextContent {
                text: format!("pinned {id}"),
                entities: Vec::new(),
                link_preview: None,
                link_preview_options: None,
                animated: None,
            }),
            reply_to: None,
            forward_info: None,
            interaction_info: None,
            send: SendState::Delivered,
            media_album_id: 0,
            reply_markup: None,
            self_destruct: None,
            auto_delete: None,
            author_signature: None,
            ephemeral: None,
            extras: Default::default(),
        }
    }

    #[test]
    fn first_page_preserves_total_count_and_cursor() {
        let page =
            PinnedMessagesData::from_first_page(vec![msg(100), msg(200)], 145, MessageId(100));
        assert_eq!(page.total_count, 145);
        assert_eq!(
            page.messages.iter().map(|m| m.id.0).collect::<Vec<_>>(),
            vec![200, 100]
        );
        assert_eq!(
            page.older,
            PinnedOlder::More {
                next_from_message_id: MessageId(100)
            }
        );
    }

    #[test]
    fn older_page_matches_request_id_and_merges_descending() {
        let mut page =
            PinnedMessagesData::from_first_page(vec![msg(200), msg(150)], 145, MessageId(150));
        let req = RequestId(7);
        assert_eq!(page.begin_older(req), Some(MessageId(150)));
        assert!(page.older.is_loading());
        // Duplicate begin while loading returns None.
        assert_eq!(page.begin_older(RequestId(8)), None);

        // Stale request id is ignored.
        assert!(!page.accept_older_page(RequestId(99), vec![msg(50)], 145, MessageId(0)));
        assert_eq!(page.messages.len(), 2);

        // Matching request id merges and deduplicates.
        assert!(page.accept_older_page(req, vec![msg(150), msg(100), msg(50)], 145, MessageId(0)));
        assert_eq!(
            page.messages.iter().map(|m| m.id.0).collect::<Vec<_>>(),
            vec![200, 150, 100, 50]
        );
        assert_eq!(page.total_count, 145);
        assert_eq!(page.older, PinnedOlder::Complete);
    }

    #[test]
    fn failed_older_page_can_retry_and_unpin_invalidates_inflight() {
        let mut page =
            PinnedMessagesData::from_first_page(vec![msg(200), msg(150)], 10, MessageId(150));
        let req1 = RequestId(1);
        assert_eq!(page.begin_older(req1), Some(MessageId(150)));
        assert!(!page.fail_older(RequestId(99)));
        assert!(page.fail_older(req1));
        assert!(page.older.is_failed());
        assert!(!page.older.can_auto_load());
        // Automatic scroll load must NOT fire on Failed (no infinite retry loop).
        assert_eq!(page.begin_older(RequestId(98)), None);

        // Explicit Retry works from Failed.
        let req2 = RequestId(2);
        assert_eq!(page.begin_older_retry(req2), Some(MessageId(150)));
        assert!(page.older.is_loading());

        // Unpinning while loading decrements total_count and invalidates req2.
        page.remove_messages(&[MessageId(200)]);
        assert_eq!(page.total_count, 9);
        assert_eq!(page.messages.len(), 1);
        assert_eq!(
            page.older,
            PinnedOlder::More {
                next_from_message_id: MessageId(150)
            }
        );
        assert!(!page.accept_older_page(req2, vec![msg(100)], 10, MessageId(0)));
    }
}
