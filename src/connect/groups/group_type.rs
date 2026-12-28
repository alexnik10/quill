//! Connect driver: the group and channel Type box (tdesktop
//! `edit_peer_type_box.cpp`): link checks, the public links limit and
//! freeing a link, and the save of the box's choice.
use super::*;
use crate::group_type::GroupTypeEdit;
use crate::state::{
    EditAfterUpgrade, GroupTypePurpose, PublicChatsFetch, PublicLinkRevoke, PublicLinkStage,
    UsernameCheck,
};
use crate::telegram::requests::{
    check_chat_username, check_created_public_chats_limit, disable_all_supergroup_usernames,
    reorder_supergroup_active_usernames, set_supergroup_username,
    upgrade_basic_group_chat_to_supergroup_chat,
};

fn purpose(purpose: GroupTypePurpose) -> RequestPurpose {
    RequestPurpose::Groups(GroupsPurpose::GroupType(purpose))
}

impl<S: JsonSender> ConnectDriver<S> {
    /// `checkChatUsername` for the text in the link field. A basic group
    /// is checked as a chat being created (`chat_id` 0), as it becomes a
    /// supergroup before the link is set.
    ///
    /// A check that cannot be sent is a failed check of that text: the box
    /// says so and Save asks again, instead of "Checking..." with nobody to
    /// answer.
    pub fn check_group_username(
        &mut self,
        chat_id: ChatId,
        username: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let sent = self.send_group_username_check(chat_id, username);
        if sent.is_err() {
            self.session.groups.group_type.check = UsernameCheck::Failed {
                chat_id,
                username: username.to_string(),
            };
        }
        sent
    }

    fn send_group_username_check(
        &mut self,
        chat_id: ChatId,
        username: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let target = match self.session.chats.get(&chat_id.0).map(|chat| &chat.kind) {
            Some(ChatKind::Supergroup { .. }) => chat_id.0,
            Some(ChatKind::BasicGroup { .. }) => 0,
            _ => return Ok(None),
        };
        let extra = self
            .session
            .request(purpose(GroupTypePurpose::CheckChatUsername), Some(chat_id));
        self.send_json_request(extra, &check_chat_username(extra, ChatId(target), username))?;
        // Only a check that went out is "in flight": a failed send leaves
        // the field as it was, with no answer to wait for.
        self.session.groups.group_type.check = UsernameCheck::Checking {
            request: extra,
            chat_id,
            username: username.to_string(),
        };
        Ok(Some(extra))
    }

    /// `checkCreatedPublicChatsLimit`, asked when a private chat's Type box
    /// opens so Public can show the limit box straight away.
    pub fn check_public_chats_limit(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = purpose(GroupTypePurpose::CheckPublicChatsLimit);
        if self.asked.is_out(&self.session.requests, purpose) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, None);
        self.asked.sent(&self.session.requests, purpose, extra);
        self.send_json_request(extra, &check_created_public_chats_limit(extra))
            .map(Some)
    }

    /// `getCreatedPublicChats` for the limit box's "Your public
    /// communities" list (tdesktop `PublicsController::prepare`).
    pub fn load_created_public_chats(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            // A refused ask is a failed fetch the box draws with Retry, not
            // a list left on None that the next render asks for again.
            self.session.groups.group_type.public_chats = PublicChatsFetch::Failed;
            return Err(ConnectSendError::InvalidRequest);
        }
        let state = &mut self.session.groups.group_type;
        if matches!(state.public_chats, PublicChatsFetch::Loading(_)) {
            return Ok(None);
        }
        let extra = self
            .session
            .request(purpose(GroupTypePurpose::GetCreatedPublicChats), None);
        self.session.groups.group_type.public_chats = PublicChatsFetch::Loading(extra);
        self.send_json_request(extra, &crate::earn::get_created_public_chats(extra))
            .map(Some)
            .inspect_err(|_| {
                self.session.groups.group_type.public_chats = PublicChatsFetch::Failed;
            })
    }

    /// The limit box's Retry after a failed list.
    pub fn retry_created_public_chats(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if self.session.groups.group_type.public_chats != PublicChatsFetch::Failed {
            return Ok(None);
        }
        self.load_created_public_chats()
    }

    /// Revoke from the limit box: the chat loses its link and every
    /// other active username (tdesktop `rowRightActionClicked`).
    pub fn revoke_public_link(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.groups.group_type.revoke.is_revoking() {
            return Ok(None);
        }
        let Some(ChatKind::Supergroup { supergroup_id, .. }) = self
            .session
            .chats
            .get(&chat_id.0)
            .map(|chat| chat.kind.clone())
        else {
            return Ok(None);
        };
        let clear = self
            .session
            .request(RequestPurpose::SetSupergroupUsername, Some(chat_id));
        self.send_json_request(clear, &set_supergroup_username(clear, supergroup_id, ""))?;
        // The first request is out: record it before the second goes, so a
        // failed second send still ends in a settled revoke (the note and a
        // fresh list) instead of a link cleared with nothing to say so.
        self.session.groups.group_type.revoke = PublicLinkStage::Revoking(PublicLinkRevoke {
            chat_id,
            requests: vec![clear],
        });
        let disable = self.session.request(
            purpose(GroupTypePurpose::DisableAllUsernames),
            Some(chat_id),
        );
        if let Err(err) = self.send_json_request(
            disable,
            &disable_all_supergroup_usernames(disable, supergroup_id),
        ) {
            self.session.groups.group_type.revoke.request_failed();
            return Err(err);
        }
        if let Some(revoke) = self.session.groups.group_type.revoke.revoking_mut() {
            revoke.requests.push(disable);
        }
        Ok(Some(clear))
    }

    /// The Edit box's Save of the Type box's choice. A basic group sends
    /// only the upgrade; `kind` and `info` wait for the new supergroup
    /// (tdesktop `saveUsername` migrates first).
    pub fn save_group_type(
        &mut self,
        chat_id: ChatId,
        kind: &[GroupTypeEdit],
        info: &[crate::group_info_edit::GroupInfoEdit],
    ) -> Result<Vec<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // A new Save starts with no refusal shown (the upgrade path sends
        // no `save_group_info`, which clears it otherwise).
        self.session.groups.info_edit_errors.remove(&chat_id.0);
        if kind.first() == Some(&GroupTypeEdit::Upgrade) {
            if !self.session.chat_is_owner(chat_id) {
                return Err(ConnectSendError::InvalidRequest);
            }
            let extra = self
                .session
                .request(RequestPurpose::UpgradeBasicGroup, Some(chat_id));
            self.send_json_request(
                extra,
                &upgrade_basic_group_chat_to_supergroup_chat(extra, chat_id.0),
            )?;
            self.session.groups.group_type.after_upgrade.push((
                extra,
                EditAfterUpgrade {
                    old: chat_id,
                    info: info.to_vec(),
                    kind: kind.iter().skip(1).cloned().collect(),
                },
            ));
            return Ok(vec![extra]);
        }
        let mut sent = self.save_group_info(chat_id, info)?.text;
        sent.extend(self.send_group_type_edits(chat_id, kind)?);
        Ok(sent)
    }

    fn send_group_type_edits(
        &mut self,
        chat_id: ChatId,
        kind: &[GroupTypeEdit],
    ) -> Result<Vec<RequestId>, ConnectSendError> {
        let supergroup_id = match self.session.chats.get(&chat_id.0).map(|chat| &chat.kind) {
            Some(ChatKind::Supergroup { supergroup_id, .. }) => Some(*supergroup_id),
            _ => None,
        };
        let mut sent = Vec::new();
        for edit in kind {
            let request = match (edit, supergroup_id) {
                (GroupTypeEdit::Upgrade, _) => None,
                (GroupTypeEdit::NoForwards(on), _) => {
                    self.set_chat_protected_content(chat_id, *on)?
                }
                (_, None) => None,
                (GroupTypeEdit::DisableAllUsernames, Some(supergroup_id)) => {
                    let extra = self.session.request(
                        purpose(GroupTypePurpose::DisableAllUsernames),
                        Some(chat_id),
                    );
                    self.send_json_request(
                        extra,
                        &disable_all_supergroup_usernames(extra, supergroup_id),
                    )?;
                    Some(extra)
                }
                (GroupTypeEdit::ReorderUsernames(order), Some(supergroup_id)) => {
                    let extra = self
                        .session
                        .request(RequestPurpose::ReorderSupergroupUsernames, Some(chat_id));
                    self.send_json_request(
                        extra,
                        &reorder_supergroup_active_usernames(extra, supergroup_id, order),
                    )?;
                    Some(extra)
                }
                (GroupTypeEdit::Username(name), Some(_)) => {
                    self.set_supergroup_username(chat_id, name)?
                }
                (GroupTypeEdit::JoinToSend(on), Some(_)) => {
                    self.set_group_join_to_send(chat_id, *on)?
                }
                (
                    GroupTypeEdit::JoinByRequest {
                        enabled,
                        apply_to_invite_links,
                    },
                    Some(_),
                ) => self.toggle_supergroup_join_by_request(
                    chat_id,
                    *enabled,
                    *apply_to_invite_links,
                )?,
            };
            sent.extend(request);
        }
        Ok(sent)
    }

    /// Before `apply` takes the pending request: the rest of a save that
    /// waits for this upgrade, and whether it succeeded.
    pub(crate) fn capture_edit_after_upgrade(
        &mut self,
        owned: &crate::telegram::client::OwnedEnvelope,
    ) -> Option<(EditAfterUpgrade, bool)> {
        let extra = owned.envelope.extra?;
        let waiting = &mut self.session.groups.group_type.after_upgrade;
        let pos = waiting.iter().position(|(id, _)| *id == extra)?;
        let (_, edit) = waiting.remove(pos);
        let ok = !matches!(
            owned.envelope.payload,
            crate::telegram::envelope::EnvelopePayload::Error(_)
        );
        Some((edit, ok))
    }

    /// After `apply`: send the waiting save to the new supergroup.
    pub(crate) fn run_edit_after_upgrade(&mut self, edit: EditAfterUpgrade, ok: bool) {
        if !ok {
            return;
        }
        // The edits were queued for a chat that now has no id to send them
        // to (the answer named none): say so, as for a failed send, instead
        // of dropping them after the box closed as saved.
        let saved = self.session.upgraded_chat_for(edit.old).is_some_and(|new| {
            match self.save_group_type(new, &edit.kind, &edit.info) {
                Ok(sent) => {
                    self.session.groups.sent_after_upgrade.extend(sent);
                    true
                }
                Err(_) => false,
            }
        });
        if !saved {
            self.session.chats_state.chat_action_error.push(
                crate::lang::tr(crate::lang::keys::Q_GROUP_UPGRADED_LINK_NOT_SAVED).to_string(),
            );
        }
    }
}
