//! group/channel management: create dialogs, info edit, admin helpers, group confirm.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::message_text::looks_like_emoji;
use super::shell::{DialogKind, QuillShell};
use super::*;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, RequestId};
use quill::lang::{keys, tr, trn_with};
use quill::state::GroupsPurpose;
use quill::state::{MemberListFilter, RequestPurpose, Session};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::{ChannelMemberStatus, ChatAdminRights, ChatKind, ChatPermissions};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
/// Phase D3b: human labels for the 18 `chatAdministratorRights` fields
/// (TDLib 1.8.67, `schema/td_api.tl:1092`), in schema field order. The
/// checkbox dialogs index this array together with
/// [`admin_right_get`]/[`admin_right_set`].
pub const ADMIN_RIGHT_LABELS: [quill::lang::Key; 18] = [
    keys::Q_PEOPLE_MANAGE_CHAT,
    keys::Q_PEOPLE_CHANGE_INFO,
    keys::RIGHTS_CHANNEL_POST,
    keys::Q_PEOPLE_EDIT_MESSAGES,
    keys::RIGHTS_GROUP_DELETE,
    keys::Q_PEOPLE_INVITE_USERS,
    keys::Q_PEOPLE_RESTRICT_MEMBERS,
    keys::RIGHTS_GROUP_PIN,
    keys::RIGHTS_GROUP_TOPICS,
    keys::Q_PEOPLE_PROMOTE_MEMBERS,
    keys::RIGHTS_GROUP_MANAGE_CALLS,
    keys::RIGHTS_CHANNEL_POST_STORIES,
    keys::Q_PEOPLE_EDIT_STORIES,
    keys::Q_PEOPLE_DELETE_STORIES,
    keys::RIGHTS_CHANNEL_MANAGE_DIRECT,
    keys::Q_PEOPLE_MANAGE_TAGS,
    keys::RIGHTS_GROUP_SEND_WELCOME_MESSAGES,
    keys::RIGHTS_GROUP_ANONYMOUS,
];

/// Phase D3b: read one right of a [`ChatAdminRights`] by schema-field
/// index (see [`ADMIN_RIGHT_LABELS`]).
pub fn admin_right_get(rights: &ChatAdminRights, index: usize) -> bool {
    match index {
        0 => rights.can_manage_chat,
        1 => rights.can_change_info,
        2 => rights.can_post_messages,
        3 => rights.can_edit_messages,
        4 => rights.can_delete_messages,
        5 => rights.can_invite_users,
        6 => rights.can_restrict_members,
        7 => rights.can_pin_messages,
        8 => rights.can_manage_topics,
        9 => rights.can_promote_members,
        10 => rights.can_manage_video_chats,
        11 => rights.can_post_stories,
        12 => rights.can_edit_stories,
        13 => rights.can_delete_stories,
        14 => rights.can_manage_direct_messages,
        15 => rights.can_manage_tags,
        16 => rights.can_send_welcome_messages,
        17 => rights.is_anonymous,
        _ => false,
    }
}

/// Phase D3b: write one right of a [`ChatAdminRights`] by schema-field
/// index (see [`ADMIN_RIGHT_LABELS`]).
pub fn admin_right_set(rights: &mut ChatAdminRights, index: usize, value: bool) {
    match index {
        0 => rights.can_manage_chat = value,
        1 => rights.can_change_info = value,
        2 => rights.can_post_messages = value,
        3 => rights.can_edit_messages = value,
        4 => rights.can_delete_messages = value,
        5 => rights.can_invite_users = value,
        6 => rights.can_restrict_members = value,
        7 => rights.can_pin_messages = value,
        8 => rights.can_manage_topics = value,
        9 => rights.can_promote_members = value,
        10 => rights.can_manage_video_chats = value,
        11 => rights.can_post_stories = value,
        12 => rights.can_edit_stories = value,
        13 => rights.can_delete_stories = value,
        14 => rights.can_manage_direct_messages = value,
        15 => rights.can_manage_tags = value,
        16 => rights.can_send_welcome_messages = value,
        17 => rights.is_anonymous = value,
        _ => {}
    }
}

/// Phase D3b: short human summary of a rights set, e.g. "7 of 18
/// rights". Used on the promote picker's selected member and the
/// edit-rights dialog title.
pub fn admin_rights_summary(rights: &ChatAdminRights) -> String {
    let enabled = (0..ADMIN_RIGHT_LABELS.len())
        .filter(|&i| admin_right_get(rights, i))
        .count();
    trn_with(
        keys::Q_PEOPLE_OF_RIGHTS,
        ADMIN_RIGHT_LABELS.len(),
        &[("enabled", &enabled.to_string())],
    )
}

/// Slice G1: the 16 `chatPermissions` fields (schema 1.8.67, line 1070)
/// with checkbox labels, in schema order.
pub const CHAT_PERMISSION_LABELS: [quill::lang::Key; 16] = [
    keys::Q_PEOPLE_SEND_MESSAGES,
    keys::Q_PEOPLE_SEND_AUDIOS,
    keys::Q_PEOPLE_SEND_DOCUMENTS,
    keys::Q_PEOPLE_SEND_PHOTOS,
    keys::Q_PEOPLE_SEND_VIDEOS,
    keys::Q_PEOPLE_SEND_VIDEO_NOTES,
    keys::Q_PEOPLE_SEND_VOICE_NOTES,
    keys::Q_PEOPLE_SEND_POLLS,
    keys::Q_PEOPLE_SEND_OTHER_STICKERS_GIFS,
    keys::Q_PEOPLE_ADD_LINK_PREVIEWS,
    keys::Q_PEOPLE_REACT_TO_MESSAGES,
    keys::Q_PEOPLE_EDIT_TAG,
    keys::Q_PEOPLE_CHANGE_INFO,
    keys::Q_PEOPLE_INVITE_USERS,
    keys::RIGHTS_GROUP_PIN,
    keys::RIGHTS_GROUP_ADD_TOPICS,
];

/// Slice G1: read one permission of a [`ChatPermissions`] by
/// [`CHAT_PERMISSION_LABELS`] index.
pub fn chat_permission_get(permissions: &ChatPermissions, index: usize) -> bool {
    match index {
        0 => permissions.can_send_basic_messages,
        1 => permissions.can_send_audios,
        2 => permissions.can_send_documents,
        3 => permissions.can_send_photos,
        4 => permissions.can_send_videos,
        5 => permissions.can_send_video_notes,
        6 => permissions.can_send_voice_notes,
        7 => permissions.can_send_polls,
        8 => permissions.can_send_other_messages,
        9 => permissions.can_add_link_previews,
        10 => permissions.can_react_to_messages,
        11 => permissions.can_edit_tag,
        12 => permissions.can_change_info,
        13 => permissions.can_invite_users,
        14 => permissions.can_pin_messages,
        15 => permissions.can_create_topics,
        _ => false,
    }
}

/// Slice G1: write one permission of a [`ChatPermissions`] by
/// [`CHAT_PERMISSION_LABELS`] index.
pub fn chat_permission_set(permissions: &mut ChatPermissions, index: usize, value: bool) {
    match index {
        0 => permissions.can_send_basic_messages = value,
        1 => permissions.can_send_audios = value,
        2 => permissions.can_send_documents = value,
        3 => permissions.can_send_photos = value,
        4 => permissions.can_send_videos = value,
        5 => permissions.can_send_video_notes = value,
        6 => permissions.can_send_voice_notes = value,
        7 => permissions.can_send_polls = value,
        8 => permissions.can_send_other_messages = value,
        9 => permissions.can_add_link_previews = value,
        10 => permissions.can_react_to_messages = value,
        11 => permissions.can_edit_tag = value,
        12 => permissions.can_change_info = value,
        13 => permissions.can_invite_users = value,
        14 => permissions.can_pin_messages = value,
        15 => permissions.can_create_topics = value,
        _ => {}
    }
}

/// `ReadyChannels` fixture: open the demo channel (id 13) and inject broadcast
/// posts through the normal reducer — `sender_id: messageSenderChat`,
/// `is_channel_post: true`, `interaction_info.view_count` — plus the
/// `getMe`/`getChatMember` pair that leaves the viewer as a non-member, so
/// the composer is hidden and the Join footer shows. A later
/// `updateMessageInteractionInfo` proves view counts update live.
pub(super) fn apply_ready_channels(session: &mut Session, sink: &Arc<MemorySink>, seq: &AtomicU64) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    session.open_chat(ChatId(13));
    let me_extra = session.request(RequestPurpose::GetMe, None);
    let member_extra = session.request(RequestPurpose::GetChatMember, Some(ChatId(13)));
    let views = |count: i32| {
        format!(
            r#""interaction_info":{{"@type":"messageInteractionInfo","view_count":{count},"forward_count":7,"reply_info":null,"reactions":null}}"#
        )
    };
    let post = |id: i64, text: &str, view_count: i32| {
        // Phase D2: channel author signatures (`message.author_signature`,
        // schema 1.8.67 line 3165) render below the post.
        let signature = if id == 201 {
            tr(keys::Q_PEOPLE_DEMO_ADMIN)
        } else {
            tr(keys::Q_PEOPLE_NEWS_DESK)
        };
        format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":13,"sender_id":{{"@type":"messageSenderChat","chat_id":13}},"is_outgoing":false,"is_channel_post":true,"author_signature":"{signature}",{},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}}}}"#,
            views(view_count),
        )
    };
    let jsons = [
        format!(
            r#"{{"@type":"user","@extra":"{}","id":777,"first_name":"Demo","last_name":"Viewer","usernames":null,"phone_number":"","status":null,"profile_photo":null,"is_contact":false,"is_mutual_contact":false,"is_close_friend":false,"is_verified":false,"is_premium":false,"is_support":false,"restriction_reason":"","is_scam":false,"is_fake":false,"is_bot":false,"type":{{"@type":"userTypeRegular"}}}}"#,
            me_extra.0,
        ),
        format!(
            r#"{{"@type":"chatMember","@extra":"{}","member_id":{{"@type":"messageSenderUser","user_id":777}},"tag":"","inviter_user_id":0,"joined_chat_date":0,"status":{{"@type":"chatMemberStatusLeft"}}}}"#,
            member_extra.0,
        ),
        post(201, tr(keys::Q_PEOPLE_BROADCAST_ONE_CHANNEL_POST_FROM), 12345),
        post(202, tr(keys::Q_PEOPLE_BROADCAST_TWO_A_SECOND_POST), 987),
        // Live view-count bump on the first post.
        r#"{"@type":"updateMessageInteractionInfo","chat_id":13,"message_id":201,"interaction_info":{"@type":"messageInteractionInfo","view_count":12402,"forward_count":7,"reply_info":null,"reactions":null}}"#
            .to_string(),
    ];
    for json in jsons {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

/// `ReadyChannelsAdmin` fixture (Phase 2.3): like `apply_ready_channels`,
/// but the `getMe`/`getChatMember` pair leaves the viewer as an administrator
/// with `rights.can_post_messages: true` (full `chatAdministratorRights`
/// block per schema 1.8.67), so the composer is visible above the broadcast
/// posts. A later `updateMessageInteractionInfo` proves view counts update
/// live.
pub(super) fn apply_ready_channels_admin(
    session: &mut Session,
    sink: &Arc<MemorySink>,
    seq: &AtomicU64,
) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    session.open_chat(ChatId(13));
    let me_extra = session.request(RequestPurpose::GetMe, None);
    let member_extra = session.request(RequestPurpose::GetChatMember, Some(ChatId(13)));
    let views = |count: i32| {
        format!(
            r#""interaction_info":{{"@type":"messageInteractionInfo","view_count":{count},"forward_count":7,"reply_info":null,"reactions":null}}"#
        )
    };
    let post = |id: i64, text: &str, view_count: i32| {
        // Phase D2: channel author signatures (`message.author_signature`,
        // schema 1.8.67 line 3165) render below the post.
        let signature = if id == 201 {
            tr(keys::Q_PEOPLE_DEMO_ADMIN)
        } else {
            tr(keys::Q_PEOPLE_NEWS_DESK)
        };
        format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":13,"sender_id":{{"@type":"messageSenderChat","chat_id":13}},"is_outgoing":false,"is_channel_post":true,"author_signature":"{signature}",{},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}}}}"#,
            views(view_count),
        )
    };
    // `chatMemberStatusAdministrator can_be_edited:Bool
    // rights:chatAdministratorRights` — full rights block, `can_post_messages`
    // true (TDLib 1.8.67 `chatAdministratorRights` field order).
    let admin_status = r#"{"@type":"chatMemberStatusAdministrator","can_be_edited":true,"rights":{"@type":"chatAdministratorRights","can_manage_chat":true,"can_change_info":true,"can_post_messages":true,"can_edit_messages":true,"can_delete_messages":true,"can_invite_users":true,"can_restrict_members":true,"can_pin_messages":true,"can_manage_topics":true,"can_promote_members":true,"can_manage_video_chats":true,"can_post_stories":false,"can_edit_stories":false,"can_delete_stories":false,"can_manage_direct_messages":true,"can_manage_tags":false,"can_send_welcome_messages":false,"is_anonymous":false}}"#;
    let jsons = [
        format!(
            r#"{{"@type":"user","@extra":"{}","id":777,"first_name":"Demo","last_name":"Viewer","usernames":null,"phone_number":"","status":null,"profile_photo":null,"is_contact":false,"is_mutual_contact":false,"is_close_friend":false,"is_verified":false,"is_premium":false,"is_support":false,"restriction_reason":"","is_scam":false,"is_fake":false,"is_bot":false,"type":{{"@type":"userTypeRegular"}}}}"#,
            me_extra.0,
        ),
        format!(
            r#"{{"@type":"chatMember","@extra":"{}","member_id":{{"@type":"messageSenderUser","user_id":777}},"tag":"","inviter_user_id":0,"joined_chat_date":0,"status":{}}}"#,
            member_extra.0, admin_status,
        ),
        post(201, tr(keys::Q_PEOPLE_BROADCAST_ONE_CHANNEL_POST_FROM), 12345),
        post(202, tr(keys::Q_PEOPLE_BROADCAST_TWO_A_SECOND_POST), 987),
        // Live view-count bump on the first post.
        r#"{"@type":"updateMessageInteractionInfo","chat_id":13,"message_id":201,"interaction_info":{"@type":"messageInteractionInfo","view_count":12402,"forward_count":7,"reply_info":null,"reactions":null}}"#
            .to_string(),
    ];
    for json in jsons {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

/// `ReadyGroupManage` fixture (Slice G1): a demo supergroup ("Demo
/// supergroup", chat id 61, not a channel) with the viewer (777) as an
/// administrator holding `can_restrict_members`, `can_invite_users`,
/// and `can_manage_tags`, plus a loaded `chatMembers` (Recent filter)
/// page: the viewer, an admin with a custom title, a restricted member,
/// and two plain members — all through the real reducer paths, no live
/// Telegram. The caller opens the member dialog on the All tab.
pub(super) fn apply_ready_group_manage(
    session: &mut Session,
    sink: &Arc<MemorySink>,
    seq: &AtomicU64,
) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let chat_id = 61i64;
    let me_extra = session.request(RequestPurpose::GetMe, None);
    let member_extra = session.request(RequestPurpose::GetChatMember, Some(ChatId(chat_id)));
    let members_extra = session.request(
        RequestPurpose::Groups(GroupsPurpose::GetSupergroupMembers {
            filter: MemberListFilter::Recent,
        }),
        Some(ChatId(chat_id)),
    );
    session
        .groups
        .note_member_first((chat_id, MemberListFilter::Recent), members_extra, "");
    // TDLib 1.8.67 `chatAdministratorRights` field order.
    let admin_rights = |manage_tags: bool| {
        format!(
            r#"{{"@type":"chatAdministratorRights","can_manage_chat":true,"can_change_info":true,"can_post_messages":true,"can_edit_messages":true,"can_delete_messages":true,"can_invite_users":true,"can_restrict_members":true,"can_pin_messages":true,"can_manage_topics":false,"can_promote_members":false,"can_manage_video_chats":false,"can_post_stories":false,"can_edit_stories":false,"can_delete_stories":false,"can_manage_direct_messages":false,"can_manage_tags":{manage_tags},"can_send_welcome_messages":false,"is_anonymous":false}}"#
        )
    };
    let user = |id: i64, first: &str, last: &str| {
        format!(
            r#"{{"@type":"updateUser","user":{{"@type":"user","id":{id},"first_name":"{first}","last_name":"{last}","usernames":null,"phone_number":"","status":null,"profile_photo":null,"is_contact":false,"is_mutual_contact":false,"is_close_friend":false,"is_verified":false,"is_premium":false,"is_scam":false,"is_fake":false,"is_bot":false,"type":{{"@type":"userTypeRegular"}}}}}}"#
        )
    };
    let member = |id: i64, tag: &str, status: &str| {
        format!(
            r#"{{"@type":"chatMember","member_id":{{"@type":"messageSenderUser","user_id":{id}}},"tag":"{tag}","inviter_user_id":0,"joined_chat_date":0,"status":{status}}}"#
        )
    };
    let jsons = [
        format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{chat_id},"title":"Demo supergroup","type":{{"@type":"chatTypeSupergroup","supergroup_id":{chat_id},"is_channel":false}},"unread_count":0}}}}"#
        ),
        format!(
            r#"{{"@type":"updateChatPosition","chat_id":{chat_id},"position":{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"80","is_pinned":false}}}}"#
        ),
        // The viewer's own status: administrator with the rights the
        // gates read (`updateSupergroup` derives rights from the status
        // admin block — the `supergroup` object carries no top-level
        // rights fields, schema 1.8.67 line 2746).
        format!(
            r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":{chat_id},"is_forum":false,"status":{{"@type":"chatMemberStatusAdministrator","can_be_edited":true,"rights":{}}}}}}}"#,
            admin_rights(true),
        ),
        user(777, tr(keys::Q_PEOPLE_DEMO), tr(keys::Q_PEOPLE_VIEWER)),
        format!(
            r#"{{"@type":"user","@extra":"{}","id":777,"first_name":"Demo","last_name":"Viewer","usernames":null,"phone_number":"","status":null,"profile_photo":null,"is_contact":false,"is_mutual_contact":false,"is_close_friend":false,"is_verified":false,"is_premium":false,"is_support":false,"restriction_reason":"","is_scam":false,"is_fake":false,"is_bot":false,"type":{{"@type":"userTypeRegular"}}}}"#,
            me_extra.0,
        ),
        format!(
            r#"{{"@type":"chatMember","@extra":"{}","member_id":{{"@type":"messageSenderUser","user_id":777}},"tag":"","inviter_user_id":0,"joined_chat_date":0,"status":{{"@type":"chatMemberStatusAdministrator","can_be_edited":true,"rights":{}}}}}"#,
            member_extra.0,
            admin_rights(true),
        ),
        user(1, tr(keys::Q_PEOPLE_IDAN), tr(keys::Q_PEOPLE_FOUNDER)),
        user(2, tr(keys::Q_PEOPLE_DANA), tr(keys::Q_PEOPLE_LEVI)),
        user(5, tr(keys::Q_PEOPLE_OMAR), tr(keys::Q_PEOPLE_HADDAD)),
        user(6, tr(keys::Q_PEOPLE_MAYA), tr(keys::Q_PEOPLE_SHARON)),
        format!(
            r#"{{"@type":"chatMembers","@extra":"{}","total_count":5,"members":[{},{},{},{},{}]}}"#,
            members_extra.0,
            member(
                777,
                "",
                &format!(
                    r#"{{"@type":"chatMemberStatusAdministrator","can_be_edited":true,"rights":{}}}"#,
                    admin_rights(true)
                ),
            ),
            member(
                1,
                tr(keys::Q_PEOPLE_FOUNDER),
                &format!(
                    r#"{{"@type":"chatMemberStatusAdministrator","can_be_edited":false,"rights":{}}}"#,
                    admin_rights(false)
                ),
            ),
            member(2, "", r#"{"@type":"chatMemberStatusRestricted"}"#),
            member(5, "", r#"{"@type":"chatMemberStatusMember"}"#),
            member(6, "", r#"{"@type":"chatMemberStatusMember"}"#),
        ),
    ];
    for json in jsons {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
    session.open_chat(ChatId(chat_id));
}

impl QuillApp {
    /// Phase D3a: re-request the invite-link list (bypasses the
    /// dedupe cache so the Refresh button always hits the server).
    pub(super) fn refresh_invite_links(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            // The counts are asked on their own, so a Retry after a refused
            // list sends them too.
            let counts = live.driver.fetch_chat_invite_link_counts(chat_id);
            match live.driver.refresh_chat_invite_links(chat_id).and(counts) {
                Ok(_) => {}
                Err(_) => {
                    self.set_note(StatusNote::error(tr(
                        keys::Q_PEOPLE_COULD_NOT_REFRESH_INVITE_LINKS,
                    )));
                }
            }
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_PEOPLE_INVITE_LINKS_NEED_A_LIVE,
            )));
        }
        cx.notify();
    }

    /// Phase D3a: copy an invite-link URL to the clipboard.
    pub(super) fn copy_invite_link(&mut self, invite_link: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(invite_link.to_string()));
        self.set_note(StatusNote::info(tr(keys::Q_PEOPLE_INVITE_LINK_COPIED)));
        cx.notify();
    }

    /// Phase D3a: revoke an invite link (`revokeChatInviteLink`; TDLib
    /// 1.8.67 has no `deleteChatInviteLink`, so revocation is the only
    /// removal path).
    pub(super) fn revoke_invite_link(
        &mut self,
        chat_id: ChatId,
        invite_link: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            match live.driver.revoke_chat_invite_link(chat_id, invite_link) {
                Ok(Some(_)) => {}
                Ok(None) => self.set_note(StatusNote::info(tr(
                    keys::Q_PEOPLE_REQUEST_ALREADY_IN_FLIGHT,
                ))),
                Err(_) => {
                    self.set_note(StatusNote::error(tr(
                        keys::Q_PEOPLE_COULD_NOT_REVOKE_INVITE_LINK,
                    )));
                }
            }
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_PEOPLE_INVITE_LINKS_NEED_A_LIVE,
            )));
        }
        cx.notify();
    }

    /// Phase D3a: re-request the join-request list.
    pub(super) fn refresh_join_requests(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        // A send that cannot go out leaves the list `Failed`, which the
        // section draws with Retry (`ConnectDriver::ask_join_requests`).
        if self.live.is_some() {
            self.ask_join_requests(chat_id, "", true);
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_PEOPLE_JOIN_REQUESTS_NEED_A_LIVE,
            )));
        }
        cx.notify();
    }

    /// Phase D3a: approve (`true`) or decline (`false`) a join request.
    pub(super) fn process_join_request(
        &mut self,
        chat_id: ChatId,
        user_id: i64,
        approve: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            match live
                .driver
                .process_chat_join_request(chat_id, user_id, approve)
            {
                Ok(Some(_)) => {}
                Ok(None) => self.set_note(StatusNote::info(tr(
                    keys::Q_PEOPLE_REQUEST_ALREADY_IN_FLIGHT,
                ))),
                Err(_) => {
                    self.set_note(StatusNote::error(tr(
                        keys::Q_PEOPLE_COULD_NOT_PROCESS_JOIN_REQUEST,
                    )));
                }
            }
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_PEOPLE_JOIN_REQUESTS_NEED_A_LIVE,
            )));
        }
        cx.notify();
    }

    /// Phase D3b: re-request the admin list (bypasses the dedupe cache so
    /// the Refresh button always hits the server). No-ops when the
    /// viewer may not manage admins — the gate is deny-by-default.
    pub(super) fn refresh_administrators(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            match live.driver.refresh_chat_administrators(chat_id) {
                Ok(_) => {}
                Err(_) => {
                    self.set_note(StatusNote::error(tr(
                        keys::Q_PEOPLE_COULD_NOT_REFRESH_ADMINISTRATORS,
                    )));
                }
            }
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_PEOPLE_ADMINISTRATORS_NEED_A_LIVE_CONNECTION,
            )));
        }
        cx.notify();
    }

    /// Slice G2: aggressive anti-spam toggle (info panel → Manage
    /// group). Gated on `supergroupFullInfo.can_toggle_aggressive_anti_spam`.
    pub(super) fn set_anti_spam(&mut self, chat_id: ChatId, enabled: bool, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            match live.driver.toggle_aggressive_anti_spam(chat_id, enabled) {
                Ok(Some(_)) => {
                    self.set_note(StatusNote::silent(tr(keys::Q_PEOPLE_ANTI_SPAM_UPDATED)))
                }
                Ok(None) => self.set_note(StatusNote::info(tr(
                    keys::Q_PEOPLE_THAT_SETTING_ISNT_AVAILABLE_FOR,
                ))),
                Err(_) => self.set_note(StatusNote::error(tr(
                    keys::Q_PEOPLE_COULD_NOT_CHANGE_ANTI_SPAM,
                ))),
            }
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_PEOPLE_ANTI_SPAM_NEEDS_A_LIVE)));
        }
        cx.notify();
    }

    /// Slice G1: supergroup id for a chat, if it is one.
    pub(super) fn chat_supergroup_id(&self, chat_id: ChatId) -> Option<i64> {
        self.session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .and_then(|chat| match chat.kind {
                ChatKind::Supergroup { supergroup_id, .. } => Some(supergroup_id),
                _ => None,
            })
    }

    /// Slice G1: cached join-by-request flag for a supergroup chat.
    pub(super) fn chat_join_by_request(&self, chat_id: ChatId) -> bool {
        self.chat_supergroup_id(chat_id).is_some_and(|id| {
            self.session()
                .is_some_and(|session| session.groups.supergroup(id).join_by_request)
        })
    }

    /// Slice G1: cached broadcast-group flag for a supergroup chat.
    pub(super) fn chat_is_broadcast(&self, chat_id: ChatId) -> bool {
        self.chat_supergroup_id(chat_id).is_some_and(|id| {
            self.session()
                .is_some_and(|session| session.groups.supergroup(id).is_broadcast_group)
        })
    }

    /// Slice G10: open the "New community" dialog (side-menu entry).
    pub(super) fn open_create_community_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.admin.community.create_dialog = Some(CreateCommunityDialog::new(window, cx));
        self.open_box(DialogKind::CommunityCreate);
        cx.notify();
    }

    pub(super) fn close_create_community_dialog(&mut self, cx: &mut Context<Self>) {
        self.admin.community.create_dialog = None;
        cx.notify();
    }

    /// Slice G10: single-select base-chat picker for the create dialog.
    pub(super) fn toggle_create_community_chat(&mut self, chat_id: i64, cx: &mut Context<Self>) {
        if let Some(dialog) = self.admin.community.create_dialog.as_mut() {
            dialog.chat_id = if dialog.chat_id == Some(chat_id) {
                None
            } else {
                Some(chat_id)
            };
            cx.notify();
        }
    }

    /// Slice G10: submit the create-community dialog. Guards mirror the
    /// driver (`create_community` refuses empty names and unknown chats
    /// client-side); the new community arrives via `updateCommunity`.
    pub(super) fn submit_create_community_dialog(&mut self, cx: &mut Context<Self>) {
        let requests = self.session().map(|session| &session.requests);
        let Some(dialog) = self.admin.community.create_dialog.as_ref() else {
            return;
        };
        if dialog.submit.is_sending(requests) {
            return;
        }
        let name = dialog.name_input.read(cx).value().trim().to_string();
        let hide_chat = dialog.hide_chat;
        if name.is_empty() {
            self.set_note(StatusNote::error(tr(keys::Q_PEOPLE_NAME_CANNOT_BE_EMPTY)));
            cx.notify();
            return;
        }
        let Some(chat_id) = dialog.chat_id else {
            self.set_note(StatusNote::silent(tr(keys::Q_PEOPLE_PICK_A_CHAT_FOR_THE)));
            cx.notify();
            return;
        };
        let sent = match self.live.as_mut() {
            Some(live) => {
                match live
                    .driver
                    .create_community(ChatId(chat_id), &name, hide_chat)
                {
                    Ok(Some(id)) => Ok(id),
                    _ => Err(StatusNote::error(tr(
                        keys::Q_PEOPLE_COULD_NOT_CREATE_COMMUNITY,
                    ))),
                }
            }
            None => Err(StatusNote::info(tr(
                keys::Q_PEOPLE_CREATING_COMMUNITIES_NEEDS_A_LIVE,
            ))),
        };
        match sent {
            Ok(id) => {
                if let Some(dialog) = self.admin.community.create_dialog.as_mut() {
                    dialog.submit = quill::state::Submit::sent(vec![id]);
                }
            }
            Err(note) => self.set_note(note),
        }
        cx.notify();
    }

    /// The New community box leaves its Sending stage on TDLib's answer:
    /// it closes with its note, or stays, with the reason, and what was typed.
    pub(super) fn settle_create_community_dialog(&mut self, cx: &mut Context<Self>) {
        use quill::state::SubmitView;
        let requests = self.session().map(|session| &session.requests);
        let Some(view) = self
            .admin
            .community
            .create_dialog
            .as_ref()
            .map(|dialog| dialog.submit.view(requests))
        else {
            return;
        };
        match view {
            SubmitView::Done => {
                self.admin.community.create_dialog = None;
                self.set_note(StatusNote::silent(tr(keys::Q_PEOPLE_COMMUNITY_CREATED)));
                cx.notify();
            }
            SubmitView::Failed(reason) => {
                if let Some(dialog) = self.admin.community.create_dialog.as_mut()
                    && dialog.submit.keep_failure(reason)
                {
                    cx.notify();
                }
            }
            SubmitView::Editing | SubmitView::Sending => {}
        }
    }

    /// Slice G10: community name edit prompt (`setCommunityName`,
    /// schema 1.8.67 line 11811). Prefilled with the current name.
    pub(super) fn open_community_name_dialog(
        &mut self,
        community_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .session()
            .and_then(|s| s.groups.communities.get(&community_id))
            .map(|community| community.name.clone())
            .unwrap_or_default();
        self.admin.username_dialog = Some(UsernameDialog::new(
            window,
            cx,
            TextPromptKind::CommunityName { community_id },
            &current,
            tr(keys::COMMUNITY_MANAGE_NAME),
        ));
        self.open_box(DialogKind::Username);
        cx.notify();
    }

    /// TDLib 1.8.68 `setCommunityPermissions`: the community info
    /// panel's "Members can edit the chat list" switch. Not optimistic —
    /// the switch follows `updateCommunity`; refusals surface through
    /// `Session::community_error`.
    pub(super) fn set_community_members_can_edit_chat_list(
        &mut self,
        community_id: i64,
        allowed: bool,
        cx: &mut Context<Self>,
    ) {
        self.screen.connection.set_note_for(
            &self.screen.windows,
            match self.live.as_mut() {
                Some(live) => match live.driver.set_community_permissions(community_id, allowed) {
                    Ok(Some(_)) => {
                        StatusNote::silent(tr(keys::Q_PEOPLE_UPDATING_COMMUNITY_PERMISSIONS))
                    }
                    Ok(None) => {
                        StatusNote::error(tr(keys::Q_PEOPLE_YOU_CANT_CHANGE_THIS_COMMUNITYS))
                    }
                    Err(_) => {
                        StatusNote::error(tr(keys::Q_PEOPLE_COULD_NOT_UPDATE_COMMUNITY_PERMISSIONS))
                    }
                },
                None => StatusNote::info(tr(keys::Q_PEOPLE_COMMUNITY_PERMISSIONS_NEED_A_LIVE)),
            },
        );
        cx.notify();
    }
}

// A window shows one box, the lowest number that is open. Both of these are
// opened from inside the Members box (4300) and the boxes around it (member
// tag, "Remove from group"), so they sit below all of them.
crate::ui::shell::register_dialogs! {
    Username => DialogSpec::new(
        4285,
        |app| app.admin.username_dialog.is_some(),
        QuillApp::build_username_dialog,
    )
    .close(|app, _, cx| app.close_username_dialog(cx)),

    GroupConfirm => DialogSpec::new(
        4280,
        |app| app.admin.group_confirm_dialog.is_some(),
        QuillApp::build_group_confirm_dialog,
    )
    .close(|app, _, cx| app.close_group_confirm(cx)),
}

mod build_group_confirm_dialog;
mod open_custom_title_dialog;
