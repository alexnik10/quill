//! The administrators and banned members of a community (TDLib 1.8.72
//! `getCommunityAdministrators`, `getCommunityBannedMembers`,
//! `setCommunityMemberAdministratorRights`).
use crate::state::fetch::Fetch;
use crate::state::*;
use crate::telegram::envelope::{
    ParsedCommunityAdmin, ParsedCommunityBannedMember, ParsedCommunityBannedMembers,
};
use std::collections::HashSet;

/// The loaded pages of a community's banned members for one search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BannedMemberList {
    pub members: Vec<ParsedCommunityBannedMember>,
    /// TDLib's approximate total for the search; an empty page ends the
    /// list at what is loaded.
    pub total_count: i32,
}

impl BannedMemberList {
    /// The offset of the next page: the members loaded so far.
    pub fn next_offset(&self) -> i32 {
        i32::try_from(self.members.len()).unwrap_or(i32::MAX)
    }

    /// Fewer members are loaded than the total.
    pub fn has_more(&self) -> bool {
        self.next_offset() < self.total_count
    }
}

/// A community's banned members: the search they were asked for and its
/// pages. Another search replaces the whole value, so a page asked for the
/// old search finds no fetch waiting for it and is dropped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommunityBannedState {
    pub query: String,
    pub list: Fetch<BannedMemberList>,
    /// Members unbanned while a page of this list was out: that page may
    /// still list them and must not bring them back. Cleared when the next
    /// page is asked or this one answers.
    unbanned: HashSet<CommunityMember>,
}

impl CommunitiesState {
    pub fn administrators(&self, community_id: i64) -> &Fetch<Vec<ParsedCommunityAdmin>> {
        const IDLE: &Fetch<Vec<ParsedCommunityAdmin>> = &Fetch::Idle;
        self.administrators.get(&community_id).unwrap_or(IDLE)
    }

    pub fn banned_members(&self, community_id: i64) -> Option<&CommunityBannedState> {
        self.banned_members.get(&community_id)
    }

    /// A page of the banned members for `query` goes out as `request`.
    /// Another search starts a new list.
    pub(crate) fn begin_banned_page(&mut self, community_id: i64, query: &str, request: RequestId) {
        let state = self.banned_members.entry(community_id).or_default();
        if state.query != query {
            *state = CommunityBannedState {
                query: query.to_owned(),
                ..CommunityBannedState::default()
            };
        }
        state.unbanned.clear();
        state.list.begin_with(request);
    }
}

impl Session {
    pub(super) fn apply_community_banned_page(
        &mut self,
        community_id: i64,
        offset: i32,
        asked: Option<RequestId>,
        page: ParsedCommunityBannedMembers,
    ) {
        let Some(state) = self.communities.banned_members.get_mut(&community_id) else {
            return;
        };
        if !asked.is_some_and(|id| state.list.waits_for(id)) {
            return;
        }
        let unbanned = std::mem::take(&mut state.unbanned);
        let mut list = state.list.take_data().unwrap_or_default();
        if offset == 0 {
            list = BannedMemberList::default();
        }
        let ended = page.members.is_empty();
        for member in page.members {
            if unbanned.contains(&CommunityMember::from(member.member)) {
                continue;
            }
            if !list.members.iter().any(|m| m.member == member.member) {
                list.members.push(member);
            }
        }
        list.total_count = if ended {
            list.next_offset()
        } else {
            page.total_count
        };
        state.list = Fetch::Ready(list);
    }

    /// An unban answered `ok`: the member leaves the community's list.
    pub(super) fn drop_unbanned_member(&mut self, community_id: i64, member: CommunityMember) {
        let Some(state) = self.communities.banned_members.get_mut(&community_id) else {
            return;
        };
        if state.list.is_loading() {
            state.unbanned.insert(member);
        }
        let Some(list) = state.list.data_mut() else {
            return;
        };
        let before = list.members.len();
        list.members
            .retain(|m| CommunityMember::from(m.member) != member);
        if list.members.len() < before {
            list.total_count = list.total_count.saturating_sub(1).max(0);
        }
    }

    /// A rights change answered `ok`: the administrators are out of date
    /// and are asked again (what is held stays shown meanwhile).
    pub(super) fn outdate_community_administrators(&mut self, community_id: i64) {
        if let Some(fetch) = self.communities.administrators.get_mut(&community_id) {
            fetch.outdate();
        }
    }
}
