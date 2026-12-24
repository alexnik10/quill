//! The jump-down button and the chat picked again from the list: towards
//! the first unread message while it is below the view, else to the end
//! (tdesktop `CornerButtons::downClick`,
//! `insideJumpToEndInsteadOfToUnread`, `jumpToBottomInsteadOfUnread`).
//! Whether there is one and where it is both come from
//! [`quill::state::Session::first_unread`].

use super::*;
use quill::ids::RequestId;
use quill::state::{FirstUnread, HistoryViewId};

/// The view a press was made in.
#[derive(Debug, Clone)]
pub(in crate::ui) struct SeekFrom {
    chat: ChatId,
    view: HistoryViewId,
    /// The session's jump counter at the press: a later jump takes over.
    jumps_seen: u64,
    /// The top message on screen at the press: the view never goes above it.
    top: Option<MessageId>,
}

/// Where the last press towards unread messages got to.
#[derive(Debug, Clone, Default)]
pub(in crate::ui) enum UnreadSeek {
    #[default]
    Idle,
    /// The page around the read position is loading.
    Around { from: SeekFrom, request: RequestId },
    /// Newer pages are loading; nothing unread lies up to `searched`.
    Newer {
        from: SeekFrom,
        searched: MessageId,
        request: RequestId,
    },
    /// A chat never read: the one page older than `oldest` is loading, to
    /// say whether the page around message 1 was its start.
    Older {
        from: SeekFrom,
        oldest: MessageId,
        request: RequestId,
    },
    /// The press showed `message` under the bar. While it is on screen the
    /// next press goes to the end.
    Reached { from: SeekFrom, message: MessageId },
}

impl UnreadSeek {
    fn parts(&self) -> Option<(&SeekFrom, RequestId)> {
        match self {
            Self::Idle | Self::Reached { .. } => None,
            Self::Around { from, request }
            | Self::Newer { from, request, .. }
            | Self::Older { from, request, .. } => Some((from, *request)),
        }
    }
}

impl QuillApp {
    /// The jump-down button: the first unread message under the "Unread
    /// messages" bar while it is still below the view, else the latest, so
    /// a second press goes to the bottom.
    pub(in crate::ui) fn jump_down_messages(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.session_mut() {
            session.cancel_jump();
        }
        // Already on the way there.
        if self.seeking_here() {
            return;
        }
        let chat = self.session().and_then(|session| session.open_chat_id());
        let Some((chat, found)) =
            chat.and_then(|chat| self.unread_below_view(chat).map(|found| (chat, found)))
        else {
            self.jump_to_latest_messages(cx);
            return;
        };
        self.end_landing();
        let top = self
            .history
            .scroll_view_probe
            .get()
            .and_then(|(first, _)| self.history.rows.get(first))
            .and_then(HistoryRow::first_id);
        self.seek_unread(chat, found, top, cx);
        cx.notify();
    }

    /// The first unread message of the open view while a press would go to
    /// it: it starts below the view, or past the loaded window. Once it is
    /// on screen or above, or while the one the last press showed still is,
    /// the way down is to the end.
    pub(in crate::ui) fn unread_below_view(&self, chat: ChatId) -> Option<FirstUnread> {
        let session = self.session()?;
        let found = session.first_unread(chat, MessageId(0));
        let (first, last) = self.history.scroll_view_probe.get()?;
        let rows = &self.history.rows;
        if let UnreadSeek::Reached { from, message } = &self.chat_ui.unread_seek
            && from.holds(session)
            && rows
                .iter()
                .position(|row| row.contains(*message))
                .is_some_and(|ix| (first..=last).contains(&ix))
        {
            return None;
        }
        let below = match found {
            FirstUnread::Nothing => false,
            FirstUnread::Loaded { message, .. } => rows
                .iter()
                .position(|row| row.contains(message))
                .is_none_or(|ix| ix > last),
            FirstUnread::After { .. } => true,
            // The window starts after the read position: an incoming
            // message at or above the view's end means the first unread
            // one is there or above it.
            FirstUnread::Before { read } => !rows.iter().take(last.saturating_add(1)).any(|row| {
                row.messages()
                    .iter()
                    .any(|m| !m.is_outgoing && m.id.0 > read.0)
            }),
        };
        below.then_some(found)
    }

    /// Take a step to `found` and remember where that got to.
    fn seek_unread(
        &mut self,
        chat: ChatId,
        found: FirstUnread,
        top: Option<MessageId>,
        cx: &mut Context<Self>,
    ) {
        // The position held while a page loaded would take the bar's place.
        self.forget_scroll_on_return_to_latest();
        let newest = self
            .session()
            .map_or(MessageId(0), |session| session.newest_loaded_in_view(chat));
        let sent = if let Some(live) = self.live.as_mut() {
            live.driver.step_to_first_unread(found).ok().flatten()
        } else {
            // The demo history is all in memory: no page to load.
            if let (Some(session), FirstUnread::Loaded { read, .. }) =
                (self.demo_session.as_mut(), found)
            {
                session.show_unread_bar(chat, read);
            }
            None
        };
        let Some(session) = self.session() else {
            return;
        };
        let from = SeekFrom {
            chat,
            view: session.history_view_id(chat),
            jumps_seen: session.search.chat_search.jump_serial,
            top,
        };
        // No page to wait for, and none that can be asked: the end.
        let stuck = self.live.is_some()
            && sent.is_none()
            && matches!(
                found,
                FirstUnread::Before { .. } | FirstUnread::After { .. }
            );
        if stuck {
            self.chat_ui.unread_seek = UnreadSeek::Idle;
            self.jump_to_latest_messages(cx);
            return;
        }
        self.chat_ui.unread_seek = match (found, sent) {
            (FirstUnread::Loaded { message, .. }, _) => UnreadSeek::Reached { from, message },
            (FirstUnread::Before { .. }, Some(request)) => UnreadSeek::Around { from, request },
            (FirstUnread::After { .. }, Some(request)) => UnreadSeek::Newer {
                from,
                searched: newest,
                request,
            },
            _ => UnreadSeek::Idle,
        };
    }

    /// Whether a press in the view in place is still loading.
    fn seeking_here(&self) -> bool {
        self.chat_ui
            .unread_seek
            .parts()
            .zip(self.session())
            .is_some_and(|((from, request), session)| {
                session.requests.get(request).is_some() && from.holds(session)
            })
    }

    /// Run by every window's frame: the page a press waited for is in (or
    /// gone), so look again.
    pub(in crate::ui) fn advance_unread_seek(&mut self, cx: &mut Context<Self>) {
        let (Some((from, request)), Some(session)) =
            (self.chat_ui.unread_seek.parts(), self.session())
        else {
            return;
        };
        if !from.holds(session) {
            self.chat_ui.unread_seek = UnreadSeek::Idle;
            return;
        }
        if session.requests.get(request).is_some() {
            return;
        }
        let (chat, top) = (from.chat, from.top);
        let (searched, around, older_from) = match &self.chat_ui.unread_seek {
            UnreadSeek::Newer { searched, .. } => (*searched, false, None),
            UnreadSeek::Around { .. } => (MessageId(0), true, None),
            UnreadSeek::Older { oldest, .. } => (MessageId(0), false, Some(*oldest)),
            UnreadSeek::Idle | UnreadSeek::Reached { .. } => return,
        };
        let mut found = session.first_unread(chat, searched);
        let newest = session.newest_loaded_in_view(chat);
        let oldest = session.oldest_loaded_in_chat(chat);
        // The older page brought more and the start is still not in: the
        // walk ends here, at the first incoming message held.
        if let FirstUnread::Before { read } = found
            && older_from.is_some_and(|from| oldest.0 < from.0)
            && let Some(message) = session
                .histories
                .get(&chat.0)
                .and_then(quill::state::HistoryState::unread_bar_message)
        {
            found = FirstUnread::Loaded { read, message };
        }
        self.chat_ui.unread_seek = UnreadSeek::Idle;
        match found {
            // Never up: an unread message above where the press was made
            // has been passed.
            FirstUnread::Loaded { message, .. } if top.is_some_and(|top| message.0 < top.0) => {
                self.jump_to_latest_messages(cx);
            }
            FirstUnread::Nothing => self.jump_to_latest_messages(cx),
            FirstUnread::Loaded { .. } => self.seek_unread(chat, found, top, cx),
            // Never read: the page from message 1 need not be the start,
            // and only one older page is asked to find out.
            FirstUnread::Before { read } if around && read.0 == 0 && oldest.0 > 0 => {
                self.seek_older(chat, oldest, top);
            }
            // The page asked for did not bring the read position in: it
            // failed, or the walk is over. Asking again would only loop.
            FirstUnread::Before { .. } if around || older_from.is_some() => {}
            // A newer page that brought nothing new failed.
            FirstUnread::After { .. }
                if !around && older_from.is_none() && newest.0 <= searched.0 => {}
            FirstUnread::Before { .. } | FirstUnread::After { .. } => {
                self.seek_unread(chat, found, top, cx)
            }
        }
        cx.notify();
    }

    /// Ask for the page older than `oldest` and wait for it.
    fn seek_older(&mut self, chat: ChatId, oldest: MessageId, top: Option<MessageId>) {
        let sent = self
            .live
            .as_mut()
            .and_then(|live| live.driver.load_older_for_unread().ok().flatten());
        let (Some(request), Some(session)) = (sent, self.session()) else {
            return;
        };
        let from = SeekFrom {
            chat,
            view: session.history_view_id(chat),
            jumps_seen: session.search.chat_search.jump_serial,
            top,
        };
        self.chat_ui.unread_seek = UnreadSeek::Older {
            from,
            oldest,
            request,
        };
    }

    /// The reader took over, or went elsewhere: the press is over.
    pub(in crate::ui) fn cancel_unread_seek(&mut self) {
        self.chat_ui.unread_seek = UnreadSeek::Idle;
    }
}

impl SeekFrom {
    /// Whether the view in place is still the one the press was made in.
    fn holds(&self, session: &quill::state::Session) -> bool {
        session.open_chat_id() == Some(self.chat)
            && session.history_view_id(self.chat) == self.view
            && session.search.chat_search.jump_serial == self.jumps_seen
    }
}
