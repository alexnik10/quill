//! Connect driver: contacts and user info.
use super::*;
use crate::ids::{ChatId, FileId, RequestId};
use crate::settings::save_contact_prefs;
use crate::state::RequestPurpose;
use crate::state::UsersPurpose;
use crate::telegram::requests::{
    ImportedContact, add_contact, clear_imported_contacts, get_contacts, get_user_full_info,
    import_contacts, remove_contacts, set_message_sender_block_list, share_phone_number,
};

impl<S: JsonSender> ConnectDriver<S> {
    /// Phase 6: `getContacts` for the contacts tab. Fires once per list
    /// (the list's own stage dedupes it); a failed attempt clears its error flag on retry. The `users` response
    /// lands the id list; user objects arrive via `updateUser`.
    pub fn fetch_contacts(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            // Nothing can go out: a list nothing asked for lands in the
            // failed stage (with its Retry), not a "Loading contacts..."
            // nothing will end.
            let contacts = &mut self.session.users_state.contacts;
            if contacts.can_ask() {
                contacts.fail_dropping_data(ConnectSendError::InvalidRequest.stage_line());
            }
            return Err(ConnectSendError::InvalidRequest);
        }
        let contacts = &self.session.users_state.contacts;
        // The list's own stage says whether a fetch is out: an older request
        // an `Outdated` list no longer waits for is ignored when it lands.
        if !(contacts.can_ask() || contacts.is_outdated()) {
            return Ok(None);
        }
        let extra = self.session.request(RequestPurpose::GetContacts, None);
        let contacts = &mut self.session.users_state.contacts;
        contacts.begin_with(extra);
        if let Err(err) = self.sender.send_json(&get_contacts(extra)) {
            self.session.requests.take(extra);
            // Nothing is in flight: the tab shows the error and its Retry,
            // not "Loading contacts...".
            self.session
                .users_state
                .contacts
                .fail_dropping_data(err.stage_line());
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// A contact change outdated the list (add, delete, import, clear), or
    /// the list was never loaded: fetch it again for the tab that shows it.
    /// A list that failed waits for Retry; a send that fails ends the loading with
    /// Retry instead of leaving "Loading contacts..." up.
    pub fn refetch_invalidated_contacts(&mut self) {
        // A list nothing asked for yet is asked for too (sync off, so the
        // tab's own open did not): its tab would read "Loading" for good.
        let contacts = &self.session.users_state.contacts;
        if !(contacts.is_outdated() || contacts.is_idle()) {
            return;
        }
        // A list nothing asked for stays idle until the path is active:
        // the tab asks again then, instead of showing a failure for good.
        if contacts.is_idle() && !self.chats_path_active() {
            return;
        }
        // A fetch out from before the change is no longer waited for
        // (`outdate` dropped its request), so the refetch below goes out
        // and the old answer lands nowhere.
        // A fetch refused before it began (the chats path is not active)
        // leaves the list idle: it ends in the error line and its Retry
        // too, not in a tab that stays on "Loading contacts...".
        if let Err(err) = self.fetch_contacts()
            && self.session.users_state.contacts.is_outdated()
        {
            self.session
                .users_state
                .contacts
                .fail_dropping_data(err.stage_line());
        }
    }

    /// Phase 6: user-scoped `getUserFullInfo` for the user info panel
    /// (opened from the contacts list, where there is no chat to resolve
    /// through). Deduped by the cached info and the entry's own ask in
    /// flight (`UserFullInfos::is_loading`); the id-less response
    /// correlates via `PendingRequest::user_id` and its request id.
    pub fn fetch_user_full_info(
        &mut self,
        user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.session
            .users_state
            .user_full_infos
            .forget_failure(&user_id);
        self.send_user_full_info(user_id)
    }

    /// The ask a render makes for a user's full info: once, and not again
    /// after it failed (`fetch_user_full_info` is the retry).
    pub fn ensure_user_full_info(
        &mut self,
        user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if self.session.users_state.user_full_infos.failed(&user_id) {
            return Ok(None);
        }
        self.send_user_full_info(user_id)
    }

    fn send_user_full_info(&mut self, user_id: i64) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self
            .session
            .users_state
            .user_full_infos
            .contains_key(&user_id)
            || self
                .session
                .users_state
                .user_full_infos
                .is_loading(&user_id)
        {
            return Ok(None);
        }
        self.send_full_info_request(user_id).map(Some)
    }

    /// `getUserFullInfo` for `user_id`, and the entry that waits for its
    /// answer: every ask goes through here, so its answer and its error
    /// find the ask they belong to.
    pub(crate) fn send_full_info_request(
        &mut self,
        user_id: i64,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self
            .session
            .request_for_user(RequestPurpose::GetUserFullInfo, user_id);
        if let Err(err) = self.sender.send_json(&get_user_full_info(extra, user_id)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session
            .users_state
            .user_full_infos
            .begin(user_id, extra);
        Ok(extra)
    }

    /// The open private chat's `getUserFullInfo`, as tdesktop's
    /// `handlePeerUpdate` requests the full user it does not know yet: it
    /// says whether the user accepts voice and video messages. Bot chats
    /// fetch theirs in `maybe_fetch_bot_info`.
    pub(crate) fn maybe_fetch_open_user_full_info(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        let Some(user_id) = self
            .session
            .open_chat_id()
            .and_then(|chat_id| self.session.private_chat_user_id(chat_id))
        else {
            return Ok(());
        };
        if Some(user_id) == self.session.my_user_id || self.session.is_bot_user(user_id) {
            return Ok(());
        }
        self.fetch_user_full_info(user_id).map(|_| ())
    }

    /// `getUserFullInfo` for a video userpic whose clips are not known
    /// (tdesktop `updateFullForced`): asked once per photo, even when an
    /// older answer is cached, since its photo is a previous one.
    pub fn fetch_userpic_full_info(
        &mut self,
        user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.fetch_userpic_full_info_at(user_id, crate::clock::Instant::now())
    }

    /// [`Self::fetch_userpic_full_info`] at `now`. The ask is recorded once
    /// it is out, so a send that failed leaves nothing to release.
    pub fn fetch_userpic_full_info_at(
        &mut self,
        user_id: i64,
        now: crate::clock::Instant,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self
            .session
            .users_state
            .user_full_infos
            .is_loading(&user_id)
            || !self.session.userpic_full_info_due(user_id, now)
        {
            return Ok(None);
        }
        let extra = self.send_full_info_request(user_id)?;
        self.session.userpic_full_info_sent(user_id, extra);
        Ok(Some(extra))
    }

    /// The info panel's media counts for `chat_id`: one
    /// `getChatMessageCounts` for every `MEDIA_COUNT_FILTERS` entry, on
    /// every open. Counts already known stay shown while the new ones are out and
    /// each answer replaces its own; a count still out is not asked twice.
    pub fn fetch_chat_media_counts(
        &mut self,
        chat_id: crate::ids::ChatId,
    ) -> Result<(), ConnectSendError> {
        let topic = self.session.media_scope(chat_id);
        self.fetch_media_counts_of(chat_id, topic)
    }

    /// [`Self::fetch_chat_media_counts`] for the list `topic` names.
    pub(super) fn fetch_media_counts_of(
        &mut self,
        chat_id: crate::ids::ChatId,
        topic: crate::ids::TopicId,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        let first = !self
            .session
            .media
            .chat_media_counts
            .contains_key(&(chat_id.0, topic));
        if first {
            self.session
                .media
                .chat_media_counts
                .insert((chat_id.0, topic), Default::default());
        }
        let filters: Vec<&str> = crate::telegram::requests::MEDIA_COUNT_FILTERS
            .iter()
            .map(|(filter, _)| *filter)
            .collect();
        if let Err(err) = self.send_chat_message_counts(chat_id, topic, 0, &filters) {
            if first {
                self.session
                    .media
                    .chat_media_counts
                    .remove(&(chat_id.0, topic));
            }
            return Err(err);
        }
        Ok(())
    }

    /// The panel follows the view into a topic or out of one: the counts it
    /// now shows are asked when none are held.
    pub fn sync_panel_media_counts(&mut self) {
        if self.session.users_state.open_info_panel.is_none() {
            return;
        }
        let Some(chat_id) = self.session.open_chat_id() else {
            return;
        };
        // Only a chat with topics has a second list to move to.
        let topics =
            self.session.is_saved_messages(chat_id) || self.session.chat_has_topics(chat_id);
        let scope = self.session.media_scope(chat_id);
        if topics
            && !self
                .session
                .media
                .chat_media_counts
                .contains_key(&(chat_id.0, scope))
        {
            let _ = self.fetch_chat_media_counts(chat_id);
        }
    }

    /// A full profile opened over the view is about the whole chat, not
    /// the open topic: its counts, and the gallery its rows open. The next
    /// panel opened follows the view again.
    pub fn show_full_profile_media(&mut self) {
        self.session.show_full_profile_media();
        if let Some(chat_id) = self.session.open_chat_id()
            && self.session.chat_has_topics(chat_id)
        {
            let _ = self.fetch_chat_media_counts(chat_id);
        }
    }

    /// Show the open topic's media in the panel, or the whole chat's.
    pub fn set_panel_scope(&mut self, scope: crate::state::PanelScope) {
        self.session.set_panel_scope(scope);
        self.sync_panel_media_counts();
    }

    /// One `getChatMessageCounts` whose counts land under the keys from
    /// `first` on. Nothing is sent while the same set is still out.
    pub(super) fn send_chat_message_counts(
        &mut self,
        chat_id: crate::ids::ChatId,
        topic: crate::ids::TopicId,
        first: u8,
        filters: &[&str],
    ) -> Result<(), ConnectSendError> {
        let purpose = RequestPurpose::Users(UsersPurpose::GetChatMessageCounts { first });
        if self
            .session
            .requests
            .ids_for_chat(&[purpose], chat_id)
            .into_iter()
            .filter_map(|id| self.session.requests.get(id))
            .any(|pending| pending.topic_scope() == topic)
        {
            return Ok(());
        }
        let extra = self.session.request_in_topic(purpose, chat_id, topic);
        let json =
            crate::telegram::requests::get_chat_message_counts(extra, chat_id, &topic, filters);
        if let Err(err) = self.sender.send_json(&json) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(())
    }

    /// Phase 6: `addContact` from the add-contact dialog. The reducer
    /// invalidates the contacts list on `ok`; the new contact row arrives
    /// via `updateUser`. `share_phone_number` stays `false` — sharing the
    /// user's own number is a privacy decision the dialog does not ask
    /// for (documented in DECISIONS.md).
    pub fn add_contact(
        &mut self,
        user_id: i64,
        phone_number: &str,
        first_name: &str,
        last_name: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.edit_contact(
            user_id,
            phone_number,
            first_name,
            last_name,
            Some(""),
            false,
        )
    }

    /// B10: the edit-contact box (tdesktop `EditContactBox`): `addContact`
    /// is "add or edit", so it renames an existing contact too. `note` is
    /// the contact's private note as it should be (an empty note clears
    /// it), or `None` to keep whatever it is (the box never learned it),
    /// and `share_phone_number` adds the privacy exception that
    /// shows the current user's number to the contact.
    pub fn edit_contact(
        &mut self,
        user_id: i64,
        phone_number: &str,
        first_name: &str,
        last_name: &str,
        note: Option<&str>,
        share_phone_number: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request_for_user(RequestPurpose::AddContact, user_id);
        if let Err(err) = self.sender.send_json(&add_contact(
            extra,
            user_id,
            phone_number,
            first_name,
            last_name,
            note,
            share_phone_number,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Batch 8: `sharePhoneNumber` (schema 1.8.67, line 14584) — the action
    /// bar's "Share my phone number" for a mutual contact. The bar is
    /// dropped locally; TDLib confirms with `updateChatActionBar`.
    pub fn share_phone_number(
        &mut self,
        chat_id: ChatId,
        user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request_for_user(RequestPurpose::SharePhoneNumber, user_id);
        if let Err(err) = self.sender.send_json(&share_phone_number(extra, user_id)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.set_chat_action_bar(chat_id.0, None);
        Ok(Some(extra))
    }

    /// Slice A6: `removeContacts` (schema 1.8.67, line 14528) for one
    /// contact — the user-panel "Delete contact" confirm (TGX
    /// `TdlibUi.deleteContact` → `RemoveContacts`). The reducer
    /// invalidates the contacts list on `ok`.
    pub fn remove_contact(&mut self, user_id: i64) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request_for_user(RequestPurpose::RemoveContact, user_id);
        if let Err(err) = self.sender.send_json(&remove_contacts(extra, &[user_id])) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Slice A6: `importContacts` (schema 1.8.67, line 14517) from the
    /// import dialog's parsed vCard contacts. `Ok(None)` = nothing to
    /// import or an import already in flight. The reducer invalidates
    /// the contacts list on `ok`; the `importedContacts` response itself
    /// carries no per-contact user mapping worth keeping.
    pub fn import_contacts(
        &mut self,
        contacts: &[ImportedContact],
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if contacts.is_empty() {
            return Ok(None);
        }
        let purpose = RequestPurpose::ImportContacts;
        if self.asked.is_out(&self.session.requests, purpose) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, None);
        self.asked.sent(&self.session.requests, purpose, extra);
        if let Err(err) = self.sender.send_json(&import_contacts(extra, contacts)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// The New Contact box (tdesktop `AddContactBox::save` with no user):
    /// `importContacts` with the one phone contact. The answer lands in
    /// `UsersState::new_contact`, and a phone on Telegram opens the
    /// chat. `Ok(None)` while one is in flight.
    pub fn add_contact_by_phone(
        &mut self,
        phone_number: &str,
        first_name: &str,
        last_name: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::AddContactByPhone;
        if self.session.users_state.new_contact.sending().is_some() {
            return Ok(None);
        }
        self.session.users_state.new_contact = crate::state::NewContact::Closed;
        let contact = ImportedContact {
            phone_number: phone_number.to_string(),
            first_name: first_name.to_string(),
            last_name: last_name.to_string(),
            note: String::new(),
        };
        let extra = self.session.request(purpose, None);
        if let Err(err) = self
            .sender
            .send_json(&import_contacts(extra, std::slice::from_ref(&contact)))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.users_state.new_contact = crate::state::NewContact::Sending(extra);
        Ok(Some(extra))
    }

    /// The New Contact box closed: the import it sent opens no chat when
    /// it lands, and the next box may send its own.
    pub fn forget_new_contact(&mut self) {
        self.session.users_state.new_contact = crate::state::NewContact::Closed;
    }

    /// Slice A6: "Delete synced contacts" (TGX
    /// `TdlibContactManager.deleteContacts`, `SyncContactsDeleteInfo`) —
    /// `clearImportedContacts` (schema 1.8.67, line 14539) wipes the
    /// imported set server-side, then `removeContacts` drops the contact
    /// associations TDLib keeps (schema: `clearImportedContacts` leaves
    /// "contact list remains unchanged"). Both are sent in order without
    /// waiting for the first `ok` (TGX issues them the same way), with
    /// TGX's middle empty `changeImportedContacts` step skipped — no
    /// device address book to sync against, so clear+remove fully
    /// achieves the delete (see DECISIONS.md slice A6). The reducer
    /// invalidates the contacts list on either `ok`.
    pub fn delete_synced_contacts(&mut self) -> Result<usize, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let mut sent = 0;
        let extra = self
            .session
            .request(RequestPurpose::ClearImportedContacts, None);
        if let Err(err) = self.sender.send_json(&clear_imported_contacts(extra)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        sent += 1;
        if let Some(ids) = self.session.users_state.contacts.data().cloned()
            && !ids.is_empty()
        {
            let extra = self.session.request(RequestPurpose::RemoveContact, None);
            if let Err(err) = self.sender.send_json(&remove_contacts(extra, &ids)) {
                self.session.requests.take(extra);
                // The clear is already running: the call did not fail as a
                // whole. The note the Contacts tab shows says the second
                // half did not go out.
                self.session.users_state.contacts_notice = Some(err.stage_line());
                return Ok(sent);
            }
            sent += 1;
        }
        Ok(sent)
    }

    /// Slice A6: user-scoped `setMessageSenderBlockList` (schema 1.8.67,
    /// line 14492) for the user info panel, where there is no chat to
    /// resolve through (the chat-scoped twin is
    /// `set_chat_user_blocked`, CL3). The new state arrives via
    /// `updateChatBlockList` / `updateUserFullInfo`.
    pub fn set_user_blocked(
        &mut self,
        user_id: i64,
        block: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.my_user_id.is_some_and(|me| me == user_id) {
            return Ok(None);
        }
        let purpose = RequestPurpose::Users(UsersPurpose::SetMessageSenderBlockList { block });
        if self.session.requests.has_purpose_for_user(purpose, user_id) {
            return Ok(None);
        }
        let extra = self.session.request_for_user(purpose, user_id);
        if let Err(err) = self
            .sender
            .send_json(&set_message_sender_block_list(extra, user_id, block))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Slice A6: persist the contacts preferences edited from the
    /// Contacts tab (same account-scoped dir as the other settings
    /// files).
    pub fn save_contact_prefs(&mut self) -> std::io::Result<()> {
        save_contact_prefs(&self.paths, &self.session.settings.contact_prefs)
    }

    /// Switch "Sync contacts" and save it. A save that fails leaves the
    /// switch where it was, so what shows and what a restart reads agree.
    pub fn set_contact_sync(&mut self, on: bool) -> std::io::Result<()> {
        let was = self.session.settings.contact_prefs.sync_enabled;
        self.session.settings.contact_prefs.sync_enabled = on;
        let saved = self.save_contact_prefs();
        if saved.is_err() {
            self.session.settings.contact_prefs.sync_enabled = was;
        }
        saved
    }

    /// Phase 6: download the small profile photo for the user info panel
    /// (thumb priority). No-op when the user has no photo, or the file is
    /// already local / in flight.
    pub fn download_user_photo(
        &mut self,
        user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        // Prefer the photo from the cached `userFullInfo` (fetched for the
        // panel); fall back to the `user.profile_photo.small` file id.
        let file_id = self
            .session
            .user_full_info(user_id)
            .and_then(|info| info.photo_file_id)
            .map(FileId)
            .unwrap_or_else(|| {
                self.session
                    .user(user_id)
                    .map(|user| FileId(user.photo_small_file_id))
                    .unwrap_or(FileId(0))
            });
        self.download_file(file_id, THUMB_DOWNLOAD_PRIORITY)
    }
}
