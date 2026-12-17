//! Failed requests for the chat list: loading, folders, archive and pins.
use crate::folder_limits::limit_kind_for_error;
use crate::state::*;

impl Session {
    /// Reacts to a failed chat list request; called by
    /// [`Session::apply_error`] after the shared handling.
    pub(crate) fn apply_chat_list_error(
        &mut self,
        err: &TdError,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        let pending_id = pending.map(|p| p.id);
        self.chat_list.folder_write_settled(pending);
        // Pins over the limit open the Premium limit box (tdesktop `PinsLimitBox`).
        let pins_box = matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::ToggleChatIsPinned | RequestPurpose::SetPinnedChats)
        ) && self.note_premium_limit(err, pending);
        // A limit pair that did not come is asked again at the next box,
        // unless the server refused it.
        if let Some(p) = pending.filter(|p| p.purpose == RequestPurpose::GetPremiumLimit) {
            self.payments
                .hub
                .limits
                .fail_ask(p.id, matches!(err.code, 400 | 403 | 404));
        }
        // A folder request that hit a limit opens the limit box (tdesktop
        // `ShowImportError` / the `*LimitBox`es) instead of an error line.
        let folder_op = pending.and_then(|p| p.purpose.folder_op());
        let limit_kind = folder_op
            .zip(err.limit_hint)
            .map(|(op, hint)| limit_kind_for_error(op, hint));
        if let Some(kind) = limit_kind {
            // The box that sent the request gets the limit box in its own
            // window; its own answer (`DialogAnswers`) ends its wait.
            self.chat_list
                .folder_limit_hits
                .push_back((kind, pending.map(|p| p.id)));
        }
        // Share Folder: a failed fetch ends its stage in the error the box
        // draws with a Retry, and recommended folders say so in the toast.
        // (The box's own requests answer through `DialogAnswers`.)
        match pending.map(|p| (p.purpose, p.folder_id())) {
            Some((RequestPurpose::GetChatFolderInviteLinks, Some(folder_id))) => {
                self.chat_list
                    .folder_shares
                    .entry(folder_id)
                    .or_default()
                    .links
                    .failed(pending_id, error_reason(err), false);
            }
            // The Delete folder box ends in the error with a Retry instead
            // of waiting for a list that never comes.
            Some((RequestPurpose::GetChatFolderChatsToLeave, Some(folder_id))) => {
                self.chat_list
                    .folder_chats_to_leave
                    .entry(folder_id)
                    .or_default()
                    .failed(pending_id, error_reason(err), false);
            }
            Some((RequestPurpose::GetChatsForFolderInviteLink, Some(folder_id))) => {
                self.chat_list
                    .folder_shares
                    .entry(folder_id)
                    .or_default()
                    .chats
                    .failed(pending_id, error_reason(err), false);
            }
            Some((RequestPurpose::DeleteChatFolderInviteLink, Some(folder_id))) => {
                // The link left the list at send time, so what the box holds
                // is wrong now: the list is outdated (a fetch in flight keeps
                // its place and answers) and is asked again. The refusal
                // reaches the box as the delete's own answer.
                let share = self.chat_list.folder_shares.entry(folder_id).or_default();
                if !share.links.is_loading() {
                    share.links.outdate();
                }
            }
            // The tab order or the tags switch snapped back (its rollback):
            // the toast says why.
            Some((
                RequestPurpose::ReorderChatFolders | RequestPurpose::ToggleChatFolderTags,
                _,
            )) => {
                self.chats_state.chat_action_error.push(error_reason(err));
            }
            // Only the request the list waits for says why; an older one's
            // refusal is not a new line.
            Some((RequestPurpose::GetRecommendedChatFolders, _))
                if self.chat_list.recommended_folders.failed(
                    pending_id,
                    error_reason(err),
                    false,
                ) =>
            {
                self.chats_state.chat_action_error.push(error_reason(err));
            }
            _ => {}
        }
        // The Add to folder box ends in the error with a Retry.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatListsToAddChat)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.chat_list
                .chat_lists_for_add
                .entry(chat_id.0)
                .or_default()
                .failed(pending.map(|p| p.id), error_reason(err), false);
        }
        match pending.map(|p| p.purpose) {
            // Slice CL1: refused chat-list actions surface in the
            // status note (the UI drains `chat_action_error`) —
            // the optimistic state was already rolled back above.
            // Only the numeric code is shown; TDLib's message is
            // never stored.
            Some(RequestPurpose::ToggleChatIsPinned) if !pins_box => {
                self.chats_state
                    .chat_action_error
                    .push(format!("could not pin the chat (error {})", err.code));
            }
            Some(RequestPurpose::ToggleChatIsMarkedAsUnread) => {
                self.chats_state
                    .chat_action_error
                    .push(format!("could not change read state (error {})", err.code));
            }
            Some(RequestPurpose::DeleteChatHistory) => {
                self.chats_state
                    .chat_action_error
                    .push(format!("could not clear history (error {})", err.code));
            }
            Some(RequestPurpose::DeleteChatMessagesByDate) => {
                self.chats_state.chat_action_error.push(format!(
                    "could not delete messages by date (error {})",
                    err.code
                ));
            }
            // tdesktop deletes the history whether or not leaving worked.
            Some(RequestPurpose::LeaveBeforeDelete) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.chat_list.delete_after_leave.push(chat_id);
                }
            }
            Some(RequestPurpose::CloseSecretChatBeforeDelete) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.chat_list.delete_secret_after_close.push(chat_id);
                }
            }
            Some(RequestPurpose::RevokeSecretChatBeforeClose) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.chat_list.close_secret_after_revoke.push(chat_id);
                }
            }
            Some(RequestPurpose::RemoveChatFromList) => {
                self.chats_state
                    .chat_action_error
                    .push(format!("could not delete the chat (error {})", err.code));
            }
            // The removals waiting for this spec are dropped: asking again
            // on every ingest would loop at round-trip speed.
            Some(RequestPurpose::GetChatFolder) => {
                if let Some(folder_id) = pending.and_then(|p| p.folder_id()) {
                    let waited = self.chat_list.folder_specs.failed(
                        folder_id,
                        pending_id,
                        call_request_error_line(
                            err,
                            crate::lang::tr(crate::lang::keys::Q_NOTES_FAILED_FOLDER),
                        ),
                    );
                    // A fetch a change outdated meanwhile is asked again, so
                    // its error leaves the queue alone.
                    let queue = &mut self.chat_list.folder_remove_queue;
                    let before = queue.len();
                    if waited {
                        queue.retain(|(_, folder)| *folder != folder_id);
                    }
                    if queue.len() != before {
                        self.chats_state.chat_action_error.push(format!(
                            "{} (error {})",
                            crate::lang::tr(
                                crate::lang::keys::Q_CHATLIST_COULD_NOT_REMOVE_FROM_FOLDER
                            ),
                            err.code
                        ));
                    }
                }
            }
            // The bar stays: the offer is still open and can be tried again.
            Some(RequestPurpose::ProcessChatFolderNewChats) => {
                self.chats_state.chat_action_error.push(format!(
                    "{} (error {})",
                    crate::lang::tr(crate::lang::keys::Q_NOTES_FAILED_PROCESS_NEW_CHATS),
                    err.code
                ));
            }
            // The poll that failed waits out the update period instead of
            // asking again on every tick.
            Some(RequestPurpose::GetChatFolderNewChats) => {
                if let Some(folder_id) = pending.and_then(|p| p.folder_id()) {
                    self.chat_list.new_chats_settled(folder_id, pending_id);
                }
            }
            Some(RequestPurpose::HidePromotion) => {
                self.chats_state.chat_action_error.push(format!(
                    "{} (error {})",
                    crate::lang::tr(crate::lang::keys::Q_CHAT_COULD_NOT_HIDE_THE_ANNOUNCEMENT),
                    err.code
                ));
            }
            // Slice CL2: refused chat-list actions surface in the
            // status note like the CL1 ones — a refusal is never
            // shown as success.
            Some(RequestPurpose::SetPinnedChats) if !pins_box => {
                self.chats_state.chat_action_error.push(format!(
                    "could not reorder pinned chats (error {})",
                    err.code
                ));
            }
            Some(RequestPurpose::ReadChatInbox) => {
                self.chats_state.chat_action_error.push(format!(
                    "could not mark the chat as read (error {})",
                    err.code
                ));
            }
            Some(RequestPurpose::ReadChatList) => {
                self.chats_state.chat_action_error.push(format!(
                    "could not mark all chats as read (error {})",
                    err.code
                ));
            }
            Some(RequestPurpose::ClearRecentlyFoundChats) => {
                self.chats_state.chat_action_error.push(format!(
                    "could not clear recent searches (error {})",
                    err.code
                ));
            }
            Some(RequestPurpose::GetArchiveChatListSettings) => {
                self.chat_list.archive_settings.failed(
                    pending.map(|p| p.id),
                    format!("error {}", err.code),
                    false,
                );
                self.chats_state.chat_action_error.push(format!(
                    "could not load archive settings (error {})",
                    err.code
                ));
            }
            Some(RequestPurpose::SetArchiveChatListSettings) => {
                self.chats_state.chat_action_error.push(format!(
                    "could not save archive settings (error {})",
                    err.code
                ));
            }
            _ => {}
        }
        // A 404 ends a list. Any other failure (a timeout, a 500) waits
        // and asks again, or paging stopped until the next reconnect.
        let now = crate::clock::Instant::now();
        let list = &mut self.chat_list;
        match pending.map(|p| p.purpose) {
            Some(RequestPurpose::LoadChats) => {
                list.main_paging
                    .page_failed(err.code, now, pending.map(|p| p.id))
            }
            Some(RequestPurpose::LoadArchiveChats) => {
                list.archive_paging
                    .page_failed(err.code, now, pending.map(|p| p.id))
            }
            _ => {}
        }
        // Parity slice: folder `loadChats` paging ends the same way as the
        // main list — a 404 marks that folder exhausted, anything else
        // waits and asks again.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::LoadFolderChats)
            && let Some(folder_id) = pending.and_then(|p| p.folder_id())
        {
            self.chat_list
                .folder_page_failed(folder_id, err.code, now, pending.map(|p| p.id));
        }
        // Slice CL: failed preview-history fetch — mark the peek
        // preview so it shows an error instead of a spinner.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatPreview)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.chat_list
                .chat_preview_fetch
                .entry(chat_id)
                .or_default()
                .failed(
                    pending_id,
                    call_request_error_line(err, "Could not load preview"),
                    true,
                );
        }
    }
}
