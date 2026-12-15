//! Request purposes for the TDLib 1.8.70 community methods.

/// A member of a community, as `toggleCommunityMemberIsBanned` and
/// `getCommunityMemberChats` take it (`MessageSender`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommunityMember {
    User(i64),
    Chat(i64),
}

/// In-flight requests for communities; wrapped as
/// [`RequestPurpose::Communities`]. The community rides on
/// `PendingRequest::community_id`; the fields say what was asked, so the
/// answer lands on that ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommunitiesPurpose {
    /// `getJoinedCommunities`; answers `communities`.
    GetJoined,
    /// `getOwnedBots`; answers `users`.
    GetOwnedBots,
    /// `addCommunityChat`. `ok` added the chat; the error
    /// `COMMUNITY_REQUEST_CREATED` means a request went to the admins.
    AddChat { chat_id: i64, is_hidden: bool },
    /// `removeCommunityChat`; answers `ok`.
    RemoveChat { chat_id: i64 },
    /// `getCommunityAddChatRequests`; `first_page` replaces the list,
    /// a later page extends it.
    GetAddChatRequests { first_page: bool },
    /// `processCommunityAddChatRequest`; answers `ok`.
    ProcessAddChatRequest { chat_id: i64, approve: bool },
    /// `processCommunityAddChatRequests`; `count` is the number of
    /// requests the confirmation named.
    ProcessAddChatRequests { approve: bool, count: i32 },
    /// `toggleCommunityAreChatsCollapsed`; answers `ok`, the new flag
    /// arrives with `updateCommunity`.
    ToggleCollapsed { collapsed: bool },
    /// `setCommunityNotificationSettings`; the sent settings wait in
    /// `CommunitiesState::notification_sends` under the request id.
    SetNotificationSettings,
    /// `getCommunityMemberChats`; answers `communityMemberChats`.
    GetMemberChats { member: CommunityMember },
    /// `toggleCommunityMemberIsBanned`; answers `ok`.
    ToggleMemberBanned {
        member: CommunityMember,
        is_banned: bool,
    },
    /// `getCommunityAdministrators`; answers `communityAdministrators`.
    GetAdministrators,
    /// One page of `getCommunityBannedMembers` from `offset`; the first
    /// (`offset == 0`) replaces the list. The search the page is for
    /// stays with the list (`CommunityBannedState::query`): only the
    /// request the list waits for may answer.
    GetBannedMembers { offset: i32 },
    /// `setCommunityMemberAdministratorRights` for `user_id`; answers
    /// `ok`, and the administrators are asked again.
    SetAdminRights {
        user_id: i64,
        change: AdminRightsChange,
    },
}

/// What a `setCommunityMemberAdministratorRights` does to its user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdminRightsChange {
    /// A user who was not an administrator gets rights.
    Promote,
    /// An administrator's rights change.
    Edit,
    /// An administrator loses every right.
    Dismiss,
}

impl From<crate::telegram::envelope::MessageSender> for CommunityMember {
    fn from(sender: crate::telegram::envelope::MessageSender) -> Self {
        match sender {
            crate::telegram::envelope::MessageSender::User { user_id } => Self::User(user_id),
            crate::telegram::envelope::MessageSender::Chat { chat_id } => Self::Chat(chat_id),
        }
    }
}
