//! Failed requests for users, contacts, profiles and secret chats.
use crate::state::*;

impl Session {
    /// Reacts to a failed users request; called by
    /// [`Session::apply_error`] after the shared handling.
    pub(crate) fn apply_users_error(
        &mut self,
        err: &TdError,
        pending: Option<&PendingRequest>,
        extra: Option<RequestId>,
        _seq: u64,
    ) {
        // The failed check is over: its text no longer reads "Checking…".
        // A superseded check (the person typed on) is not the current one:
        // its failure says nothing about the text now being checked.
        let current_check = extra.is_some_and(|id| self.users_state.username_check.end(id));
        if pending.map(|p| p.purpose) == Some(RequestPurpose::CheckUsername) && !current_check {
            return;
        }
        match pending.map(|p| p.purpose) {
            // The own id stays unknown: the probe is not asked again.
            Some(RequestPurpose::GetMe) => {
                self.users_state
                    .my_id_probe
                    .failed(extra, error_reason(err), false);
            }
            Some(RequestPurpose::GetUserFullInfo) => {
                if let Some(request) = pending.map(|p| p.id) {
                    self.userpic_full_info_failed(request, crate::clock::Instant::now());
                }
                let user = pending.and_then(|p| {
                    p.user_id().or_else(|| {
                        p.chat_id
                            .and_then(|chat_id| self.private_chat_user_id(chat_id))
                    })
                });
                if let Some(user) = user {
                    self.users_state.user_full_infos.failed_request(
                        user,
                        pending.map(|p| p.id),
                        error_reason(err),
                    );
                }
            }
            // The counts failed: they stay unknown (or the older ones stay
            // shown) and the next open asks for all of them again, never a
            // zero for good.
            Some(RequestPurpose::Users(UsersPurpose::GetChatMessageCounts { .. })) => {}
            Some(RequestPurpose::GetProfilePhotoEmojiIcons) => {
                self.users_state.profile_photo_emoji_icons.failed(
                    pending.map(|p| p.id),
                    error_reason(err),
                    false,
                );
            }
            Some(RequestPurpose::GetChatPhotoEmojiIcons) => {
                self.users_state.chat_photo_emoji_icons.failed(
                    pending.map(|p| p.id),
                    error_reason(err),
                    false,
                );
            }
            Some(RequestPurpose::GetProfileShareThemeBackdrops) => {
                if let Some(pending) = pending {
                    self.users_state.peer_qr.backdrops.fail(pending.id);
                }
            }
            Some(RequestPurpose::Users(UsersPurpose::GetShareThemeGifts { .. })) => {
                if let Some(pending) = pending {
                    let gifts = &mut self.users_state.peer_qr.gifts;
                    if gifts.is_current(pending.id) {
                        gifts.fail();
                    }
                }
            }
            Some(RequestPurpose::Users(UsersPurpose::SetProfileShareTheme)) => {
                if let Some(pending) = pending {
                    self.users_state
                        .peer_qr
                        .fail_save(pending.id, error_reason(err));
                }
            }
            Some(RequestPurpose::Users(UsersPurpose::GetUserLink { free })) => {
                if let Some(id) = pending.map(|p| p.id) {
                    self.users_state
                        .peer_qr
                        .fail_link(free, id, error_reason(err));
                }
            }
            Some(RequestPurpose::GetBackgroundEmojiIcons) => {
                self.users_state.background_emoji_icons.failed(
                    pending.map(|p| p.id),
                    error_reason(err),
                    false,
                );
            }
            // B10: profile panel fetches keep the reason for a Retry row;
            // refused edits surface as a toast.
            Some(
                RequestPurpose::GetProfileChats(_)
                | RequestPurpose::GetUserProfilePhotos
                | RequestPurpose::GetChatPhotoHistory,
            ) => {
                if let Some(pending) = pending {
                    self.fail_profile_fetch(pending, error_reason(err));
                }
            }
            Some(
                RequestPurpose::SetBirthdate
                | RequestPurpose::SuggestUserBirthdate
                | RequestPurpose::SetMainProfileTab
                | RequestPurpose::SetPersonalChat
                | RequestPurpose::SetUserNote
                | RequestPurpose::SetUserPersonalPhoto,
            ) => {
                self.chats_state
                    .chat_action_error
                    .push(format!("could not save the change (error {})", err.code));
            }
            Some(RequestPurpose::ReportChatPhoto) => {
                self.chats_state
                    .chat_action_error
                    .push(format!("could not send the report (error {})", err.code));
            }
            Some(RequestPurpose::SharePhoneNumber) => {
                self.chats_state.chat_action_error.push(format!(
                    "could not share your phone number (error {})",
                    err.code
                ));
            }
            Some(RequestPurpose::Users(UsersPurpose::SetMessageSenderBlockList { .. })) => {
                self.chats_state.chat_action_error.push(format!(
                    "could not change the block state (error {})",
                    err.code
                ));
            }
            Some(RequestPurpose::BlockSenderFromReplies) => {
                if let Some(block) = self.users_state.replies_block.as_mut()
                    && pending.is_some_and(|p| {
                        block.stage
                            == crate::message_menu_origin::RepliesBlockStage::Submitting(p.id)
                    })
                {
                    block.stage = crate::message_menu_origin::RepliesBlockStage::Editing;
                }
                self.chats_state.chat_action_error.push(
                    crate::lang::tr(crate::lang::keys::Q_CHAT_COULDNT_BLOCK_THE_SENDER_TRY_AGAIN)
                        .to_string(),
                );
            }
            // Slice A6: contacts mutations — the notice surfaces
            // in the contacts settings section.
            Some(RequestPurpose::RemoveContact) => {
                let what = if pending.and_then(|p| p.user_id()).is_some() {
                    "the contact"
                } else {
                    "synced contacts"
                };
                self.users_state.contacts_notice =
                    Some(format!("could not delete {what} (error {})", err.code));
            }
            Some(RequestPurpose::ImportContacts) => {
                self.users_state.contacts_notice =
                    Some(format!("could not import contacts (error {})", err.code));
            }
            Some(RequestPurpose::AddContactByPhone) => {
                let id = pending.map(|p| p.id);
                if let Some(id) = id
                    && self.users_state.new_contact.sending() == Some(id)
                {
                    self.users_state.new_contact =
                        NewContact::Done(id, NewContactOutcome::Failed(err.code));
                }
            }
            Some(RequestPurpose::ClearImportedContacts) => {
                self.users_state.contacts_notice = Some(format!(
                    "could not delete synced contacts (error {})",
                    err.code
                ));
            }
            _ => {}
        }
        // Phase 6: a failed `getContacts` surfaces a retry in the
        // contacts tab instead of a stuck spinner.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetContacts) {
            self.users_state.contacts.failed(
                pending.map(|p| p.id),
                format!("error {}", err.code),
                true,
            );
        }
    }
}
