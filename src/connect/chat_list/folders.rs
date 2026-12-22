//! Connect driver: chat folders (load, create, edit, reorder, add and remove chats).
use super::*;

impl<S: JsonSender> ConnectDriver<S> {
    /// Phase 7.1 (extended by the parity slice): `loadChats(chatListFolder)`
    /// when a folder tab is selected, so TDLib delivers the folder's chats /
    /// positions. Like the main list, folders page eagerly: each `ok`
    /// re-enters `maybe_load_folder_chats` (via `ingest`) until a 404 marks
    /// the folder exhausted in the reducer. Nothing to send (loaded, or a
    /// page already out) is `Ok`; only a failed send is an error.
    pub fn load_folder_chats(&mut self, folder_id: i32) -> Result<(), ConnectSendError> {
        self.maybe_load_folder_chats(folder_id).map(drop)
    }

    /// One `loadChats(chatListFolder)` page, unless the folder is exhausted
    /// or a page is already in flight for it.
    pub fn maybe_load_folder_chats(
        &mut self,
        folder_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(None);
        }
        if self
            .session
            .chat_list
            .folder_paging_of(folder_id)
            .is_exhausted()
        {
            return Ok(None);
        }
        if self
            .session
            .chat_list
            .folder_paging_of(folder_id)
            .is_loading()
        {
            return Ok(None);
        }
        let extra = self
            .session
            .request_for_folder(RequestPurpose::LoadFolderChats, folder_id);
        if let Err(err) = self.sender.send_json(&load_chats_list(
            extra,
            serde_json::json!({ "@type": "chatListFolder", "chat_folder_id": folder_id }),
            MAIN_CHAT_LOAD_LIMIT,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.chat_list.folder_page_sent(folder_id, extra);
        Ok(Some(extra))
    }

    /// Parity slice: `createChatFolder`. Response is `chatFolderInfo`
    /// (upserted by the reducer); the full list still arrives via
    /// `updateChatFolders`.
    pub fn create_chat_folder(
        &mut self,
        spec: &ChatFolderSpec,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(RequestPurpose::CreateChatFolder, None);
        if let Err(err) = self.sender.send_json(&create_chat_folder(extra, spec)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(extra)
    }

    /// Parity slice: `editChatFolder`. Response is `chatFolderInfo`
    /// (upserted by the reducer). Drops the cached spec so the next edit
    /// refetches.
    pub fn edit_chat_folder(
        &mut self,
        folder_id: i32,
        spec: &ChatFolderSpec,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.chat_list.folder_specs.remove(&folder_id);
        let extra = self
            .session
            .request_for_folder(RequestPurpose::EditChatFolder, folder_id);
        if let Err(err) = self
            .sender
            .send_json(&edit_chat_folder(extra, folder_id, spec))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.chat_list.folder_write_sent(folder_id, extra);
        Ok(extra)
    }

    /// Parity slice: `deleteChatFolder`. Response is `ok`; the reducer drops
    /// the tab on ok. `leave_chat_ids` are chats to leave with the folder
    /// (empty = keep every chat in the main list).
    pub fn delete_chat_folder(
        &mut self,
        folder_id: i32,
        leave_chat_ids: &[i64],
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request_for_folder(RequestPurpose::DeleteChatFolder, folder_id);
        if let Err(err) =
            self.sender
                .send_json(&delete_chat_folder(extra, folder_id, leave_chat_ids))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(extra)
    }

    /// `reorderChatFolders` with the full new folder order and the index of
    /// "All chats" among the folders. Applied optimistically;
    /// `updateChatFolders` confirms (or corrects, on error).
    pub fn reorder_chat_folders(
        &mut self,
        order: &crate::folder_order::FolderOrder,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::ReorderChatFolders, None);
        if let Err(err) = self.sender.send_json(&reorder_chat_folders(
            extra,
            &order.folder_ids,
            order.main_position,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        let previous = self.session.chat_list.folder_order();
        self.session.chat_list.apply_folder_order(order);
        if let Some(pending) = self.session.requests.pending_mut(extra) {
            pending.rollback = Some(RequestRollback::FolderOrder {
                previous,
                shown: self.session.chat_list.folder_order(),
            });
        }
        Ok(extra)
    }

    /// Parity slice: `toggleChatFolderTags`. Flips
    /// `are_folder_tags_enabled` optimistically; `updateChatFolders`
    /// confirms.
    pub fn toggle_chat_folder_tags(
        &mut self,
        enabled: bool,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::ToggleChatFolderTags, None);
        if let Err(err) = self
            .sender
            .send_json(&toggle_chat_folder_tags(extra, enabled))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        let previous = self.session.chat_list.are_folder_tags_enabled;
        self.session.chat_list.are_folder_tags_enabled = enabled;
        if let Some(pending) = self.session.requests.pending_mut(extra) {
            pending.rollback = Some(RequestRollback::FolderTags {
                previous,
                shown: enabled,
            });
        }
        Ok(extra)
    }

    /// Parity slice: `getChatFolder` for the edit dialog prefill (or the
    /// remove-from-folder chain). The full spec lands in
    /// `Session::folder_specs`, keyed by folder id. Deduped on the
    /// spec's `Fetch`; only the answer to the request it holds lands, and
    /// `updateChatFolders` outdates it.
    pub fn fetch_chat_folder(
        &mut self,
        folder_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            self.session
                .chat_list
                .folder_specs
                .fail(folder_id, ConnectSendError::InvalidRequest.stage_line());
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.chat_list.folder_specs.is_loading(folder_id) {
            return Ok(None);
        }
        let extra = self
            .session
            .request_for_folder(RequestPurpose::GetChatFolder, folder_id);
        let fetch = self.session.chat_list.folder_specs.fetch_mut(folder_id);
        fetch.begin_with(extra);
        if let Err(err) = self.sender.send_json(&get_chat_folder(extra, folder_id)) {
            self.session.requests.take(extra);
            // The box waiting on this spec ends in the error with a Retry.
            self.session
                .chat_list
                .folder_specs
                .fail(folder_id, err.stage_line());
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Parity slice: `getChatFolderChatsToLeave` for the delete-confirm
    /// dialog (schema 1.8.67 line 13367 — chats suggested to leave with the
    /// folder). In-flight deduped per folder.
    pub fn fetch_chat_folder_chats_to_leave(
        &mut self,
        folder_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            self.session
                .chat_list
                .folder_chats_to_leave
                .entry(folder_id)
                .or_default()
                .fail(ConnectSendError::InvalidRequest.stage_line());
            return Err(ConnectSendError::InvalidRequest);
        }
        if self
            .session
            .chat_list
            .folder_chats_to_leave
            .get(&folder_id)
            .is_some_and(crate::state::fetch::Fetch::is_loading)
        {
            return Ok(None);
        }
        let extra = self
            .session
            .request_for_folder(RequestPurpose::GetChatFolderChatsToLeave, folder_id);
        let to_leave = self
            .session
            .chat_list
            .folder_chats_to_leave
            .entry(folder_id)
            .or_default();
        to_leave.begin_with(extra);
        if let Err(err) = self.sender.send_json(&{
            serde_json::json!({
                "@type": "getChatFolderChatsToLeave",
                "@extra": extra.as_extra(),
                "chat_folder_id": folder_id,
            })
            .to_string()
        }) {
            self.session.requests.take(extra);
            // The box ends in the error with a Retry, not in "Loading".
            self.session
                .chat_list
                .folder_chats_to_leave
                .entry(folder_id)
                .or_default()
                .fail(err.stage_line());
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Parity slice: `getChatListsToAddChat` (schema 1.8.67 line 13347 —
    /// "Returns chat lists to which the chat can be added. This is an
    /// offline method"). Drives the per-chat folder picker as the schema
    /// intends. In-flight deduped per chat.
    pub fn fetch_chat_lists_to_add_chat(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            self.session
                .chat_list
                .chat_lists_for_add
                .entry(chat_id.0)
                .or_default()
                .fail(ConnectSendError::InvalidRequest.stage_line());
            return Err(ConnectSendError::InvalidRequest);
        }
        if self
            .session
            .chat_list
            .chat_lists_for_add
            .get(&chat_id.0)
            .is_some_and(|lists| lists.is_loading())
        {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::GetChatListsToAddChat, Some(chat_id));
        let lists = self
            .session
            .chat_list
            .chat_lists_for_add
            .entry(chat_id.0)
            .or_default();
        lists.begin_with(extra);
        if let Err(err) = self
            .sender
            .send_json(&get_chat_lists_to_add_chat(extra, chat_id))
        {
            self.session.requests.take(extra);
            // The box ends in the error with a Retry, not in "Loading".
            self.session
                .chat_list
                .chat_lists_for_add
                .entry(chat_id.0)
                .or_default()
                .failed(Some(extra), err.stage_line(), false);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Parity slice: `addChatToList` with `chatListFolder` (schema 1.8.67
    /// lines 13352 + 3524). The row appears via `updateChatPosition`,
    /// like archive.
    pub fn add_chat_to_folder(
        &mut self,
        chat_id: ChatId,
        folder_id: i32,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supported = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::AddChatToList, Some(chat_id));
        let json = add_chat_to_list_value(
            extra,
            chat_id,
            serde_json::json!({ "@type": "chatListFolder", "chat_folder_id": folder_id }),
        );
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Parity slice: remove a chat from a folder. There is no
    /// `removeChatFromList` in 1.8.67 — removal is `editChatFolder` with the
    /// chat dropped from the spec (and added to `excluded_chat_ids` when it
    /// would still match the folder's filter flags). Queues the intent;
    /// `maybe_finish_folder_removals` (also called from `ingest`) fetches
    /// the folder's current spec and sends the edit once it arrives.
    pub fn remove_chat_from_folder(
        &mut self,
        chat_id: ChatId,
        folder_id: i32,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self
            .session
            .chat_list
            .folder_remove_queue
            .contains(&(chat_id, folder_id))
        {
            self.session
                .chat_list
                .folder_remove_queue
                .push((chat_id, folder_id));
        }
        self.maybe_finish_folder_removals()?;
        Ok(())
    }

    /// Work through the queued remove-from-folder intents, one folder at a
    /// time. A folder with an edit in flight waits for its answer. One
    /// without a fresh spec (`ChatListState::fresh_spec`) asks
    /// `getChatFolder` and waits. Otherwise every chat queued for it goes
    /// out in one `editChatFolder` built from the spec as it is now, and
    /// the spec is marked stale: the next edit fetches it again. Telegram
    /// Desktop edits the filter it keeps current from the server's
    /// updates; TDLib's `updateChatFolders` carries no chat lists, so the
    /// current spec is fetched instead.
    pub(crate) fn maybe_finish_folder_removals(&mut self) -> Result<(), ConnectSendError> {
        let queue = std::mem::take(&mut self.session.chat_list.folder_remove_queue);
        let mut folders: Vec<i32> = queue.iter().map(|(_, folder)| *folder).collect();
        folders.sort_unstable();
        folders.dedup();
        let mut still_pending = Vec::new();
        let mut failure = None;
        for folder_id in folders {
            let chats: Vec<ChatId> = queue
                .iter()
                .filter(|(_, folder)| *folder == folder_id)
                .map(|(chat, _)| *chat)
                .collect();
            if failure.is_some() {
                still_pending.extend(chats.iter().map(|chat| (*chat, folder_id)));
                continue;
            }
            match self.finish_folder_removal(folder_id, &chats) {
                Ok(true) => {}
                Ok(false) => still_pending.extend(chats.iter().map(|chat| (*chat, folder_id))),
                Err(err) => {
                    // Keep the intents so a transient send failure retries
                    // on the next ingest instead of silently dropping them.
                    still_pending.extend(chats.iter().map(|chat| (*chat, folder_id)));
                    failure = Some(err);
                }
            }
        }
        self.session.chat_list.folder_remove_queue = still_pending;
        failure.map_or(Ok(()), Err)
    }

    /// One folder's queued removals: `true` once the edit is sent, `false`
    /// while they wait for an edit in flight or a fresh spec.
    fn finish_folder_removal(
        &mut self,
        folder_id: i32,
        chats: &[ChatId],
    ) -> Result<bool, ConnectSendError> {
        if self.session.chat_list.folder_write_out(folder_id) {
            return Ok(false);
        }
        let Some(spec) = self.session.chat_list.fresh_spec(folder_id).cloned() else {
            self.fetch_chat_folder(folder_id)?;
            return Ok(false);
        };
        let mut edited = spec;
        for chat_id in chats {
            let Some(chat) = self.session.chats.get(&chat_id.0) else {
                continue;
            };
            let user_id = match &chat.kind {
                ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => Some(user_id.0),
                _ => None,
            };
            let user = user_id.and_then(|id| self.session.users.get(&id));
            let muted = self.session.effective_muted(chat);
            edited = spec_without_chat_with_muted(&edited, chat, user, muted);
        }
        let extra = self
            .session
            .request_for_folder(RequestPurpose::RemoveChatFromFolder, folder_id);
        if let Err(err) = self
            .sender
            .send_json(&edit_chat_folder(extra, folder_id, &edited))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.chat_list.folder_write_sent(folder_id, extra);
        self.session.chat_list.mark_spec_stale(folder_id);
        Ok(true)
    }
}
