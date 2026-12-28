//! Applies TDLib updates and answers for the chat list: loading, folders, archive and pins.
use crate::state::*;
use crate::telegram::envelope::{ChatListPayload, LastMessageUpdate};

impl Session {
    /// Applies one chat list payload; called by
    /// [`Session::apply_payload`].
    pub(crate) fn apply_chat_list_payload(
        &mut self,
        payload: ChatListPayload,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        match payload {
            // Slice CL1: `updateChatIsMarkedAsUnread` (schema 1.8.67,
            // line 10588) — the authoritative marked-as-unread flag; the
            // row shows the unread badge while set.
            ChatListPayload::UpdateChatIsMarkedAsUnread {
                chat_id,
                is_marked_as_unread,
            } => {
                self.chats
                    .entry(chat_id.0)
                    .or_insert_with(|| placeholder_chat(chat_id));
                self.set_chat_marked_as_unread(chat_id, is_marked_as_unread);
            }
            // `updateChatIsMarkedAsSpam` (TDLib 1.8.72): the auto-spam
            // bar shows while set.
            ChatListPayload::UpdateChatIsMarkedAsSpam {
                chat_id,
                is_marked_as_spam,
            } => {
                self.chats
                    .entry(chat_id.0)
                    .or_insert_with(|| placeholder_chat(chat_id))
                    .is_marked_as_spam = is_marked_as_spam;
            }
            ChatListPayload::UpdateUnreadMessageCount {
                list,
                unread_count,
                unread_unmuted_count,
            } => {
                if std::env::var_os("QUILL_TRACE_STATUS").is_some() {
                    eprintln!(
                        "status: unread totals messages list={list:?} unread_count={unread_count} unread_unmuted_count={unread_unmuted_count}"
                    );
                }
                if let Some(totals) = self.chat_list.unread_totals.list_mut(&list) {
                    totals.messages = Some(UnreadPair {
                        all: unread_count,
                        unmuted: unread_unmuted_count,
                    });
                }
            }
            ChatListPayload::UpdateUnreadChatCount {
                list,
                unread_count,
                unread_unmuted_count,
                total_count,
                marked_as_unread_count,
                marked_as_unread_unmuted_count,
            } => {
                if std::env::var_os("QUILL_TRACE_STATUS").is_some() {
                    eprintln!(
                        "status: unread totals chats list={list:?} total_count={total_count} unread_count={unread_count} unread_unmuted_count={unread_unmuted_count} marked_as_unread_count={marked_as_unread_count} marked_as_unread_unmuted_count={marked_as_unread_unmuted_count}"
                    );
                }
                let pair = UnreadPair {
                    all: unread_count,
                    unmuted: unread_unmuted_count,
                };
                if let ChatList::Folder(id) = &list {
                    self.chat_list.folder_unread_chats.insert(*id, pair);
                }
                if let Some(totals) = self.chat_list.unread_totals.list_mut(&list) {
                    totals.chats = Some(pair);
                }
            }
            // `updateChatAddedToList` / `updateChatRemovedFromList` track
            // `chat.chat_lists`, which is *not* list placement: "A chat can
            // have a non-zero position in a chat list even if it doesn't
            // belong to the chat list and have no position in a chat list
            // even if it belongs to the chat list" (schema 1.8.67, line
            // 3595). Rows come only from positions (`updateChatPosition` /
            // the full sets on last-message and draft updates), as in
            // Telegram X, which keeps `chat.chatLists` apart from
            // `chat.positions` (`Tdlib.updateChatAddedToList`).
            ChatListPayload::UpdateChatAddedToList { .. }
            | ChatListPayload::UpdateChatRemovedFromList { .. } => {}
            ChatListPayload::UpdateChatLastMessage {
                chat_id,
                last_message,
                positions,
            } => {
                match &last_message {
                    LastMessageUpdate::Message(message) => {
                        self.remember_message_files(&message.files);
                        self.set_chat_last_message(chat_id, Some(message));
                    }
                    LastMessageUpdate::Cleared => self.set_chat_last_message(chat_id, None),
                    // Unreadable: the preview stays; the positions still apply.
                    LastMessageUpdate::Unreadable => {}
                }
                // `positions` is the full set of lists this chat belongs to.
                self.replace_main_list_from_positions(chat_id, &positions);
                self.sync_chat_order();
            }
            ChatListPayload::UpdateChatPosition(pos) => {
                self.apply_position_fields(pos);
                self.sync_chat_order();
            }
            ChatListPayload::UpdateChatFolders {
                folders,
                main_chat_list_position,
                are_tags_enabled,
            } => {
                self.chat_list.chat_folders = folders;
                // The update names no folder: any of them may have new
                // chat lists (an edit here, on another device, a join).
                self.chat_list.mark_specs_stale();
                self.chat_list.main_list_position = main_chat_list_position;
                self.chat_list.are_folder_tags_enabled = are_tags_enabled;
            }
            ChatListPayload::ChatFolderInfo(info) => {
                // Parity slice: `createChatFolder` / `editChatFolder`
                // response — upsert into the tab list so the UI reflects the
                // change without waiting for `updateChatFolders` (which
                // stays the source of truth).
                match self
                    .chat_list
                    .chat_folders
                    .iter_mut()
                    .find(|f| f.id == info.id)
                {
                    Some(existing) => *existing = info,
                    None => self.chat_list.chat_folders.push(info),
                }
                self.chat_list.folder_write_settled(pending);
                if let Some(folder_id) = pending.and_then(|p| p.folder_id()) {
                    self.chat_list.mark_spec_stale(folder_id);
                }
            }
            ChatListPayload::ChatFolder { spec } => {
                // Parity slice: `getChatFolder` response — cache the full
                // spec for the edit dialog prefill / remove-from-folder
                // chain (correlated via `PendingRequest::folder_id`).
                if let Some(folder_id) = pending.and_then(|p| p.folder_id()) {
                    self.chat_list
                        .store_spec(folder_id, pending.map(|p| p.id), spec);
                }
            }
            ChatListPayload::ChatFolderInviteLink(link) => {
                // `createChatFolderInviteLink` / `editChatFolderInviteLink`:
                // upsert into the folder's cached link list.
                if let Some(folder_id) = pending.and_then(|p| p.folder_id()) {
                    let share = self.chat_list.folder_shares.entry(folder_id).or_default();
                    share.links.insert_data_if_missing(Vec::new);
                    if let Some(links) = share.links.data_mut() {
                        match links
                            .iter_mut()
                            .find(|existing| existing.invite_link == link.invite_link)
                        {
                            Some(existing) => *existing = link,
                            None => links.push(link),
                        }
                    }
                    self.chat_list.outdate_loading_links(folder_id);
                    if let Some(info) = self
                        .chat_list
                        .chat_folders
                        .iter_mut()
                        .find(|f| f.id == folder_id)
                    {
                        info.is_shareable = true;
                        info.has_my_invite_links = true;
                    }
                }
            }
            ChatListPayload::ChatFolderInviteLinks(links) => {
                if let Some(folder_id) = pending.and_then(|p| p.folder_id()) {
                    self.chat_list
                        .folder_shares
                        .entry(folder_id)
                        .or_default()
                        .links
                        .answered(pending.map(|p| p.id), links);
                }
            }
            ChatListPayload::PremiumLimit {
                type_name,
                default_value,
                premium_value,
            } => {
                self.chat_list.folder_limits.apply_premium_limit(
                    &type_name,
                    default_value,
                    premium_value,
                );
                self.payments.hub.limits.apply_premium_limit(
                    &type_name,
                    i64::from(default_value),
                    i64::from(premium_value),
                );
            }
            ChatListPayload::RecommendedChatFolders(folders) => {
                self.chat_list
                    .recommended_folders
                    .answered(pending.map(|p| p.id), folders);
            }
            // The answer to the "Add folder" box's check goes to the box
            // (`DialogAnswers`), keyed by its request.
            ChatListPayload::ChatFolderInviteLinkInfo(_) => {}
            ChatListPayload::ChatLists { lists } => {
                // Parity slice: `getChatListsToAddChat` response — cache per
                // chat for the folder picker (correlated via
                // `PendingRequest::chat_id`).
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.chat_list
                        .chat_lists_for_add
                        .entry(chat_id.0)
                        .or_default()
                        .answered(pending.map(|p| p.id), lists);
                }
            }
            ChatListPayload::Chats {
                chat_ids,
                total_count,
            } => {
                self.note_similar_chat_total(total_count, pending);
                self.apply_chats(chat_ids, pending);
            }
            ChatListPayload::ArchiveChatListSettings { settings } => {
                // Slice CL2: `getArchiveChatListSettings` answer — only
                // our own in-flight request writes the cache.
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetArchiveChatListSettings)
                    && self
                        .chat_list
                        .archive_settings
                        .answered(pending.map(|p| p.id), settings)
                {
                    self.chat_list.archive_mute.note_settings(&settings);
                }
            }
        }
    }
}
