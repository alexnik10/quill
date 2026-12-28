//! Connect driver: deleting and forwarding messages.
use super::*;

impl<S: JsonSender> ConnectDriver<S> {
    /// After UI confirm (tdesktop `DeleteMessagesBox`), send `deleteMessages`.
    /// `revoke: true` deletes for everyone (own outgoing default), false only
    /// for the current user (schema 1.8.67 line 12282).
    pub fn delete_confirmed(
        &mut self,
        confirm: &DeleteConfirm,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supported = self
            .session
            .chats
            .get(&confirm.chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(message) = self
            .session
            .loaded_message(confirm.chat_id, confirm.message_id)
        else {
            return Err(ConnectSendError::InvalidRequest);
        };
        // M1: any sent message may be deleted; the for-everyone toggle is
        // only honored for own outgoing (schema 1.8.67 lines 6228–6229).
        if DeleteConfirm::for_message(
            message.chat_id,
            message.id,
            message.is_outgoing,
            message.pending(),
        )
        .is_none()
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        // For everyone only where the UI offered it: TDLib's
        // `can_be_deleted_for_all_users` (or, before that arrives, your own
        // messages). `can_revoke` carries that decision.
        let revoke = confirm.revoke && confirm.can_revoke;
        let extra = self
            .session
            .request(RequestPurpose::DeleteMessages, Some(confirm.chat_id));
        let json = delete_messages(extra, confirm.chat_id, &[confirm.message_id], revoke);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Cancel the upload of a media edit, leaving the message as it is
    /// (`telegram::requests::abort_edit_content`). Refused once the file is
    /// up: TDLib may have sent the edit, and it can no longer be stopped.
    pub fn cancel_media_edit(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some((held, kind, file)) = self
            .session
            .media
            .edit_uploads
            .of(chat_id, message_id, &self.session.requests)
            .map(|held| (held.request, held.kind, held.file))
        else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let gone_up = file.is_some_and(|file| {
            matches!(
                crate::upload_view::file_upload_view(file, &self.session.media.files),
                None | Some(crate::upload_view::UploadView::Processing { .. })
            )
        });
        if gone_up {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::EditMessage, Some(chat_id));
        let content = abort_edit_content(kind, extra);
        let json = edit_message_media(extra, chat_id, message_id, content);
        match self.sender.send_json(&json) {
            Ok(()) => {
                self.session.media.edit_uploads.cancelling(held);
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// [`Self::delete_confirmed`] for the message an edit emptied. The
    /// history window may have moved off it since the edit began; TDLib
    /// still knows it, and refuses what may not be deleted.
    pub fn delete_edited_message(
        &mut self,
        confirm: &DeleteConfirm,
    ) -> Result<RequestId, ConnectSendError> {
        if self
            .session
            .loaded_message(confirm.chat_id, confirm.message_id)
            .is_some()
        {
            return self.delete_confirmed(confirm);
        }
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let revoke = confirm.revoke && confirm.can_revoke;
        let extra = self
            .session
            .request(RequestPurpose::DeleteMessages, Some(confirm.chat_id));
        let json = delete_messages(extra, confirm.chat_id, &[confirm.message_id], revoke);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Delete a selection of messages (Telegram Desktop's "Delete N" in
    /// selection mode) with one `deleteMessages`. Every message must be
    /// loaded and deletable; `revoke` (delete for everyone) is only honored
    /// when they're all your own.
    pub fn delete_selected(
        &mut self,
        chat_id: ChatId,
        message_ids: &[MessageId],
        revoke: bool,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || message_ids.is_empty() || message_ids.len() > 100 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supported = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported());
        let mut all_revocable = true;
        for id in message_ids {
            let Some(message) = self.session.loaded_message(chat_id, *id) else {
                return Err(ConnectSendError::InvalidRequest);
            };
            if DeleteConfirm::for_message(
                message.chat_id,
                message.id,
                message.is_outgoing,
                message.pending(),
            )
            .is_none()
            {
                return Err(ConnectSendError::InvalidRequest);
            }
            // TDLib refuses the whole batch when one message is past its
            // window, so for everyone only when every one allows it.
            all_revocable &= message.is_outgoing
                && self
                    .session
                    .messages
                    .menu_actions
                    .allows_revoke(chat_id, *id, true);
        }
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::DeleteMessages, Some(chat_id));
        let json = delete_messages(extra, chat_id, message_ids, revoke && all_revocable);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Send `forwardMessages` after the dest picker chooses a supported chat.
    /// `send_copy: false` preserves official "Forwarded from" attribution.
    pub fn forward_messages(
        &mut self,
        dest: ChatId,
        draft: &ForwardDraft,
    ) -> Result<RequestId, ConnectSendError> {
        self.forward_messages_with_options(dest, draft, &SendOptions::default())
    }

    /// `forwardMessages` with the share box's silent / scheduled options.
    pub fn forward_messages_with_options(
        &mut self,
        dest: ChatId,
        draft: &ForwardDraft,
        options: &SendOptions,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if draft.is_empty() || draft.message_ids.len() > 100 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let dest_ok = self
            .session
            .chats
            .get(&dest.0)
            .is_some_and(|chat| chat.supported());
        let from_ok = self
            .session
            .chats
            .get(&draft.from_chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !dest_ok || !from_ok {
            return Err(ConnectSendError::InvalidRequest);
        }
        for id in &draft.message_ids {
            let Some(message) = self.session.loaded_message(draft.from_chat_id, *id) else {
                return Err(ConnectSendError::InvalidRequest);
            };
            if message.pending() || id.0 <= 0 {
                return Err(ConnectSendError::InvalidRequest);
            }
        }
        let extra = self
            .session
            .request(RequestPurpose::ForwardMessages, Some(dest));
        let flight = ForwardFlight {
            extra,
            dest_chat_id: dest,
            from_chat_id: draft.from_chat_id,
            from_topic: draft.from_topic,
            requested: draft.message_ids.len(),
        };
        // Several destinations (share box) are in flight at once.
        self.session.messages.forwards.begin(flight);
        // The topic was bound when the drop picked it, not when Send runs.
        let json = forward_messages_to_topic(
            extra,
            (dest, draft.topic_id),
            draft.from_chat_id,
            &draft.message_ids,
            draft.send_copy,
            draft.remove_caption,
            options,
        );
        // Silent for a chat whose messages go without sound, as any send
        // (tdesktop `ShareBox`, `ApiWrap::forwardMessages`).
        let json = self.silenced(dest, json);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.messages.forwards.unsent(extra);
                Err(err)
            }
        }
    }
}
