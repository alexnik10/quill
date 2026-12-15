use super::*;
use serde_json::Value;

/// Slice (communities backend core): `community` (TDLib 1.8.68,
/// `schema/td_api.tl:2612`):
/// `community id:int53 have_access:Bool name:string photo:chatPhotoInfo date:int32 status:CommunityMemberStatus permissions:communityPermissions = Community;`
/// `photo` keeps its `small` file, the userpic the chat list and the info
/// panel draw (as `chat.photo`). `status` and `permissions` are flattened
/// into the rights the TDLib 1.8.68 management methods check
/// (`setCommunityPermissions`, `deleteCommunity`;
/// docs/decisions/codex-tdlib-1.8.68.md).

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCommunity {
    pub id: i64,
    /// Schema line 2299: when false the community is inaccessible and
    /// "Identifier of the community can't be passed to any method".
    pub have_access: bool,
    pub name: String,
    /// `photo.small`; `None` without a photo.
    pub photo: Option<ParsedFile>,
    pub date: i32,
    /// `status` is `communityMemberStatusCreator` — the only status
    /// `deleteCommunity` accepts ("requires owner privileges").
    pub is_owner: bool,
    /// The owner or an administrator (`communityMemberStatusAdministrator`):
    /// the status `getCommunityAdministrators` requires.
    pub is_administrator: bool,
    /// The owner, or an administrator whose
    /// `communityAdministratorRights.can_promote_members` is set
    /// (`setCommunityMemberAdministratorRights`).
    pub can_promote_members: bool,
    /// The owner, or an administrator whose
    /// `communityAdministratorRights.can_change_info` is set
    /// (`setCommunityName` / `setCommunityPhoto`).
    pub can_change_info: bool,
    /// The owner, or an administrator whose
    /// `communityAdministratorRights.can_ban_members` is set — the right
    /// `setCommunityPermissions` requires.
    pub can_ban_members: bool,
    /// `permissions.can_edit_chat_list` — regular members may change the
    /// chats added to the community.
    pub members_can_edit_chat_list: bool,
    /// The owner, or an administrator whose
    /// `communityAdministratorRights.can_edit_chat_list` is set: adds
    /// chats directly and handles the add-chat requests (TDLib 1.8.70
    /// `addCommunityChat`, `processCommunityAddChatRequest`).
    pub can_edit_chat_list: bool,
    /// TDLib 1.8.70 `are_chats_collapsed`: every chat of the community
    /// shows as one entry in the chat list (tdesktop "Show as One Chat").
    pub are_chats_collapsed: bool,
}

/// Slice (communities backend core): `communityChat` (TDLib 1.8.68,
/// `schema/td_api.tl:2618`):
/// `communityChat chat_id:int53 can_view_history:Bool is_hidden:Bool = CommunityChat;`
/// `is_hidden` is read-only — there is NO schema method to toggle it
/// (concept-level scan; 265/267/268 stay BLOCKED).
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCommunityChat {
    pub chat_id: i64,
    pub can_view_history: bool,
    pub is_hidden: bool,
}

/// Slice (communities backend core): `communityFullInfo` (TDLib 1.8.68,
/// `schema/td_api.tl:2626`; also the direct `getCommunityFullInfo` answer):
/// `communityFullInfo photo:chatPhoto chats:vector<communityChat> administrator_count:int32 banned_count:int32 add_chat_request_count:int32 = CommunityFullInfo;`
/// `photo` (the full `chatPhoto`) is not read: the panel draws
/// `community.photo.small`, the same picture.

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCommunityFullInfo {
    pub chats: Vec<ParsedCommunityChat>,
    pub administrator_count: i32,
    pub banned_count: i32,
    pub add_chat_request_count: i32,
    /// TDLib 1.8.70: the community's own notification settings; its
    /// chats fall back to them before the scope defaults.
    pub notification_settings: ChatNotificationSettings,
}

pub(crate) fn parse_community(value: &Value) -> Option<ParsedCommunity> {
    if value.get("@type").and_then(Value::as_str) != Some("community") {
        return None;
    }
    let status = value.get("status");
    let status_type = status
        .and_then(|s| s.get("@type"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let is_owner = status_type == "communityMemberStatusCreator";
    let is_administrator = is_owner || status_type == "communityMemberStatusAdministrator";
    let admin_right = |right: &str| {
        status_type == "communityMemberStatusAdministrator"
            && status
                .and_then(|s| s.get("rights"))
                .and_then(|r| r.get(right))
                .and_then(Value::as_bool)
                .unwrap_or(false)
    };
    Some(ParsedCommunity {
        id: int53(value.get("id")).ok()?,
        have_access: value
            .get("have_access")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        name: value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        photo: parse_chat_photo_small(value.get("photo")),
        date: int53(value.get("date")).ok().unwrap_or(0).sat_i32(),
        is_owner,
        is_administrator,
        can_promote_members: is_owner || admin_right("can_promote_members"),
        can_change_info: is_owner || admin_right("can_change_info"),
        can_ban_members: is_owner || admin_right("can_ban_members"),
        members_can_edit_chat_list: value
            .get("permissions")
            .and_then(|p| p.get("can_edit_chat_list"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        can_edit_chat_list: is_owner || admin_right("can_edit_chat_list"),
        are_chats_collapsed: value
            .get("are_chats_collapsed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

pub(crate) fn parse_community_chat(value: &Value) -> Option<ParsedCommunityChat> {
    if value.get("@type").and_then(Value::as_str) != Some("communityChat") {
        return None;
    }
    Some(ParsedCommunityChat {
        chat_id: int53(value.get("chat_id")).ok()?,
        can_view_history: value
            .get("can_view_history")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        is_hidden: value
            .get("is_hidden")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

pub(crate) fn parse_community_full_info(value: &Value) -> Option<ParsedCommunityFullInfo> {
    if value.get("@type").and_then(Value::as_str) != Some("communityFullInfo") {
        return None;
    }
    Some(ParsedCommunityFullInfo {
        chats: value
            .get("chats")
            .and_then(Value::as_array)
            .map(|chats| chats.iter().filter_map(parse_community_chat).collect())
            .unwrap_or_default(),
        administrator_count: int53(value.get("administrator_count"))
            .ok()
            .unwrap_or(0)
            .sat_i32(),
        banned_count: int53(value.get("banned_count")).ok().unwrap_or(0).sat_i32(),
        add_chat_request_count: int53(value.get("add_chat_request_count"))
            .ok()
            .unwrap_or(0)
            .sat_i32(),
        notification_settings: parse_chat_notification_settings(value.get("notification_settings")),
    })
}

/// TDLib 1.8.70 `communityAddChatRequest chat_id:int53 is_hidden:Bool
/// sender_user_id:int53 date:int32`: a chat someone suggested for the
/// community, waiting for an administrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunityAddChatRequest {
    pub chat_id: i64,
    /// The chat will be visible only to community administrators.
    pub is_hidden: bool,
    pub sender_user_id: i64,
    pub date: i32,
}

/// TDLib 1.8.70 `communityAddChatRequests total_count:int32
/// requests:vector<communityAddChatRequest> next_offset:string`; an
/// empty `next_offset` ends the list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommunityAddChatRequests {
    pub total_count: i32,
    pub requests: Vec<CommunityAddChatRequest>,
    pub next_offset: String,
}

/// TDLib 1.8.70 `communityMemberChats owned_chat_ids:vector<int53>
/// joined_chat_ids:vector<int53>`: the chats of a community a member owns
/// (they leave the community when the member is banned) and joined.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommunityMemberChats {
    pub owned_chat_ids: Vec<i64>,
    pub joined_chat_ids: Vec<i64>,
}

fn int53_list(value: Option<&Value>) -> Vec<i64> {
    value
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(|id| int53(Some(id)).ok()).collect())
        .unwrap_or_default()
}

/// `communities community_ids:vector<int53>` (`getJoinedCommunities`).
pub(crate) fn parse_community_ids(value: &Value) -> Vec<i64> {
    int53_list(value.get("community_ids"))
}

pub(crate) fn parse_community_add_chat_requests(value: &Value) -> CommunityAddChatRequests {
    CommunityAddChatRequests {
        total_count: int53(value.get("total_count")).unwrap_or(0).sat_i32(),
        requests: value
            .get("requests")
            .and_then(Value::as_array)
            .map(|requests| {
                requests
                    .iter()
                    .filter_map(|request| {
                        Some(CommunityAddChatRequest {
                            chat_id: int53(request.get("chat_id")).ok()?,
                            is_hidden: request
                                .get("is_hidden")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            sender_user_id: int53_or_zero(request.get("sender_user_id")),
                            date: int53_or_zero(request.get("date")).sat_i32(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        next_offset: value
            .get("next_offset")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    }
}

pub(crate) fn parse_community_member_chats(value: &Value) -> CommunityMemberChats {
    CommunityMemberChats {
        owned_chat_ids: int53_list(value.get("owned_chat_ids")),
        joined_chat_ids: int53_list(value.get("joined_chat_ids")),
    }
}

/// TDLib 1.8.72 `communityAdministratorRights`, without
/// `can_manage_community`: that one is "implied by any other privilege",
/// so it is sent as [`CommunityAdminRights::any`] and never edited on its
/// own (tdesktop's community rights box lists these four).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct CommunityAdminRights {
    pub can_change_info: bool,
    pub can_edit_chat_list: bool,
    pub can_promote_members: bool,
    pub can_ban_members: bool,
}

impl CommunityAdminRights {
    /// Every right: what the owner holds.
    pub const ALL: Self = Self {
        can_change_info: true,
        can_edit_chat_list: true,
        can_promote_members: true,
        can_ban_members: true,
    };

    /// Any right is held: the user is an administrator.
    pub fn any(self) -> bool {
        self.can_change_info
            || self.can_edit_chat_list
            || self.can_promote_members
            || self.can_ban_members
    }

    /// Only the rights `limit` also holds.
    pub fn within(self, limit: Self) -> Self {
        Self {
            can_change_info: self.can_change_info && limit.can_change_info,
            can_edit_chat_list: self.can_edit_chat_list && limit.can_edit_chat_list,
            can_promote_members: self.can_promote_members && limit.can_promote_members,
            can_ban_members: self.can_ban_members && limit.can_ban_members,
        }
    }
}

/// TDLib 1.8.72 `communityAdministrator user_id:int53
/// status:CommunityMemberStatus`; the status is the creator or an
/// administrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCommunityAdmin {
    pub user_id: i64,
    /// `communityMemberStatusCreator`: holds every right, can't be edited.
    pub is_creator: bool,
    /// `communityMemberStatusAdministrator.can_be_edited`: the current
    /// user may change this administrator's rights.
    pub can_be_edited: bool,
    pub rights: CommunityAdminRights,
}

/// TDLib 1.8.72 `communityBannedMember member_id:MessageSender
/// banned_by_user_id:int53 ban_date:int32`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCommunityBannedMember {
    pub member: MessageSender,
    pub banned_by_user_id: i64,
    pub ban_date: i32,
}

/// TDLib 1.8.72 `communityBannedMembers total_count:int32
/// members:vector<communityBannedMember>`: one page of
/// `getCommunityBannedMembers`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedCommunityBannedMembers {
    /// "Approximate total number of banned members found".
    pub total_count: i32,
    pub members: Vec<ParsedCommunityBannedMember>,
}

fn parse_admin_rights(value: Option<&Value>) -> CommunityAdminRights {
    let right = |name: &str| {
        value
            .and_then(|rights| rights.get(name))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    CommunityAdminRights {
        can_change_info: right("can_change_info"),
        can_edit_chat_list: right("can_edit_chat_list"),
        can_promote_members: right("can_promote_members"),
        can_ban_members: right("can_ban_members"),
    }
}

fn parse_community_admin(value: &Value) -> Option<ParsedCommunityAdmin> {
    let status = value.get("status")?;
    let (is_creator, can_be_edited, rights) = match status.get("@type").and_then(Value::as_str)? {
        "communityMemberStatusCreator" => (true, false, CommunityAdminRights::ALL),
        "communityMemberStatusAdministrator" => (
            false,
            status
                .get("can_be_edited")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            parse_admin_rights(status.get("rights")),
        ),
        _ => return None,
    };
    Some(ParsedCommunityAdmin {
        user_id: int53(value.get("user_id")).ok()?,
        is_creator,
        can_be_edited,
        rights,
    })
}

/// `communityAdministrators administrators:vector<communityAdministrator>`.
pub(crate) fn parse_community_administrators(value: &Value) -> Vec<ParsedCommunityAdmin> {
    value
        .get("administrators")
        .and_then(Value::as_array)
        .map(|admins| admins.iter().filter_map(parse_community_admin).collect())
        .unwrap_or_default()
}

pub(crate) fn parse_community_banned_members(value: &Value) -> ParsedCommunityBannedMembers {
    ParsedCommunityBannedMembers {
        total_count: int53_or_zero(value.get("total_count")).sat_i32(),
        members: value
            .get("members")
            .and_then(Value::as_array)
            .map(|members| {
                members
                    .iter()
                    .filter_map(|member| {
                        Some(ParsedCommunityBannedMember {
                            member: parse_message_sender(member.get("member_id")).ok()?,
                            banned_by_user_id: int53_or_zero(member.get("banned_by_user_id")),
                            ban_date: int53_or_zero(member.get("ban_date")).sat_i32(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}
