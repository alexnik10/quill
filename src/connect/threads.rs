//! Connect driver: channel comments and group reply threads.
use super::*;
use crate::ids::{ChatId, MessageId, RequestId};
use crate::state::{OlderEnd, RequestPurpose, ThreadAsker, ThreadStatus, ThreadsPurpose};
use crate::telegram::requests::{
    get_message_thread, get_message_thread_history, route_into_thread,
};

/// Page size of `getMessageThreadHistory` (TDLib may return fewer).
const THREAD_PAGE: i32 = 50;

impl<S: JsonSender> ConnectDriver<S> {
    /// Open the comment / reply thread of `message_id` in `chat_id`
    /// (`getMessageThread`). The thread view appears once TDLib answers;
    /// the UI then moves to the thread's chat (`switch_to_thread_chat`).
    pub fn open_thread(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.open_thread_for(chat_id, message_id, ThreadAsker::Nobody)
    }

    /// `open_thread` for the window that asked: its frame takes the thread
    /// on once it resolved.
    pub fn open_thread_for(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        asker: ThreadAsker,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || message_id.0 <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        if let Some(thread) = self.session.threads.thread.as_mut()
            && thread.origin_chat_id == chat_id
            && thread.origin_message_id == message_id
            && !matches!(thread.status, ThreadStatus::Failed(_))
        {
            // The same thread asked for again: the window that asks now
            // takes it.
            thread.asker = asker;
            return Ok(None);
        }
        let _ = self.cancel_outgoing_typing();
        let extra = self.session.begin_thread_for(chat_id, message_id, asker);
        if let Err(err) = self
            .sender
            .send_json(&get_message_thread(extra, chat_id, message_id))
        {
            self.session.requests.take(extra);
            self.session.threads.thread = None;
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Retry a failed thread open.
    pub fn retry_thread(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some((chat_id, message_id, asker)) =
            self.session.threads.thread.as_ref().map(|thread| {
                (
                    thread.origin_chat_id,
                    thread.origin_message_id,
                    thread.asker,
                )
            })
        else {
            return Ok(None);
        };
        // The failed pane stays if the request cannot go out.
        let failed = self.session.threads.thread.take();
        let sent = self.open_thread_for(chat_id, message_id, asker);
        if sent.is_err() {
            self.session.threads.thread = failed;
        }
        sent
    }

    /// The Retry strip at the thread's newer end.
    pub fn retry_thread_newer(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if let Some(thread) = self.session.threads.thread.as_mut() {
            thread.history.retry_newer();
        }
        self.fetch_thread_history_newer()
    }

    /// The "Couldn't load older messages · Retry" strip of a thread that
    /// has rows: the failed older page is asked for again.
    pub fn retry_thread_older(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if let Some(thread) = self.session.threads.thread.as_mut() {
            thread.history.reopen_older();
        }
        self.fetch_thread_history()
    }

    /// The thread lives in another chat than the open one: close the open
    /// chat in TDLib and open the thread's (the discussion group of a
    /// channel post). Called by the UI after it has saved the composer
    /// draft of the chat being left.
    pub fn switch_to_thread_chat(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(chat_id) = self
            .session
            .threads
            .thread
            .as_ref()
            .filter(|thread| thread.status.needs_chat_switch())
            .map(|thread| thread.chat_id)
        else {
            return Ok(None);
        };
        if !self.session.chats.contains_key(&chat_id.0) {
            if let Some(thread) = self.session.threads.thread.as_mut() {
                thread.status = ThreadStatus::Failed("The discussion group is unavailable.".into());
            }
            return Ok(None);
        }
        self.cancel_outgoing_typing()?;
        self.close_open_chat()?;
        // A chat window's waiting save still goes.
        let _ = self.settle_pending_draft();
        self.session.open_chat(chat_id);
        if let Some(thread) = self.session.threads.thread.as_mut() {
            thread.status = ThreadStatus::ChatOpen;
        }
        if let Err(err) = self.send_open_chat(chat_id) {
            // TDLib never heard of the chat: it is not open here either
            // (the thread closes with it), so a retry opens it again.
            self.session.leave_open_chat();
            return Err(err);
        }
        self.begin_thread_reading(chat_id)
    }

    /// The thread is in the open chat already (a group message's replies):
    /// start reading it as thread history and load the first page.
    pub fn start_thread_in_open_chat(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(chat_id) = self
            .session
            .threads
            .thread
            .as_ref()
            .filter(|thread| !thread.status.needs_chat_switch() && thread.thread_id != 0)
            .map(|thread| thread.chat_id)
        else {
            return Ok(None);
        };
        if self.session.open_chat_id() != Some(chat_id) {
            return Ok(None);
        }
        self.begin_thread_reading(chat_id)
    }

    /// Start reading the thread and request its first page. The thread
    /// is `LoadingHistory` only once that request went out; a failed
    /// send ends it `Failed` (drawn with the status pane), never a
    /// spinner with nothing in flight.
    fn begin_thread_reading(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.session.prepare_thread_marks(chat_id);
        let sent = self.fetch_thread_history();
        let starting = self
            .session
            .threads
            .thread
            .as_ref()
            .is_some_and(|thread| thread.status.needs_start());
        if !starting {
            return sent;
        }
        let next = match &sent {
            Ok(Some(_)) => ThreadStatus::LoadingHistory,
            // Nothing to send: the page is already out, or there is none.
            Ok(None) => match self.thread_page_in_flight() {
                Some(_) => ThreadStatus::LoadingHistory,
                None => ThreadStatus::Ready,
            },
            Err(_) => ThreadStatus::Failed("Could not open the thread.".into()),
        };
        if let Some(thread) = self.session.threads.thread.as_mut() {
            thread.status = next;
        }
        sent
    }

    fn thread_page_in_flight(&self) -> Option<RequestId> {
        let thread = self.session.threads.thread.as_ref()?;
        let purpose = RequestPurpose::GetMessageThreadHistory {
            message_id: thread.origin_message_id.0,
        };
        self.session
            .requests
            .ids_for_chat(&[purpose], thread.origin_chat_id)
            .into_iter()
            .next()
    }

    /// Whether the open thread still needs its chat opened or its first
    /// page requested (the UI polls this each frame).
    pub fn thread_needs_start(&self) -> bool {
        self.session.threads.thread.as_ref().is_some_and(|thread| {
            thread.thread_id != 0
                && (thread.status.needs_chat_switch() || thread.status.needs_start())
        })
    }

    /// Load the next page of the open thread's window towards the root:
    /// the first page, then older replies. An unread thread opens around
    /// its read position (tdesktop `ShowAtUnreadMsgId` →
    /// `RepliesList::loadAround`): half the page newer than the last read
    /// reply, half older; otherwise the newest page. Deduped while one is
    /// in flight; stops once the root was reached.
    pub fn fetch_thread_history(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(thread) = self.session.threads.thread.as_ref() else {
            return Ok(None);
        };
        if thread.thread_id == 0
            || thread.status == ThreadStatus::RootGone
            || thread.history.loaded_complete()
            || thread.history.older == OlderEnd::Failed
        {
            return Ok(None);
        }
        let (origin_chat, origin_message) = (thread.origin_chat_id, thread.origin_message_id);
        let (chat, root) = thread.history_target();
        let first_page = !thread.has_reply_rows() && thread.history.next_from_message_id.0 == 0;
        let (from, offset) = match thread.unread_anchor {
            Some(anchor) if first_page => (anchor, -(THREAD_PAGE / 2)),
            _ => (thread.history.next_from_message_id, 0),
        };
        let purpose = RequestPurpose::GetMessageThreadHistory {
            message_id: origin_message.0,
        };
        if self
            .session
            .requests
            .has_purpose_for_chat(purpose, origin_chat)
        {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(origin_chat));
        if let Err(err) = self.sender.send_json(&get_message_thread_history(
            extra,
            chat,
            root,
            from,
            offset,
            THREAD_PAGE,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.thread_older_asked(extra);
        if let Some(thread) = self.session.threads.thread.as_mut()
            && thread.status == ThreadStatus::ReloadNeeded
        {
            thread.status = ThreadStatus::Ready;
        }
        Ok(Some(extra))
    }

    /// Load the page after the window's newest reply while the window
    /// stops short of the thread's last reply (`ThreadView::has_newer`).
    /// A negative offset returns `-offset` replies newer than `from` plus
    /// `from` itself (schema `getMessageThreadHistory`).
    pub fn fetch_thread_history_newer(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(thread) = self.session.threads.thread.as_ref().filter(|thread| {
            thread.thread_id != 0 && thread.history.has_newer() && !thread.history.newer_failed()
        }) else {
            return Ok(None);
        };
        let Some(from) = thread.newest_loaded_id() else {
            return Ok(None);
        };
        let (origin_chat, origin_message) = (thread.origin_chat_id, thread.origin_message_id);
        let (chat, root) = thread.history_target();
        let purpose = RequestPurpose::Threads(ThreadsPurpose::GetMessageThreadHistoryNewer {
            message_id: origin_message.0,
        });
        if self
            .session
            .requests
            .has_purpose_for_chat(purpose, origin_chat)
        {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(origin_chat));
        if let Err(err) = self.sender.send_json(&get_message_thread_history(
            extra,
            chat,
            root,
            from,
            -(THREAD_PAGE - 1),
            THREAD_PAGE,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// The jump-to-latest button inside a thread: drop the unread divider
    /// and, when the window stops short of the newest replies, replace it
    /// with the newest page (the UI scrolls to the end once it lands).
    /// `Ok(None)` when the window already shows the newest replies: the UI
    /// only scrolls then.
    pub fn thread_jump_to_latest(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        self.session.cancel_jump();
        let Some(thread) = self.session.threads.thread.as_mut() else {
            return Ok(None);
        };
        thread.unread_anchor = None;
        if thread.history.has_newer() {
            self.session.reset_thread_window();
        }
        if !self.thread_needs_reload() {
            return Ok(None);
        }
        self.fetch_thread_history()
    }

    /// The reducer replaced the thread window (an own send while newer
    /// replies were unloaded) and the newest page is still to be requested.
    pub fn thread_needs_reload(&self) -> bool {
        self.session.threads.thread.as_ref().is_some_and(|thread| {
            thread.thread_id != 0 && thread.status == ThreadStatus::ReloadNeeded
        })
    }

    /// Leave the thread view, back to where it was opened from. Returns the
    /// chat to re-select when the thread lived in another chat.
    pub fn close_thread(&mut self) -> Option<ChatId> {
        let thread = self.session.close_thread()?;
        (thread.chat_id != thread.origin_chat_id
            && self.session.open_chat_id() == Some(thread.chat_id)
            && self.session.chats.contains_key(&thread.origin_chat_id.0))
        .then_some(thread.origin_chat_id)
    }

    /// Address a prebuilt send / typing request to the open thread when it
    /// lives in `chat_id`; any other request is returned untouched.
    pub(crate) fn thread_routed(&self, chat_id: ChatId, json: String) -> String {
        let json = self.silenced(chat_id, json);
        let json = self.direct_routed(chat_id, json);
        match self.session.thread_send_target(chat_id) {
            Some((thread_id, _)) => {
                route_into_thread(&json, thread_id, self.session.thread_forum_topic(chat_id))
            }
            None => json,
        }
    }
}
