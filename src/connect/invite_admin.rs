//! Connect driver: join-request search/paging/bulk, invite-link members,
//! counts, revoked-link deletion and Stars subscription links (batch B8).
use super::*;
use crate::ids::{ChatId, RequestId};
use crate::state::GroupsPurpose;
use crate::state::send_failed_line;
use crate::state::{
    INVITE_ADMIN_PAGE_SIZE, InviteLinkCountsFetch, InviteLinkFetch, InviteLinkMembersState,
    JoinRequestFetch, PageStage, RequestPurpose,
};
use crate::telegram::requests::{
    create_chat_subscription_invite_link, delete_all_revoked_chat_invite_links,
    delete_revoked_chat_invite_link, edit_chat_subscription_invite_link,
    get_chat_invite_link_counts, get_chat_invite_link_members, get_chat_invite_links,
    get_chat_join_requests_page, process_chat_join_requests,
};

impl<S: JsonSender> ConnectDriver<S> {
    fn invite_admin_ready(&self, chat_id: ChatId) -> Result<bool, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        Ok(self.session.chat_can_invite_users(chat_id))
    }

    /// Send `payload` for an already-registered request, unregistering it
    /// when the send fails.
    fn send_invite_admin(
        &mut self,
        extra: RequestId,
        payload: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if let Err(err) = self.sender.send_json(payload) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// `getChatJoinRequests` with a search `query` (empty = all); replaces
    /// the cached list. A newer search supersedes any in flight.
    pub fn search_chat_join_requests(
        &mut self,
        chat_id: ChatId,
        query: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)? {
            return Ok(None);
        }
        let query = query.trim().to_owned();
        let extra = self
            .session
            .request(RequestPurpose::GetChatJoinRequests, Some(chat_id));
        let previous = self.session.groups.join_requests.get(&chat_id.0).cloned();
        self.session.groups.join_requests.insert(
            chat_id.0,
            JoinRequestFetch::Loading {
                query: query.clone(),
                request: extra,
            },
        );
        let payload =
            get_chat_join_requests_page(extra, chat_id.0, "", &query, None, INVITE_ADMIN_PAGE_SIZE);
        let sent = self.send_invite_admin(extra, &payload);
        if sent.is_err() {
            // A search that never left keeps the list it was going to
            // replace, with its own query.
            let groups = &mut self.session.groups;
            match previous {
                Some(fetch) => {
                    groups.join_requests.insert(chat_id.0, fetch);
                }
                None => {
                    groups.join_requests.remove(&chat_id.0);
                }
            }
        }
        sent
    }

    /// Ask for the join-request list: `query` empty and `refresh` set re-sends
    /// the whole list, anything else searches. A request that cannot go out
    /// (not connected, no right to invite, a refused send) leaves the list
    /// `Failed`, which the box draws with Retry; `None` never means "being
    /// asked".
    pub fn ask_join_requests(&mut self, chat_id: ChatId, query: &str, refresh: bool) {
        let sent = if query.is_empty() && refresh {
            self.refresh_chat_join_requests(chat_id)
        } else {
            self.search_chat_join_requests(chat_id, query)
        };
        let settled = matches!(
            self.session.groups.join_requests.get(&chat_id.0),
            Some(JoinRequestFetch::Loading { .. } | JoinRequestFetch::Loaded(_))
        );
        if !settled && !matches!(sent, Ok(Some(_))) {
            self.session.groups.join_requests.insert(
                chat_id.0,
                JoinRequestFetch::Failed(
                    crate::lang::tr(crate::lang::keys::Q_CHAT_COULD_NOT_LOAD_JOIN_REQUESTS)
                        .to_string(),
                ),
            );
        }
    }

    /// Retry a failed list: drops the failed value and asks again, so the
    /// box never resets the stage from outside its own transitions.
    pub fn retry_join_requests(&mut self, chat_id: ChatId, query: &str) {
        self.session.groups.join_requests.remove(&chat_id.0);
        self.ask_join_requests(chat_id, query, true);
    }

    /// Next page of the (possibly searched) join-request list, appended.
    pub fn load_more_chat_join_requests(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)? {
            return Ok(None);
        }
        let Some(JoinRequestFetch::Loaded(list)) =
            self.session.groups.join_requests.get(&chat_id.0)
        else {
            return Ok(None);
        };
        if list.more.is_some() {
            return Ok(None);
        }
        let Some(last) = list.requests.last() else {
            return Ok(None);
        };
        if list.requests.len() as i32 >= list.total_count {
            return Ok(None);
        }
        let offset = (last.user_id, last.date);
        let query = list.query.clone();
        let extra = self
            .session
            .request(RequestPurpose::GetMoreChatJoinRequests, Some(chat_id));
        if let Some(JoinRequestFetch::Loaded(list)) =
            self.session.groups.join_requests.get_mut(&chat_id.0)
        {
            list.more = Some(extra);
        }
        let payload = get_chat_join_requests_page(
            extra,
            chat_id.0,
            "",
            &query,
            Some(offset),
            INVITE_ADMIN_PAGE_SIZE,
        );
        let sent = self.send_invite_admin(extra, &payload);
        if sent.is_err()
            && let Some(fetch) = self.session.groups.join_requests.get_mut(&chat_id.0)
        {
            fetch.forget_page_in_flight();
        }
        sent
    }

    /// `processChatJoinRequests`: approve or dismiss every pending request.
    pub fn process_all_chat_join_requests(
        &mut self,
        chat_id: ChatId,
        approve: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)? {
            return Ok(None);
        }
        let purpose = RequestPurpose::Groups(GroupsPurpose::ProcessAllChatJoinRequests { approve });
        // One bulk action at a time, whichever direction.
        if [true, false].into_iter().any(|other| {
            self.session.requests.has_purpose_for_chat(
                RequestPurpose::Groups(GroupsPurpose::ProcessAllChatJoinRequests {
                    approve: other,
                }),
                chat_id,
            )
        }) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        let payload = process_chat_join_requests(extra, chat_id.0, "", approve);
        self.send_invite_admin(extra, &payload)
    }

    /// `getChatInviteLinks` with `is_revoked = true` for the viewer's own
    /// links. Idempotent like the active-list fetch.
    pub fn fetch_revoked_chat_invite_links(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)? {
            return Ok(None);
        }
        if matches!(
            self.session.groups.revoked_invite_links.get(&chat_id.0),
            Some(InviteLinkFetch::Loading(_) | InviteLinkFetch::Loaded(_))
        ) {
            return Ok(None);
        }
        // The creator is the viewer: until getMe has answered there is no
        // id to ask with (0 would ask for nobody's links).
        let Some(creator) = self.session.my_user_id else {
            self.session
                .groups
                .revoked_invite_links
                .insert(chat_id.0, InviteLinkFetch::NeedsOwnId);
            return Ok(None);
        };
        let extra = self
            .session
            .request(RequestPurpose::GetRevokedChatInviteLinks, Some(chat_id));
        self.session
            .groups
            .revoked_invite_links
            .insert(chat_id.0, InviteLinkFetch::Loading(extra));
        let payload = get_chat_invite_links(extra, chat_id.0, creator, true, 0, "", 100);
        let sent = self.send_invite_admin(extra, &payload);
        if sent.is_err() {
            self.session.groups.revoked_invite_links.insert(
                chat_id.0,
                InviteLinkFetch::Failed(send_failed_line("Could not load revoked links")),
            );
        }
        sent
    }

    /// `getChatInviteLinkCounts`: owner only (TDLib rejects admins).
    pub fn fetch_chat_invite_link_counts(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)? || !self.session.chat_is_owner(chat_id) {
            return Ok(None);
        }
        if matches!(
            self.session.groups.invite_link_counts.get(&chat_id.0),
            Some(InviteLinkCountsFetch::Loading(_) | InviteLinkCountsFetch::Loaded(_))
        ) {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::GetChatInviteLinkCounts, Some(chat_id));
        self.session
            .groups
            .invite_link_counts
            .insert(chat_id.0, InviteLinkCountsFetch::Loading(extra));
        let sent = self.send_invite_admin(extra, &get_chat_invite_link_counts(extra, chat_id.0));
        if sent.is_err() {
            self.session.groups.invite_link_counts.insert(
                chat_id.0,
                InviteLinkCountsFetch::Failed(crate::state::send_failed_line(
                    "Could not load invite links",
                )),
            );
        }
        sent
    }

    /// Open one link's member list: resets the cached state and loads the
    /// first page of `getChatInviteLinkMembers`.
    pub fn open_chat_invite_link_members(
        &mut self,
        chat_id: ChatId,
        invite_link: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)? {
            return Ok(None);
        }
        self.request_invite_link_members(chat_id, invite_link, false, None)
    }

    /// Next page of the open link's members, appended.
    pub fn load_more_chat_invite_link_members(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)? {
            return Ok(None);
        }
        let Some(state) = self.session.groups.invite_pages.members(chat_id.0) else {
            return Ok(None);
        };
        if state.loading() || state.members.len() as i32 >= state.total_count {
            return Ok(None);
        }
        let Some(last) = state.members.last() else {
            return Ok(None);
        };
        let offset = (last.user_id, last.joined_chat_date);
        let link = state.invite_link.clone();
        self.request_invite_link_members(chat_id, &link, true, Some(offset))
    }

    fn request_invite_link_members(
        &mut self,
        chat_id: ChatId,
        invite_link: &str,
        append: bool,
        offset: Option<(i64, i32)>,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let extra = self.session.request(
            RequestPurpose::Groups(GroupsPurpose::GetChatInviteLinkMembers { append }),
            Some(chat_id),
        );
        let fresh = InviteLinkMembersState {
            invite_link: invite_link.to_owned(),
            total_count: 0,
            members: Vec::new(),
            stage: PageStage::Loading(extra),
        };
        match self.session.groups.invite_pages.members_mut(chat_id.0) {
            Some(state) if append => state.stage = PageStage::Loading(extra),
            _ => {
                self.session
                    .groups
                    .invite_pages
                    .set_members(chat_id.0, fresh);
            }
        }
        let payload = get_chat_invite_link_members(
            extra,
            chat_id.0,
            invite_link,
            false,
            offset,
            INVITE_ADMIN_PAGE_SIZE,
        );
        let sent = self.send_invite_admin(extra, &payload);
        if sent.is_err() {
            // The members already loaded stay when only the next page did
            // not leave; a first page has nothing to keep.
            match self.session.groups.invite_pages.members_mut(chat_id.0) {
                Some(state) if append && !state.members.is_empty() => {
                    state.stage = PageStage::Failed(
                        crate::lang::tr(
                            crate::lang::keys::Q_INVITE_LINK_COULD_NOT_LOAD_MORE_MEMBERS,
                        )
                        .into(),
                    );
                }
                _ => self.session.groups.invite_pages.close_members(chat_id.0),
            }
        }
        sent
    }

    /// Drop the open link's member list (details closed).
    pub fn close_chat_invite_link_members(&mut self, chat_id: ChatId) {
        self.session.groups.invite_pages.close_members(chat_id.0);
    }

    /// `deleteRevokedChatInviteLink`; the link leaves the revoked list on
    /// the `ok` answer.
    pub fn delete_revoked_chat_invite_link(
        &mut self,
        chat_id: ChatId,
        invite_link: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)? {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::DeleteRevokedChatInviteLink, Some(chat_id));
        self.session
            .groups
            .revoked_link_deletions
            .insert(extra, (chat_id.0, invite_link.to_owned()));
        let sent = self.send_invite_admin(
            extra,
            &delete_revoked_chat_invite_link(extra, chat_id.0, invite_link),
        );
        if sent.is_err() {
            self.session.groups.revoked_link_deletions.remove(&extra);
        }
        sent
    }

    /// `deleteAllRevokedChatInviteLinks` for the viewer's own links.
    pub fn delete_all_revoked_chat_invite_links(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)? {
            return Ok(None);
        }
        let purpose = RequestPurpose::DeleteAllRevokedChatInviteLinks;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let Some(creator) = self.session.my_user_id else {
            return Ok(None);
        };
        let extra = self.session.request(purpose, Some(chat_id));
        self.send_invite_admin(
            extra,
            &delete_all_revoked_chat_invite_links(extra, chat_id.0, creator),
        )
    }

    /// Whether the chat is a channel the viewer may create Stars
    /// subscription links in (`createChatSubscriptionInviteLink` is for
    /// channels only).
    pub fn chat_supports_subscription_links(&self, chat_id: ChatId) -> bool {
        self.session.chat_can_invite_users(chat_id)
            && self
                .session
                .chats
                .get(&chat_id.0)
                .is_some_and(|chat| chat.kind.is_channel())
    }

    /// `createChatSubscriptionInviteLink`: 30-day period, `star_count`
    /// Stars. The new link arrives as the `chatInviteLink` answer.
    pub fn create_chat_subscription_invite_link(
        &mut self,
        chat_id: ChatId,
        name: &str,
        star_count: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)?
            || !self.chat_supports_subscription_links(chat_id)
            || star_count <= 0
        {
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
        let payload = create_chat_subscription_invite_link(extra, chat_id.0, name, star_count);
        self.send_invite_admin(extra, &payload)
    }

    /// `editChatSubscriptionInviteLink`: only the name changes.
    pub fn edit_chat_subscription_invite_link(
        &mut self,
        chat_id: ChatId,
        invite_link: &str,
        name: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.invite_admin_ready(chat_id)? {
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
        let payload = edit_chat_subscription_invite_link(extra, chat_id.0, invite_link, name);
        self.send_invite_admin(extra, &payload)
    }
}
