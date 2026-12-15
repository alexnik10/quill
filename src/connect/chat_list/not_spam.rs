//! The auto-spam bar's "Not spam" (TDLib 1.8.72 `markChatAsNotSpam`).
use super::*;
use crate::telegram::requests::mark_chat_as_not_spam;

impl<S: JsonSender> ConnectDriver<S> {
    /// `markChatAsNotSpam` for a chat TDLib marked as spam. TDLib answers
    /// `ok` and drops the mark with `updateChatIsMarkedAsSpam`. `Ok(None)`:
    /// the chat is not marked, or a request for it is already out (the same
    /// chat in two windows), so nothing went out.
    pub fn mark_chat_as_not_spam(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let marked = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.is_marked_as_spam);
        if !marked || self.session.not_spam_asked(chat_id) {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::MarkChatAsNotSpam, Some(chat_id));
        if let Err(err) = self
            .sender
            .send_json(&mark_chat_as_not_spam(extra, chat_id.0))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.chats_state.not_spam_asks.begin(extra, chat_id);
        Ok(Some(extra))
    }
}
