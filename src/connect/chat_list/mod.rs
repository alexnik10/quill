//! Connect driver: chat list, folders, selection, read/pin state.
use super::*;
use crate::folders::spec_without_chat_with_muted;
use crate::ids::{ChatId, MessageId, RequestId};
use crate::state::{HistoryOpen, InfoPanelTarget, RequestPurpose, RequestRollback};
use crate::telegram::envelope::{ChatFolderSpec, ChatKind};
use crate::telegram::requests::{
    ArchiveChatListSettings, add_chat_to_list, add_chat_to_list_value, clear_recently_found_chats,
    create_chat_folder, create_private_chat, delete_chat, delete_chat_folder, delete_chat_history,
    delete_chat_messages_by_date, edit_chat_folder, get_archive_chat_list_settings,
    get_chat_folder, get_chat_lists_to_add_chat, leave_chat, load_chats_list, read_chat_list,
    remove_chat_action_bar, reorder_chat_folders, report_chat, set_archive_chat_list_settings,
    set_pinned_chats, toggle_chat_folder_tags, toggle_chat_is_marked_as_unread,
    toggle_chat_is_pinned, view_messages,
};

mod folders;
mod mark_read;
mod not_spam;

impl<S: JsonSender> ConnectDriver<S> {
    /// Select a chat, inform TDLib it is open, and request history.
    /// Returns `None` if history is already complete or a history request
    /// is already in flight.
    pub fn select_chat(&mut self, chat_id: ChatId) -> Result<Option<RequestId>, ConnectSendError> {
        self.select_chat_at(chat_id, None)
    }

    /// `select_chat`, landing on `target` instead of the bottom: the first
    /// history load is the window around that message, which then
    /// highlights (the "Go To Message" of a peeked chat). A target in the
    /// already open chat is a plain jump.
    pub fn select_chat_at(
        &mut self,
        chat_id: ChatId,
        target: Option<MessageId>,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.select_chat_open(
            chat_id,
            target.map_or(HistoryOpen::Default, HistoryOpen::Message),
        )
    }

    /// Select a chat and load its first window where `open` says: the
    /// default (read boundary or latest), around an explicit target that
    /// highlights, or around the saved scroll position without a highlight
    /// (tdesktop `showHistory` at `scrollTopItem`), so the position is
    /// restored with the first rows. Re-selecting the open chat ignores a
    /// saved position: its view is live.
    pub fn select_chat_open(
        &mut self,
        chat_id: ChatId,
        open: HistoryOpen,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.open_chat_id() == Some(chat_id) {
            // Re-selecting the open chat leaves its reply thread.
            if self.session.threads.thread.is_some() {
                self.session.close_thread();
            }
            self.fetch_open_chat_extras(chat_id)?;
            self.maybe_download_open_chat_media()?;
            if let HistoryOpen::Message(target) = open {
                return self.jump_to_message_from_outside(target);
            }
            return self.fetch_history();
        }
        self.cancel_outgoing_typing()?;
        self.close_open_chat()?;
        // A chat window's waiting save still goes.
        let _ = self.settle_pending_draft();
        self.session.open_chat(chat_id);
        self.session.prepare_history_window(chat_id);
        // Channels are ungated since Phase 2.2: they follow the normal
        // openChat / history path; sponsored rows fetch for every channel.
        // A chat shown in its own window is open in TDLib already.
        if !self.session.window_chats.contains(&chat_id)
            && let Err(err) = self.send_open_chat(chat_id)
        {
            // TDLib never heard of the chat: it must not stay "open" here,
            // or selecting it again would skip `openChat` for good.
            self.session.leave_open_chat();
            return Err(err);
        }
        self.clear_unread_mark_on_open(chat_id);
        self.fetch_open_chat_extras(chat_id)?;
        self.fetch_pinned_messages(chat_id)?;
        match open {
            HistoryOpen::Message(target) => self.jump_to_message_from_outside(target),
            HistoryOpen::Default => self.fetch_history(),
        }
    }

    /// What an opened chat needs besides its history: membership, bot
    /// info and commands, the reply keyboard, viewed rows, thumbnails,
    /// sponsored rows, the forum flag and topics, the header extras. Reads
    /// the session's open chat, so a chat shown in its own window runs it
    /// under `Session::with_open_chat`.
    pub(crate) fn fetch_open_chat_extras(
        &mut self,
        chat_id: ChatId,
    ) -> Result<(), ConnectSendError> {
        self.maybe_probe_channel_membership()?;
        self.maybe_fetch_bot_info()?;
        self.maybe_fetch_open_user_full_info()?;
        self.maybe_fetch_paid_messages_info()?;
        self.maybe_fetch_bot_commands()?;
        // A failed send here must not cancel the other extras.
        let _ = self.maybe_fetch_group_bot_commands();
        self.maybe_fetch_reply_markup()?;
        self.maybe_view_open_messages()?;
        self.maybe_download_open_thumbs()?;
        self.fetch_sponsored_messages(chat_id)?;
        // Phase 5.1: forum supergroups resolve `is_forum` from the
        // `supergroup` object (`chatTypeSupergroup` has no forum flag), then
        // load their topic list.
        self.maybe_fetch_supergroup_forum(chat_id)?;
        // Parity slice: channel/supergroup header extras.
        self.maybe_fetch_supergroup_profile(chat_id)?;
        self.maybe_fetch_supergroup_full_info_for_header(chat_id)?;
        // Opening the chat retries a failed topic list; the rows never do.
        self.session.threads.forum_topics.clear_failure(chat_id.0);
        self.maybe_fetch_forum_topics(chat_id)?;
        self.retry_direct_topics_on_open(chat_id);
        Ok(())
    }

    /// Phase 6: open/close the contacts info panel. Live and demo sessions
    /// both keep the target in `Session`; the UI then fetches the panel
    /// data through the driver.
    pub fn set_info_panel(&mut self, target: Option<InfoPanelTarget>) {
        self.session.set_open_info_panel(target);
    }

    /// Slice G1: `deleteChat` (schema 1.8.67, line 11850) — deletes the
    /// chat along with all messages for all members; releases group
    /// usernames. Gated by `chat.can_be_deleted_for_all_users` (line
    /// 11848). The chat is dropped locally on `ok`.
    pub fn delete_chat(&mut self, chat_id: ChatId) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let deletable = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_be_deleted_for_all_users);
        if !deletable {
            return Ok(None);
        }
        let purpose = RequestPurpose::DeleteChat;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self.sender.send_json(&delete_chat(extra, chat_id.0)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Slice CL1: `toggleChatIsPinned` (schema 1.8.67, line 13678).
    /// The pin is optimistic (the target list comes from the chat's
    /// current membership: archive list when `in_archive`, else main);
    /// the authoritative state arrives via `updateChatPosition` and the
    /// pre-request value rides on the pending entry for rollback. The
    /// pin-limit pre-check lives in the UI (TGX behavior).
    pub fn toggle_chat_pin(
        &mut self,
        chat_id: ChatId,
        pin: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::ToggleChatIsPinned;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let (archived, supported) = self
            .session
            .chats
            .get(&chat_id.0)
            .map(|chat| (chat.in_archive(), chat.supported()))
            .unwrap_or((false, false));
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self
            .sender
            .send_json(&toggle_chat_is_pinned(extra, chat_id.0, archived, pin))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        if let Some(chat) = self.session.chats.get_mut(&chat_id.0) {
            let rollback = RequestRollback::ChatPin {
                chat_id: chat_id.0,
                previous: if archived {
                    chat.archive_is_pinned()
                } else {
                    chat.is_pinned()
                },
                shown: pin,
                archived,
            };
            if let Some(position) = chat.position_mut(archived) {
                position.is_pinned = pin;
            }
            if let Some(pending) = self.session.requests.pending_mut(extra) {
                pending.rollback = Some(rollback);
            }
        }
        Ok(Some(extra))
    }

    /// Slice CL1: `toggleChatIsMarkedAsUnread` (schema 1.8.67, line
    /// 13519). Optimistic with rollback; the authoritative flag arrives
    /// via `updateChatIsMarkedAsUnread`.
    pub fn toggle_chat_marked_as_unread(
        &mut self,
        chat_id: ChatId,
        marked: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::ToggleChatIsMarkedAsUnread;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let supported = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.send_chat_unread_mark(chat_id, marked).map(Some)
    }

    /// A view now shows a chat that is marked as unread: the mark goes, on
    /// every device (Telegram Desktop `HistoryWidget::showHistory`, also for
    /// its restored windows). Sent before anything of the chat is viewed:
    /// `viewMessages` clears only TDLib's own copy, and the toggle that
    /// follows it is dropped as unchanged. A forum's row never shows the
    /// chat's own mark, and opening a forum shows its topics.
    pub fn clear_unread_mark_on_open(&mut self, chat_id: ChatId) {
        let marked = self.session.chats.get(&chat_id.0).is_some_and(|chat| {
            chat.is_marked_as_unread && chat.supported() && !chat.is_forum_chat()
        });
        if marked {
            // Refused or unsent, the chat stays marked and still opens.
            let _ = self.send_chat_unread_mark(chat_id, false);
        }
    }

    /// The view in place is back on the history of a chat that was marked
    /// as unread while something covered it: the mark goes, as on opening.
    /// Nothing is viewed until the history's rows are reported.
    pub fn clear_uncovered_unread_mark(&mut self) {
        if let Some(chat_id) = self.session.take_uncovered_mark() {
            self.clear_unread_mark_on_open(chat_id);
        }
    }

    fn send_chat_unread_mark(
        &mut self,
        chat_id: ChatId,
        marked: bool,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self
            .session
            .request(RequestPurpose::ToggleChatIsMarkedAsUnread, Some(chat_id));
        if let Err(err) = self
            .sender
            .send_json(&toggle_chat_is_marked_as_unread(extra, chat_id.0, marked))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        if let Some(chat) = self.session.chats.get_mut(&chat_id.0) {
            let rollback = RequestRollback::ChatMarkedAsUnread {
                chat_id: chat_id.0,
                previous: chat.is_marked_as_unread,
                shown: marked,
            };
            self.session.set_chat_marked_as_unread(chat_id, marked);
            if let Some(pending) = self.session.requests.pending_mut(extra) {
                pending.rollback = Some(rollback);
            }
            self.session.touch_unread();
        }
        Ok(extra)
    }

    /// Slice CL2: `setPinnedChats` (schema 1.8.67, line 13681) — drag
    /// reorder of the pinned chats. `new_ids` is the full new pinned
    /// order (highest first), built by the UI from the current model
    /// order (TGX `ChatsAdapter.movePinnedChat` sends the reordered
    /// array the same way). The model applies it optimistically via
    /// `Session::reorder_pinned_chats`; a refusal restores the
    /// pre-reorder order values. `Ok(None)` = no-op: id-set mismatch
    /// or a reorder already in flight.
    pub fn set_pinned_chat_order(
        &mut self,
        archived: bool,
        new_ids: Vec<i64>,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::SetPinnedChats;
        if self.asked.is_out(&self.session.requests, purpose) {
            return Ok(None);
        }
        if self.session.pinned_chat_ids(archived) == new_ids {
            return Ok(None);
        }
        let previous = self.session.reorder_pinned_chats(archived, &new_ids);
        if previous.is_empty() {
            return Ok(None);
        }
        let extra = self.session.request(purpose, None);
        self.asked.sent(&self.session.requests, purpose, extra);
        if let Err(err) = self
            .sender
            .send_json(&set_pinned_chats(extra, archived, &new_ids))
        {
            self.session.requests.take(extra);
            // Transport failure: undo the optimistic swap with the
            // inverse permutation (same value multiset, original ids).
            let restored: Vec<i64> = previous.iter().map(|(id, _)| *id).collect();
            self.session.reorder_pinned_chats(archived, &restored);
            return Err(err);
        }
        let shown = previous
            .iter()
            .filter_map(|(id, _)| {
                let chat = self.session.chats.get(id)?;
                Some((
                    *id,
                    if archived {
                        chat.archive_order()
                    } else {
                        chat.order()
                    },
                ))
            })
            .collect();
        if let Some(pending) = self.session.requests.pending_mut(extra) {
            pending.rollback = Some(RequestRollback::ChatPinOrder {
                previous,
                shown,
                archived,
            });
        }
        Ok(Some(extra))
    }

    /// Slice CL2: `readChatList` (schema 1.8.67, line 13684) — mark all
    /// chats in the list as read. The badges clear via
    /// `updateChatReadInbox` / `updateChatUnreadMentionCount`; nothing
    /// is faked locally. `Ok(None)` = nothing unread or a read already
    /// in flight.
    pub fn mark_all_chats_as_read(
        &mut self,
        archived: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::ReadChatList;
        if self.asked.is_out(&self.session.requests, purpose) {
            return Ok(None);
        }
        let any_unread = self.session.chats.values().any(|c| {
            let in_list = if archived {
                c.in_archive()
            } else {
                c.in_main_list()
            };
            in_list && c.is_unread()
        });
        if !any_unread {
            return Ok(None);
        }
        let extra = self.session.request(purpose, None);
        self.asked.sent(&self.session.requests, purpose, extra);
        if let Err(err) = self.sender.send_json(&read_chat_list(extra, archived)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Slice CL2: `clearRecentlyFoundChats` (schema 1.8.67, line 11671).
    /// The recents are cleared optimistically — the schema defines no
    /// update for this, so the client can't wait for confirmation (TGX
    /// `SearchManager.clearRecentlyFoundChats` clears locally too); a
    /// refusal surfaces via `chat_action_error` and the next recents
    /// fetch restores the truth. `Ok(None)` = recents already empty or
    /// a clear already in flight.
    pub fn clear_recently_found_chats(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::ClearRecentlyFoundChats;
        if self.asked.is_out(&self.session.requests, purpose) {
            return Ok(None);
        }
        if !(self.session.search.search.is_recents()
            && !self.session.search.search.chat_ids.is_empty())
        {
            return Ok(None);
        }
        let extra = self.session.request(purpose, None);
        self.asked.sent(&self.session.requests, purpose, extra);
        if let Err(err) = self.sender.send_json(&clear_recently_found_chats(extra)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.search.search.clear_recents();
        Ok(Some(extra))
    }

    /// Slice CL2: `getArchiveChatListSettings` (schema 1.8.67, line
    /// 13421) — one-shot fetch feeding
    /// `ChatListState::archive_settings` (TGX
    /// `SettingsArchiveChatListController` fetches on open the same
    /// way). `Ok(None)` = already fetched or a fetch in flight.
    pub fn fetch_archive_chat_list_settings(
        &mut self,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self
            .session
            .chat_list
            .archive_chat_list_settings()
            .is_some()
            || self.session.chat_list.archive_settings_loading()
        {
            return Ok(None);
        }
        self.reload_archive_chat_list_settings()
    }

    /// `getArchiveChatListSettings` even when a copy is cached, as
    /// tdesktop reloads its global privacy settings for the "Hide new
    /// chats?" suggestion. A fetch already in flight predates the
    /// suggestion, so a new one goes out and takes its place (the older
    /// answer no longer matches the stage).
    pub fn reload_archive_chat_list_settings(
        &mut self,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::GetArchiveChatListSettings;
        let extra = self.session.request(purpose, None);
        if let Err(err) = self
            .sender
            .send_json(&get_archive_chat_list_settings(extra))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        // A cached copy stays on screen while it reloads.
        self.session.chat_list.archive_settings.begin_with(extra);
        Ok(Some(extra))
    }

    /// Slice CL2: `setArchiveChatListSettings` (schema 1.8.67, line
    /// 13424). Optimistic flip of the cached settings; a refusal
    /// restores the previous values. The optimistic value stands
    /// until the next fetch.
    pub fn set_archive_chat_list_settings(
        &mut self,
        settings: ArchiveChatListSettings,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::SetArchiveChatListSettings;
        if self.asked.is_out(&self.session.requests, purpose) {
            return Ok(None);
        }
        let Some(current) = self.session.chat_list.archive_chat_list_settings() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if current == settings {
            return Ok(None);
        }
        let extra = self.session.request(purpose, None);
        self.asked.sent(&self.session.requests, purpose, extra);
        if let Err(err) = self
            .sender
            .send_json(&set_archive_chat_list_settings(extra, settings))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.chat_list.edit_archive_settings(Some(settings));
        if let Some(pending) = self.session.requests.pending_mut(extra) {
            pending.rollback = Some(RequestRollback::ArchiveChatListSettings {
                previous: Some(current),
                shown: settings,
            });
        }
        Ok(Some(extra))
    }

    /// Slice CL2: Saved Messages — `createPrivateChat` with the own user
    /// id (schema 1.8.67, line 9590: "Call createPrivateChat with
    /// getOption(\"my_id\") and open the chat"). The `chat` answer opens
    /// the chat via the `CreatePrivateChat` pending purpose. `Ok(None)`
    /// = own id unknown (call `getMe` first) or a creation for the
    /// own user already in flight; the UI prefers the already-listed self chat when one
    /// exists.
    pub fn create_private_chat_with_self(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(my_id) = self.session.my_user_id else {
            return Ok(None);
        };
        self.create_private_chat_for(my_id)
    }

    /// B1: `createPrivateChat` with an arbitrary user id (schema 1.8.67,
    /// line 9588) — the user button on an inline keyboard. The `chat`
    /// answer opens the chat via the `CreatePrivateChat` pending purpose.
    /// `Ok(None)` = a creation for the same user already in flight; the UI prefers an
    /// already-listed private chat with the user when one exists.
    pub fn create_private_chat_for(
        &mut self,
        user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::CreatePrivateChat;
        // A private chat's id is its user's id, so the request is keyed by
        // the chat it creates: another user's creation in flight does not
        // swallow this one, and only the same user's does.
        let chat = ChatId(user_id);
        if self.session.requests.has_purpose_for_chat(purpose, chat) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat));
        if let Err(err) = self
            .sender
            .send_json(&create_private_chat(extra, user_id, false))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Slice CL1: `deleteChatHistory` (schema 1.8.67, line 11845). The
    /// chat stays in the chat list (`remove_from_chat_list: false`);
    /// `revoke` clears for everyone when
    /// `chat.can_be_deleted_for_all_users` (the UI gates the choice).
    pub fn clear_chat_history(
        &mut self,
        chat_id: ChatId,
        revoke: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::DeleteChatHistory;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let is_saved = self.session.is_saved_messages(chat_id);
        let Some(chat) = self
            .session
            .chats
            .get(&chat_id.0)
            .filter(|chat| chat.supported())
        else {
            return Ok(None);
        };
        let Some(plan) = crate::clear_history::plan(chat, is_saved) else {
            return Ok(None);
        };
        let is_bot = self.session.is_regular_bot_chat(&chat.kind);
        let revoke = if is_bot {
            false
        } else {
            match plan.revoke {
                crate::clear_history::Revoke::Choose => revoke,
                crate::clear_history::Revoke::Fixed(fixed) => fixed,
            }
        };
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self
            .sender
            .send_json(&delete_chat_history(extra, chat_id.0, false, revoke))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// `deleteChatMessagesByDate` (schema 1.8.67, line 14157): deletes all
    /// messages between `min_date` and `max_date` in private chats and basic
    /// groups; `revoke` is permitted only on non-self private chats where TDLib
    /// sets `can_be_deleted_for_all_users`.
    pub fn delete_chat_messages_by_date(
        &mut self,
        chat_id: ChatId,
        min_date: i32,
        max_date: i32,
        revoke: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || min_date > max_date {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::DeleteChatMessagesByDate;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let is_saved = self.session.is_saved_messages(chat_id);
        let Some(plan) = self
            .session
            .chats
            .get(&chat_id.0)
            .and_then(|chat| crate::clear_history::delete_by_date_plan(chat, is_saved))
        else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let revoke = revoke && plan.allow_revoke;
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self.sender.send_json(&delete_chat_messages_by_date(
            extra, chat_id.0, min_date, max_date, revoke,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Slice CL1: remove a chat from the chat list (`deleteChatHistory` with
    /// `remove_from_chat_list: true`, schema 1.8.67, line 11845). `revoke`
    /// deletes for the other side as well when the chat is an eligible
    /// private or secret chat; Saved Messages, regular bots, basic groups,
    /// and supergroups/channels clamp `revoke` to `false` here (groups and
    /// channels delete for all via [`Self::delete_chat`]).
    pub fn remove_chat_from_list(
        &mut self,
        chat_id: ChatId,
        revoke: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::RemoveChatFromList;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id)
            || self
                .session
                .requests
                .has_purpose_for_chat(RequestPurpose::CloseSecretChatBeforeDelete, chat_id)
            || self
                .session
                .requests
                .has_purpose_for_chat(RequestPurpose::RevokeSecretChatBeforeClose, chat_id)
        {
            return Ok(None);
        }
        let Some(chat) = self.session.chats.get(&chat_id.0).filter(|chat| {
            chat.supported()
                && (chat.can_be_deleted_only_for_self || chat.can_be_deleted_for_all_users)
        }) else {
            return Ok(None);
        };
        let effective_revoke = match self.session.delete_chat_plan(chat) {
            Some(plan) if plan.target == crate::clear_history::DeleteChatTarget::Private => {
                plan.effective_revoke(revoke)
            }
            _ => false,
        };
        if let crate::telegram::envelope::ChatKind::Secret { secret_chat_id, .. } = chat.kind
            && chat.secret_state != Some(crate::telegram::envelope::SecretChatState::Closed)
        {
            if effective_revoke {
                let extra = self
                    .session
                    .request(RequestPurpose::RevokeSecretChatBeforeClose, Some(chat_id));
                if let Err(err) = self
                    .sender
                    .send_json(&delete_chat_history(extra, chat_id.0, true, true))
                {
                    self.session.requests.take(extra);
                    return Err(err);
                }
                return Ok(Some(extra));
            }
            let extra = self
                .session
                .request(RequestPurpose::CloseSecretChatBeforeDelete, Some(chat_id));
            if let Err(err) = self
                .sender
                .send_json(&crate::telegram::requests::close_secret_chat(
                    extra,
                    secret_chat_id,
                ))
            {
                self.session.requests.take(extra);
                return Err(err);
            }
            return Ok(Some(extra));
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self.sender.send_json(&delete_chat_history(
            extra,
            chat_id.0,
            true,
            effective_revoke,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// "Delete and leave" on a basic group. tdesktop leaves first
    /// (`messages.deleteChatUser` for self) and deletes the history
    /// whether or not that worked (`ApiWrap::deleteConversation`);
    /// Telegram X sends `setChatMemberStatus(left)` then
    /// `deleteChatHistory`. Here `leaveChat` goes out now and
    /// `maybe_finish_leave_deletes` sends the history deletion once it
    /// answers, ok or error.
    pub fn delete_and_leave_basic_group(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::LeaveBeforeDelete;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self.sender.send_json(&leave_chat(extra, chat_id)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Send the queued history deletions of chats whose `leaveChat` or
    /// `closeSecretChat` finished, and `closeSecretChat` after a revoked
    /// secret-chat deletion finished.
    pub(crate) fn maybe_finish_leave_deletes(&mut self) -> Result<(), ConnectSendError> {
        let queue = std::mem::take(&mut self.session.chat_list.delete_after_leave);
        let mut queue = queue.into_iter();
        while let Some(chat_id) = queue.next() {
            if let Err(err) = self.remove_chat_from_list(chat_id, false) {
                // The chats that did not go out wait for the next ingest,
                // as the folder removals do.
                let waiting = &mut self.session.chat_list.delete_after_leave;
                waiting.push(chat_id);
                waiting.extend(queue);
                return Err(err);
            }
        }
        let secret_delete_queue =
            std::mem::take(&mut self.session.chat_list.delete_secret_after_close);
        let mut secret_delete_queue = secret_delete_queue.into_iter();
        while let Some(chat_id) = secret_delete_queue.next() {
            if !self
                .session
                .requests
                .has_purpose_for_chat(RequestPurpose::RemoveChatFromList, chat_id)
            {
                let extra = self
                    .session
                    .request(RequestPurpose::RemoveChatFromList, Some(chat_id));
                if let Err(err) = self
                    .sender
                    .send_json(&delete_chat_history(extra, chat_id.0, true, false))
                {
                    self.session.requests.take(extra);
                    let waiting = &mut self.session.chat_list.delete_secret_after_close;
                    waiting.push(chat_id);
                    waiting.extend(secret_delete_queue);
                    return Err(err);
                }
            }
        }
        let secret_close_queue =
            std::mem::take(&mut self.session.chat_list.close_secret_after_revoke);
        let mut secret_close_queue = secret_close_queue.into_iter();
        while let Some(chat_id) = secret_close_queue.next() {
            match self.close_secret_chat(chat_id) {
                Ok(_) | Err(ConnectSendError::InvalidRequest) => {}
                Err(err) => {
                    let waiting = &mut self.session.chat_list.close_secret_after_revoke;
                    waiting.push(chat_id);
                    waiting.extend(secret_close_queue);
                    return Err(err);
                }
            }
        }
        Ok(())
    }

    /// Slice CL3: `reportChat` (TDLib 1.8.67, schema line 15693) — the
    /// simple spam-report flow (empty option_id/message_ids/text,
    /// schema:3667). Returns `Ok(None)` when the chat is missing or
    /// `can_be_reported` is false; the `ReportChatResult` outcome
    /// surfaces via `Session::report_chat_outcome`.
    pub fn report_chat(&mut self, chat_id: ChatId) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let reportable = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_be_reported);
        if !reportable {
            return Ok(None);
        }
        let purpose = RequestPurpose::ReportChat;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self.sender.send_json(&report_chat(extra, chat_id.0)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Batch 8: `removeChatActionBar` — the bar's close button. The bar is
    /// dropped locally at once; TDLib confirms with `updateChatActionBar`.
    pub fn dismiss_chat_action_bar(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.chat_action_bar(chat_id).is_none() {
            return Ok(None);
        }
        let purpose = RequestPurpose::RemoveChatActionBar;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self
            .sender
            .send_json(&remove_chat_action_bar(extra, chat_id.0))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.set_chat_action_bar(chat_id.0, None);
        Ok(Some(extra))
    }

    /// Move the chat to `chatListArchive` (`addChatToList`).
    pub fn archive_chat(&mut self, chat_id: ChatId) -> Result<RequestId, ConnectSendError> {
        self.send_add_chat_to_list(chat_id, true)
    }

    /// Move the chat back to `chatListMain` (`addChatToList`).
    pub fn unarchive_chat(&mut self, chat_id: ChatId) -> Result<RequestId, ConnectSendError> {
        self.send_add_chat_to_list(chat_id, false)
    }

    fn send_add_chat_to_list(
        &mut self,
        chat_id: ChatId,
        archive: bool,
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
        let json = add_chat_to_list(extra, chat_id, archive);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }
}
