//! Applies the answers to the TDLib 1.8.70 community methods.
use crate::state::fetch::Fetch;
use crate::state::*;
use crate::telegram::envelope::{CommunitiesPayload, CommunityAddChatRequests};

/// `addCommunityChat` sent a request to the admins instead of adding.
const REQUEST_CREATED: &str = "COMMUNITY_REQUEST_CREATED";
/// The community already has the most chats (or bots) it can hold.
const PEERS_TOO_MUCH: &str = "COMMUNITY_PEERS_TOO_MUCH";

fn communities_purpose(pending: Option<&PendingRequest>) -> Option<(CommunitiesPurpose, i64)> {
    let pending = pending?;
    let RequestPurpose::Communities(purpose) = pending.purpose else {
        return None;
    };
    Some((purpose, pending.community_id()?))
}

fn community_error(err: &TdError) -> CommunityError {
    if err.server_type.as_deref() == Some(PEERS_TOO_MUCH) {
        CommunityError::PeersTooMuch
    } else {
        CommunityError::Other(error_reason(err))
    }
}

impl Session {
    /// Applies one communities payload; called by
    /// [`Session::apply_payload`]. Only answers to our own asks count.
    pub(crate) fn apply_communities_payload(
        &mut self,
        payload: CommunitiesPayload,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        let asked = pending.map(|p| p.id);
        match payload {
            CommunitiesPayload::Communities { community_ids } => {
                if pending.map(|p| p.purpose)
                    == Some(RequestPurpose::Communities(CommunitiesPurpose::GetJoined))
                {
                    self.communities.joined.answered(asked, community_ids);
                }
            }
            CommunitiesPayload::AddChatRequests(page) => {
                if let Some((CommunitiesPurpose::GetAddChatRequests { first_page }, community_id)) =
                    communities_purpose(pending)
                {
                    self.apply_add_chat_requests_page(community_id, first_page, asked, page);
                }
            }
            CommunitiesPayload::MemberChats(chats) => {
                if let Some((CommunitiesPurpose::GetMemberChats { member }, community_id)) =
                    communities_purpose(pending)
                    && let Some(fetch) = self
                        .communities
                        .member_chats
                        .get_mut(&(community_id, member))
                {
                    fetch.answered(asked, chats);
                }
            }
            CommunitiesPayload::Administrators(admins) => {
                if let Some((CommunitiesPurpose::GetAdministrators, community_id)) =
                    communities_purpose(pending)
                    && let Some(fetch) = self.communities.administrators.get_mut(&community_id)
                {
                    fetch.answered(asked, admins);
                }
            }
            CommunitiesPayload::BannedMembers(page) => {
                if let Some((CommunitiesPurpose::GetBannedMembers { offset }, community_id)) =
                    communities_purpose(pending)
                {
                    self.apply_community_banned_page(community_id, offset, asked, page);
                }
            }
        }
    }

    /// The `users` answer to our `getOwnedBots`; `true` when ours.
    pub(crate) fn apply_community_owned_bots(
        &mut self,
        user_ids: &[i64],
        pending: Option<&PendingRequest>,
    ) -> bool {
        if pending.map(|p| p.purpose)
            != Some(RequestPurpose::Communities(
                CommunitiesPurpose::GetOwnedBots,
            ))
        {
            return false;
        }
        self.communities
            .owned_bots
            .answered(pending.map(|p| p.id), user_ids.to_vec());
        true
    }

    fn apply_add_chat_requests_page(
        &mut self,
        community_id: i64,
        first_page: bool,
        asked: Option<RequestId>,
        page: CommunityAddChatRequests,
    ) {
        let fetch = self
            .communities
            .add_chat_requests
            .entry(community_id)
            .or_default();
        if !asked.is_some_and(|id| fetch.waits_for(id)) {
            return;
        }
        let mut list = fetch.take_data().unwrap_or_default();
        // The marks were for the page that just answered.
        let handled = std::mem::take(&mut list.handled);
        if first_page {
            list = AddChatRequestList::default();
        }
        for request in page.requests {
            if handled.contains(&request.chat_id) {
                continue;
            }
            if !list.requests.iter().any(|r| r.chat_id == request.chat_id) {
                list.requests.push(request);
            }
        }
        list.total_count = page.total_count;
        list.next_offset = (!page.next_offset.is_empty()).then_some(page.next_offset);
        *fetch = Fetch::Ready(list);
    }

    /// `ok` for a community request.
    pub(crate) fn apply_communities_ok(&mut self, pending: Option<&PendingRequest>) {
        let Some((purpose, community_id)) = communities_purpose(pending) else {
            return;
        };
        let outcome = match purpose {
            CommunitiesPurpose::AddChat { chat_id, .. } => {
                self.note_chat_community(chat_id, None, community_id);
                CommunityOutcome::ChatAdded {
                    community_id,
                    chat_id,
                }
            }
            CommunitiesPurpose::RemoveChat { chat_id } => {
                if let Some(info) = self.groups.community_full_infos.get_mut(&community_id) {
                    info.chats.retain(|chat| chat.chat_id != chat_id);
                }
                self.note_chat_community(chat_id, Some(community_id), 0);
                CommunityOutcome::ChatRemoved {
                    community_id,
                    chat_id,
                }
            }
            CommunitiesPurpose::ProcessAddChatRequest { chat_id, approve } => {
                self.drop_add_chat_request(community_id, chat_id);
                CommunityOutcome::RequestProcessed {
                    community_id,
                    chat_id,
                    approve,
                }
            }
            CommunitiesPurpose::ProcessAddChatRequests { approve, count } => {
                self.reset_add_chat_requests(community_id);
                CommunityOutcome::AllRequestsProcessed {
                    community_id,
                    approve,
                    count,
                }
            }
            CommunitiesPurpose::SetNotificationSettings => {
                let sent = pending.and_then(|p| self.communities.notification_sends.remove(&p.id));
                if let Some((_, settings)) = sent
                    && let Some(info) = self.groups.community_full_infos.get_mut(&community_id)
                {
                    info.notification_settings = settings;
                }
                return;
            }
            CommunitiesPurpose::ToggleMemberBanned { member, is_banned } => {
                if !is_banned {
                    self.drop_unbanned_member(community_id, member);
                    return;
                }
                CommunityOutcome::MemberBanned {
                    community_id,
                    member,
                }
            }
            CommunitiesPurpose::SetAdminRights { user_id, change } => {
                self.outdate_community_administrators(community_id);
                CommunityOutcome::AdminRightsSaved {
                    community_id,
                    user_id,
                    change,
                }
            }
            CommunitiesPurpose::ToggleCollapsed { .. }
            | CommunitiesPurpose::GetJoined
            | CommunitiesPurpose::GetOwnedBots
            | CommunitiesPurpose::GetAddChatRequests { .. }
            | CommunitiesPurpose::GetMemberChats { .. }
            | CommunitiesPurpose::GetAdministrators
            | CommunitiesPurpose::GetBannedMembers { .. } => return,
        };
        self.communities.outcomes.push_back(outcome);
    }

    /// A handled request leaves the list. The pending count in the full
    /// info is TDLib's alone: it reloads the full info before answering
    /// `ok` (`CommunityManager::on_change_community_dialogs`), so the new
    /// count has already come with `updateCommunityFullInfo`.
    fn drop_add_chat_request(&mut self, community_id: i64, chat_id: i64) {
        // A page asked before this request was handled may still list it:
        // marked only while such a page is out, and the mark goes with that
        // page's answer, so a chat that asks again later is not hidden.
        self.communities
            .mark_add_request_handled(community_id, chat_id);
        let Some(list) = self
            .communities
            .add_chat_requests
            .get_mut(&community_id)
            .and_then(Fetch::data_mut)
        else {
            return;
        };
        let before = list.requests.len();
        list.requests.retain(|r| r.chat_id != chat_id);
        if list.requests.len() < before {
            list.total_count = list.total_count.saturating_sub(1).max(0);
        }
    }

    /// Add All or Decline All handled every request. A page asked before
    /// it would bring handled requests back, so the list is replaced by an
    /// answered empty one: the page in flight finds no fetch waiting for
    /// it and is dropped.
    fn reset_add_chat_requests(&mut self, community_id: i64) {
        if let Some(fetch) = self.communities.add_chat_requests.get_mut(&community_id) {
            *fetch = Fetch::Ready(AddChatRequestList::default());
        }
    }

    /// A failed `getCommunityFullInfo`: its fetch fails, and the
    /// background asks wait until the community changes
    /// (`CommunityFullInfos::forget_failure`).
    pub(crate) fn note_community_full_info_failed(
        &mut self,
        err: &TdError,
        pending: Option<&PendingRequest>,
    ) {
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::GetCommunityFullInfo
            && let Some(community_id) = pending.community_id()
        {
            self.groups.community_full_infos.failed(
                community_id,
                Some(pending.id),
                &error_reason(err),
            );
        }
    }

    /// A refused community request.
    pub(crate) fn apply_communities_error(
        &mut self,
        err: &TdError,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        let asked = pending.map(|p| p.id);
        let Some((purpose, community_id)) = communities_purpose(pending) else {
            let fetch = match pending.map(|p| p.purpose) {
                Some(RequestPurpose::Communities(CommunitiesPurpose::GetJoined)) => {
                    &mut self.communities.joined
                }
                Some(RequestPurpose::Communities(CommunitiesPurpose::GetOwnedBots)) => {
                    &mut self.communities.owned_bots
                }
                _ => return,
            };
            fetch.failed(asked, error_reason(err), false);
            return;
        };
        let outcome = match purpose {
            CommunitiesPurpose::AddChat { chat_id, .. } => {
                if err.server_type.as_deref() == Some(REQUEST_CREATED) {
                    CommunityOutcome::AddRequestSent {
                        community_id,
                        chat_id,
                    }
                } else {
                    CommunityOutcome::AddFailed {
                        community_id,
                        chat_id,
                        error: community_error(err),
                    }
                }
            }
            CommunitiesPurpose::RemoveChat { chat_id } => CommunityOutcome::RemoveFailed {
                community_id,
                chat_id,
                reason: error_reason(err),
            },
            CommunitiesPurpose::ProcessAddChatRequest { .. }
            | CommunitiesPurpose::ProcessAddChatRequests { .. } => {
                CommunityOutcome::ProcessFailed {
                    community_id,
                    error: community_error(err),
                }
            }
            CommunitiesPurpose::ToggleCollapsed { .. } => CommunityOutcome::CollapseFailed {
                community_id,
                reason: error_reason(err),
            },
            CommunitiesPurpose::SetNotificationSettings => {
                if let Some(pending) = pending {
                    self.communities.notification_sends.remove(&pending.id);
                }
                CommunityOutcome::NotificationsFailed {
                    community_id,
                    reason: error_reason(err),
                }
            }
            CommunitiesPurpose::ToggleMemberBanned { .. } => CommunityOutcome::BanFailed {
                community_id,
                reason: error_reason(err),
            },
            CommunitiesPurpose::GetAddChatRequests { .. } => {
                let fetch = self
                    .communities
                    .add_chat_requests
                    .entry(community_id)
                    .or_default();
                fetch.failed(asked, error_reason(err), false);
                return;
            }
            CommunitiesPurpose::GetMemberChats { member } => {
                if let Some(fetch) = self
                    .communities
                    .member_chats
                    .get_mut(&(community_id, member))
                {
                    fetch.failed(asked, error_reason(err), true);
                }
                return;
            }
            CommunitiesPurpose::GetAdministrators => {
                if let Some(fetch) = self.communities.administrators.get_mut(&community_id) {
                    fetch.failed(asked, error_reason(err), false);
                }
                return;
            }
            CommunitiesPurpose::GetBannedMembers { .. } => {
                if let Some(state) = self.communities.banned_members.get_mut(&community_id) {
                    state.list.failed(asked, error_reason(err), false);
                }
                return;
            }
            CommunitiesPurpose::SetAdminRights { user_id, .. } => {
                CommunityOutcome::AdminRightsFailed {
                    community_id,
                    user_id,
                    reason: error_reason(err),
                }
            }
            CommunitiesPurpose::GetJoined | CommunitiesPurpose::GetOwnedBots => return,
        };
        self.communities.outcomes.push_back(outcome);
    }
}
