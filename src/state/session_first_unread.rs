//! The first unread message of the view in place: the one source the
//! jump-down button asks both whether there is one to go to and where it is
//! (issue 1689). As in Telegram Desktop it is the first incoming message
//! after the read position; the reader's own messages are passed over
//! (`History::calculateFirstUnreadMessage`, `ChatWidget::listMessagesBar`).

use super::session_jump::JumpView;
use super::*;

/// Where the first unread message is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstUnread {
    /// Nothing unread.
    Nothing,
    /// It is `message`, in the loaded window, which reaches back to the
    /// read position `read`.
    Loaded { read: MessageId, message: MessageId },
    /// The window starts after the read position: it has to load around it.
    Before { read: MessageId },
    /// The window reaches the read position and holds no unread message yet;
    /// newer pages have to load.
    After { read: MessageId },
}

impl Session {
    /// [`FirstUnread`] of the view in place of `chat_id`. `searched`: no
    /// unread message lies at or before it (newer pages already looked
    /// through, whose rows the window may have dropped since); 0 for none.
    pub fn first_unread(&self, chat_id: ChatId, searched: MessageId) -> FirstUnread {
        let view = self.current_jump_view(chat_id);
        let Some(read) = self.unread_read_position(chat_id, view) else {
            return FirstUnread::Nothing;
        };
        let read = MessageId(read.0.max(searched.0));
        let (rows, complete, has_newer, roots): (_, bool, bool, &[i64]) = match view {
            JumpView::History => {
                let history = self.histories.get(&chat_id.0);
                (
                    history.map(|h| &h.messages),
                    history.is_some_and(HistoryState::loaded_complete),
                    self.history_has_newer(chat_id),
                    &[],
                )
            }
            JumpView::Topic(topic) => {
                let history = self.threads.topic_histories.get(&(chat_id.0, topic));
                (
                    history.map(|h| &h.messages),
                    history.is_some_and(TopicHistory::loaded_complete),
                    history.is_some_and(TopicHistory::has_newer),
                    &[],
                )
            }
            JumpView::Thread(_) => match self.thread_for_chat(chat_id) {
                Some(thread) => (
                    Some(&thread.history.messages),
                    thread.history.loaded_complete(),
                    thread.history.has_newer(),
                    thread.root_ids.as_slice(),
                ),
                None => return FirstUnread::Nothing,
            },
            JumpView::Sublist(_) | JumpView::Tagged => return FirstUnread::Nothing,
        };
        let server =
            |message: &&HistoryMessage| message.id.0 > 0 && !message.pending() && !message.failed();
        let covers = complete
            || rows
                .and_then(|rows| rows.values().find(server))
                .is_some_and(|oldest| oldest.id.0 <= read.0);
        if !covers {
            return FirstUnread::Before { read };
        }
        let first = rows.and_then(|rows| {
            rows.values()
                .filter(server)
                .find(|m| !m.is_outgoing && m.id.0 > read.0 && !roots.contains(&m.id.0))
        });
        match first {
            Some(message) => FirstUnread::Loaded {
                read,
                message: message.id,
            },
            None if has_newer => FirstUnread::After { read },
            None => FirstUnread::Nothing,
        }
    }

    /// The view's read position while it has unread messages.
    fn unread_read_position(&self, chat_id: ChatId, view: JumpView) -> Option<MessageId> {
        match view {
            JumpView::History => {
                if let Some(anchor) = self.direct_topic_unread_anchor(chat_id) {
                    return anchor;
                }
                let chat = self.chats.get(&chat_id.0)?;
                // A chat never read: everything in it is unread (tdesktop
                // `_inboxReadBefore` 1).
                chat.unread_anchor().or_else(|| {
                    (chat.unread_count > 0 && chat.last_read_inbox_message_id.0 == 0)
                        .then_some(MessageId(0))
                })
            }
            JumpView::Topic(topic) => self.topic_unread_anchor(chat_id, topic),
            // Nothing read yet counts from the root (tdesktop
            // `computeInboxReadTillFull`).
            JumpView::Thread(_) => {
                let thread = self.thread_for_chat(chat_id)?;
                (thread.unread_count > 0).then_some(MessageId(
                    thread.last_read_inbox_message_id.max(thread.thread_id),
                ))
            }
            JumpView::Sublist(_) | JumpView::Tagged => None,
        }
    }

    /// The newest server message the view in place holds; 0 for none. Read
    /// from the window itself: the rows drawn may still be a replaced one's.
    pub fn newest_loaded_in_view(&self, chat_id: ChatId) -> MessageId {
        self.shown_history(chat_id)
            .and_then(|rows| {
                rows.values()
                    .rev()
                    .find(|m| m.id.0 > 0 && !m.pending() && !m.failed())
            })
            .map_or(MessageId(0), |m| m.id)
    }

    /// The oldest server message the chat's own window holds; 0 for none.
    pub fn oldest_loaded_in_chat(&self, chat_id: ChatId) -> MessageId {
        self.histories
            .get(&chat_id.0)
            .and_then(HistoryState::oldest_id)
            .unwrap_or(MessageId(0))
    }

    /// Put the "Unread messages" bar after `read` in the view in place and
    /// have the view land on it again (a new window epoch).
    pub fn show_unread_bar(&mut self, chat_id: ChatId, read: MessageId) {
        match self.current_jump_view(chat_id) {
            JumpView::History => {
                let history = self.histories.entry(chat_id.0).or_default();
                history.unread_open.show_bar(read);
                history.window_epoch = history.window_epoch.wrapping_add(1);
            }
            JumpView::Topic(topic) => {
                let history = self.topic_history_entry(chat_id, topic);
                history.unread_anchor = Some(read);
                history.window_epoch = history.window_epoch.wrapping_add(1);
            }
            JumpView::Thread(_) => {
                if let Some(thread) = self.threads.thread.as_mut() {
                    thread.unread_anchor = Some(read);
                    thread.history.window_epoch = thread.history.window_epoch.wrapping_add(1);
                }
            }
            JumpView::Sublist(_) | JumpView::Tagged => {}
        }
    }
}
