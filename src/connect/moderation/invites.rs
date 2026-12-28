//! Connect driver: chat invite links and join requests.
use super::*;
use crate::state::send_failed_line;

impl<S: JsonSender> ConnectDriver<S> {
    /// Phase D3a: `getChatInviteLinks` (TDLib 1.8.67, `schema/td_api.tl:14138`).
    /// Lists active invite links from all creators; only admins with the
    /// `can_invite_users` right may call it (TDLib errors otherwise).
    /// Idempotent: a cached `Loaded` result is kept until an explicit
    /// refresh clears it, and no second request goes out while one is in
    /// flight. Returns `Ok(None)` when nothing was sent.
    pub fn fetch_chat_invite_links(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_invite = self.session.chat_can_invite_users(chat_id);
        if !can_invite {
            return Ok(None);
        }
        if matches!(
            self.session.groups.invite_links.get(&chat_id.0),
            Some(InviteLinkFetch::Loading(_) | InviteLinkFetch::Loaded(_))
        ) || self
            .session
            .requests
            .has_purpose_for_chat(RequestPurpose::GetChatInviteLinks, chat_id)
        {
            return Ok(None);
        }
        self.send_chat_invite_links(chat_id)
    }

    /// Ask for the invite link lists that waited for the own user id.
    pub(crate) fn ask_waiting_invite_links(&mut self) -> Result<(), ConnectSendError> {
        if self.session.my_user_id.is_none() {
            return Ok(());
        }
        let waiting = |lists: &std::collections::HashMap<i64, InviteLinkFetch>| {
            lists
                .iter()
                .filter(|(_, fetch)| matches!(fetch, InviteLinkFetch::NeedsOwnId))
                .map(|(chat, _)| ChatId(*chat))
                .collect::<Vec<_>>()
        };
        for chat in waiting(&self.session.groups.invite_links) {
            self.send_chat_invite_links(chat)?;
        }
        for chat in waiting(&self.session.groups.revoked_invite_links) {
            self.fetch_revoked_chat_invite_links(chat)?;
        }
        Ok(())
    }

    /// The `getChatInviteLinks` request itself, under a new id: the list
    /// waits for this request's answer alone.
    fn send_chat_invite_links(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        // `creator_user_id` must be an administrator — yourself unless you
        // own the chat (schema 1.8.67, line 14133); 0 is rejected (400).
        let Some(creator) = self.session.my_user_id else {
            self.session
                .groups
                .invite_links
                .insert(chat_id.0, InviteLinkFetch::NeedsOwnId);
            return Ok(None);
        };
        let extra = self
            .session
            .request(RequestPurpose::GetChatInviteLinks, Some(chat_id));
        self.session
            .groups
            .invite_links
            .insert(chat_id.0, InviteLinkFetch::Loading(extra));
        if let Err(err) = self.sender.send_json(&get_chat_invite_links(
            extra, chat_id.0, creator, false, 0, "", 100,
        )) {
            self.session.requests.take(extra);
            self.session.groups.invite_links.insert(
                chat_id.0,
                InviteLinkFetch::Failed(send_failed_line("Could not load invite links")),
            );
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Phase D3a: explicit refresh of `getChatInviteLinks` — re-sends under
    /// a new request id (the plain fetch keeps `Loaded`). A request still
    /// in flight asked before whatever made the person refresh, so its
    /// answer is dropped for this one's, not waited on.
    pub fn refresh_chat_invite_links(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.chat_can_invite_users(chat_id) {
            self.session.groups.invite_links.remove(&chat_id.0);
            return Ok(None);
        }
        self.send_chat_invite_links(chat_id)
    }

    /// Phase D3a: `createChatInviteLink` (TDLib 1.8.67,
    /// `schema/td_api.tl:14097`). Returns `Ok(None)` when the chat cannot
    /// be managed or another create request is already in flight. The new
    /// link arrives as the `chatInviteLink` response.
    pub fn create_chat_invite_link(
        &mut self,
        chat_id: ChatId,
        name: &str,
        expiration_date: i32,
        member_limit: i32,
        creates_join_request: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_invite = self.session.chat_can_invite_users(chat_id);
        if !can_invite {
            return Ok(None);
        }
        if self
            .session
            .requests
            .has_purpose_for_chat(RequestPurpose::CreateChatInviteLink, chat_id)
        {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::CreateChatInviteLink, Some(chat_id));
        if let Err(err) = self.sender.send_json(&create_chat_invite_link(
            extra,
            chat_id.0,
            name,
            expiration_date,
            member_limit,
            creates_join_request,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Phase D3a: `editChatInviteLink` (TDLib 1.8.67,
    /// `schema/td_api.tl:14115`). Returns `Ok(None)` when the chat cannot
    /// be managed or another edit request is already in flight. The
    /// updated link arrives as the `chatInviteLink` response.
    pub fn edit_chat_invite_link(
        &mut self,
        chat_id: ChatId,
        invite_link: &str,
        name: &str,
        expiration_date: i32,
        member_limit: i32,
        creates_join_request: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_invite = self.session.chat_can_invite_users(chat_id);
        if !can_invite {
            return Ok(None);
        }
        if self
            .session
            .requests
            .has_purpose_for_chat(RequestPurpose::EditChatInviteLink, chat_id)
        {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::EditChatInviteLink, Some(chat_id));
        if let Err(err) = self.sender.send_json(&edit_chat_invite_link(
            extra,
            chat_id.0,
            invite_link,
            name,
            expiration_date,
            member_limit,
            creates_join_request,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Phase D3a: `revokeChatInviteLink` (TDLib 1.8.67,
    /// `schema/td_api.tl:14152`). Revocation is the only delete path (no
    /// `deleteChatInviteLink` in 1.8.67). Returns `Ok(None)` when the chat
    /// cannot be managed or another revoke request is already in flight.
    /// The updated list arrives as the `chatInviteLinks` response.
    pub fn revoke_chat_invite_link(
        &mut self,
        chat_id: ChatId,
        invite_link: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_invite = self.session.chat_can_invite_users(chat_id);
        if !can_invite {
            return Ok(None);
        }
        if self
            .session
            .requests
            .has_purpose_for_chat(RequestPurpose::RevokeChatInviteLink, chat_id)
        {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::RevokeChatInviteLink, Some(chat_id));
        if let Err(err) =
            self.sender
                .send_json(&revoke_chat_invite_link(extra, chat_id.0, invite_link))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Phase D3a: `getChatJoinRequests` (TDLib 1.8.67,
    /// `schema/td_api.tl:14174`). Lists pending requests across all invite
    /// links, unfiltered. Idempotent like `fetch_chat_invite_links`.
    /// Returns `Ok(None)` when nothing was sent.
    pub fn fetch_chat_join_requests(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_invite = self.session.chat_can_invite_users(chat_id);
        if !can_invite {
            return Ok(None);
        }
        if matches!(
            self.session.groups.join_requests.get(&chat_id.0),
            Some(JoinRequestFetch::Loading { .. } | JoinRequestFetch::Loaded(_))
        ) {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::GetChatJoinRequests, Some(chat_id));
        // The unfiltered list is what the box waits for now: a search
        // still in flight is superseded, so its answer is not shown as
        // the whole list under an empty field.
        self.session.groups.join_requests.insert(
            chat_id.0,
            JoinRequestFetch::Loading {
                query: String::new(),
                request: extra,
            },
        );
        if let Err(err) = self
            .sender
            .send_json(&get_chat_join_requests(extra, chat_id.0, "", "", 50))
        {
            self.session.requests.take(extra);
            self.session.groups.join_requests.insert(
                chat_id.0,
                JoinRequestFetch::Failed(send_failed_line("Could not load join requests")),
            );
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Phase D3a: explicit refresh of `getChatJoinRequests` — clears the
    /// cached result and re-sends (the plain fetch keeps `Loaded`).
    pub fn refresh_chat_join_requests(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.session.groups.join_requests.remove(&chat_id.0);
        self.fetch_chat_join_requests(chat_id)
    }

    /// Phase D3a: `processChatJoinRequest` (TDLib 1.8.67,
    /// `schema/td_api.tl:14177`). Approves or declines one pending
    /// request. Duplicate submissions for the same user and chat are
    /// suppressed while a request is in flight; the `ok` response drops
    /// the request from the cached list.
    pub fn process_chat_join_request(
        &mut self,
        chat_id: ChatId,
        user_id: i64,
        approve: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_invite = self.session.chat_can_invite_users(chat_id);
        if !can_invite {
            return Ok(None);
        }
        let purpose = RequestPurpose::Groups(GroupsPurpose::ProcessChatJoinRequest { user_id });
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self.sender.send_json(&process_chat_join_request(
            extra, chat_id.0, user_id, approve,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }
}
