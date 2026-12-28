//! Screenshot demos of the Edit box (injected, no live Telegram): a
//! supergroup the viewer administers, a channel and a basic group the
//! viewer created, each with a description, and the photo crop over the
//! group's box.
#![deny(clippy::indexing_slicing)]

use super::super::profile_photo_sources::PhotoTarget;
use crate::ui::app::QuillApp;
use crate::ui::dialogs::GroupSettingsView;
use crate::ui::groups::apply_ready_group_manage;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::ChatId;
use quill::state::{
    AdminListFetch, InviteLinkFetch, InviteLinkList, MemberList, MemberListFilter, RequestPurpose,
    Session, SupergroupMembersFetch,
};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::ParsedBoostStatus;
use quill::telegram::envelope::{
    ChatAdministratorEntry, MemberStatus, MessageSender, ParsedChatMember,
};
use quill::telegram::envelope::{ParsedBoostFeatures, ParsedBoostLevelFeatures};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

register_demos![
    DemoSpec::chats("ready-group-edit-box", "screenshot demo — group Edit box")
        .setup(QuillApp::demo_group_edit_box),
    DemoSpec::chats(
        "ready-channel-edit-box",
        "screenshot demo — channel Edit box"
    )
    .setup(QuillApp::demo_channel_edit_box),
    DemoSpec::chats(
        "ready-basic-group-edit-box",
        "screenshot demo — basic group Edit box"
    )
    .setup(QuillApp::demo_basic_group_edit_box),
    DemoSpec::chats(
        "ready-group-photo-crop",
        "screenshot demo — group photo crop"
    )
    .setup(QuillApp::demo_group_photo_crop),
    // `QUILL_DEMO_ADMINS=filled` (default), `loading`, `empty`, `failed`
    // or `search`.
    DemoSpec::chats("ready-group-admins", "screenshot demo — Administrators")
        .setup(QuillApp::demo_group_admins),
];

const GROUP: i64 = 61;
const CHANNEL: i64 = 62;
const BASIC: i64 = 63;
const CREATOR: &str = r#"{"@type":"chatMemberStatusCreator","is_member":true}"#;

fn apply(session: &mut Session, sink: &Arc<MemorySink>, seq: &AtomicU64, jsons: &[String]) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    for json in jsons {
        if let Some(owned) = copy_and_parse(json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

fn apply_edit_box_chats(session: &mut Session, sink: &Arc<MemorySink>, seq: &AtomicU64) {
    apply_ready_group_manage(session, sink, seq);
    let position = |id: i64| {
        format!(
            r#"{{"@type":"updateChatPosition","chat_id":{id},"position":{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"79","is_pinned":false}}}}"#
        )
    };
    apply(
        session,
        sink,
        seq,
        &[
            format!(
                r#"{{"@type":"updateSupergroupFullInfo","supergroup_id":{GROUP},"supergroup_full_info":{{"description":"Weekend hikes around the bay. Routes, carpools and photos.","member_count":5,"administrator_count":2}}}}"#
            ),
            format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":{CHANNEL},"title":"Quill Releases","type":{{"@type":"chatTypeSupergroup","supergroup_id":{CHANNEL},"is_channel":true}},"unread_count":0,"can_be_deleted_for_all_users":true}}}}"#
            ),
            position(CHANNEL),
            format!(
                r#"{{"@type":"updateChatAvailableReactions","chat_id":{GROUP},"available_reactions":{{"@type":"chatAvailableReactionsAll","max_reaction_count":11}}}}"#
            ),
            format!(
                r#"{{"@type":"updateChatAvailableReactions","chat_id":{CHANNEL},"available_reactions":{{"@type":"chatAvailableReactionsSome","reactions":[{{"@type":"reactionTypeEmoji","emoji":"👍"}},{{"@type":"reactionTypeEmoji","emoji":"🔥"}},{{"@type":"reactionTypeEmoji","emoji":"🎉"}}],"max_reaction_count":11}}}}"#
            ),
            format!(
                r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":{CHANNEL},"is_channel":true,"status":{CREATOR},"member_count":1830,"sign_messages":true,"show_message_sender":false}}}}"#
            ),
            format!(
                r#"{{"@type":"updateSupergroupFullInfo","supergroup_id":{CHANNEL},"supergroup_full_info":{{"description":"Release notes for every Quill build.","member_count":1830,"administrator_count":3,"banned_count":4}}}}"#
            ),
            format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":{BASIC},"title":"Book club","type":{{"@type":"chatTypeBasicGroup","basic_group_id":{BASIC}}},"unread_count":0,"can_be_deleted_for_all_users":true}}}}"#
            ),
            position(BASIC),
            format!(
                r#"{{"@type":"updateBasicGroup","basic_group":{{"@type":"basicGroup","id":{BASIC},"member_count":4,"status":{CREATOR},"is_active":true}}}}"#
            ),
            format!(
                r#"{{"@type":"updateBasicGroupFullInfo","basic_group_id":{BASIC},"basic_group_full_info":{{"@type":"basicGroupFullInfo","description":"One book a month, we meet on Thursdays.","creator_user_id":777,"members":[]}}}}"#
            ),
        ],
    );
}

/// The fetched lists behind the rows' counts, and a channel one boost
/// level short of auto-translation.
fn seed_counts(session: &mut Session) {
    let groups = &mut session.groups;
    for (chat, links) in [(GROUP, 2), (CHANNEL, 3)] {
        groups.invite_links.insert(
            chat,
            InviteLinkFetch::Loaded(InviteLinkList {
                total_count: links,
                links: Vec::new(),
            }),
        );
    }
    groups.pending_join_request_counts.insert(GROUP, 1);
    groups.set_boost_status(
        CHANNEL,
        ParsedBoostStatus {
            level: 2,
            boost_count: 14,
            ..ParsedBoostStatus::default()
        },
    );
    groups.chat_boost_features.insert(
        CHANNEL,
        ParsedBoostFeatures {
            levels: (1..=3)
                .map(|level| ParsedBoostLevelFeatures {
                    level,
                    can_enable_automatic_translation: level >= 3,
                    ..ParsedBoostLevelFeatures::default()
                })
                .collect(),
        },
    );
}

/// A picture for the crop demo: a diagonal gradient, wider than tall.
fn demo_picture() -> image::RgbaImage {
    image::RgbaImage::from_fn(900, 600, |x, y| {
        let r = (x * 255 / 900) as u8;
        let g = (y * 255 / 600) as u8;
        image::Rgba([r, g, 200, 255])
    })
}

impl QuillApp {
    fn demo_group_admins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = std::env::var("QUILL_DEMO_ADMINS").unwrap_or_default();
        self.demo_group_edit_box(window, cx);
        self.open_group_settings_view(ChatId(GROUP), GroupSettingsView::Administrators, cx);
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        let users = [
            (71, "Maya Chen", 2),
            (72, "Leo Park", 5),
            (73, "Marta Silva", 1),
            (74, "Jonas Weber", 3),
        ]
        .map(|(id, name, color)| {
            format!(
                r#"{{"@type":"updateUser","user":{{"id":{id},"first_name":"{name}","last_name":"","accent_color_id":{color},"type":{{"@type":"userTypeRegular"}}}}}}"#
            )
        });
        apply(session, &self.demo_ui.sink, &self.demo_ui.seq, &users);
        // `QUILL_DEMO_ADMINS_ROLE=moderator` keeps a viewer who may not
        // add administrators.
        if std::env::var("QUILL_DEMO_ADMINS_ROLE").as_deref() != Ok("moderator") {
            let owner = [format!(
                r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":{GROUP},"status":{CREATOR},"member_count":5}}}}"#
            )];
            apply(session, &self.demo_ui.sink, &self.demo_ui.seq, &owner);
        }
        let entry = |user_id, title: &str, is_owner| ChatAdministratorEntry {
            user_id,
            custom_title: title.to_string(),
            is_owner,
            can_be_edited: !is_owner,
        };
        let list = match state.as_str() {
            "loading" => AdminListFetch::Loading(
                session.request(RequestPurpose::GetChatAdministrators, Some(ChatId(GROUP))),
            ),
            "empty" => AdminListFetch::Loaded(Vec::new()),
            "failed" => AdminListFetch::Failed("Could not load administrators (code 500)".into()),
            _ => AdminListFetch::Loaded(vec![
                entry(71, "", true),
                entry(72, "Route planner", false),
                entry(74, "", false),
            ]),
        };
        session.groups.admin_lists.insert(GROUP, list);
        if state == "search" {
            let found = [73]
                .map(|user_id| ParsedChatMember {
                    member_id: MessageSender::User { user_id },
                    standing: MemberStatus::Member,
                    tag: String::new(),
                    inviter_user_id: 0,
                    joined_chat_date: 0,
                })
                .to_vec();
            session.groups.supergroup_members.insert(
                (GROUP, MemberListFilter::Search),
                MemberList::of(
                    "ma",
                    SupergroupMembersFetch::Loaded {
                        members: found,
                        total_count: 1,
                    },
                ),
            );
            self.admin_search_upkeep(window, cx);
            if let Some(search) = self.admin.admin_search.as_mut() {
                search.searched = "ma".into();
                search
                    .input
                    .update(cx, |input, cx| input.set_value("ma", window, cx));
            }
        }
        cx.notify();
    }

    fn seed_edit_box(&mut self) {
        if let Some(session) = self.demo_session.as_mut() {
            self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            apply_edit_box_chats(session, &self.demo_ui.sink, &self.demo_ui.seq);
            seed_counts(session);
        }
    }

    fn demo_edit_box(
        &mut self,
        chat: i64,
        note: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.seed_edit_box();
        self.open_group_edit_box(ChatId(chat), window, cx);
        self.set_note(StatusNote::silent(note));
        cx.notify();
    }

    fn demo_group_edit_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.demo_edit_box(GROUP, "screenshot demo — group Edit box", window, cx);
    }

    fn demo_channel_edit_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.demo_edit_box(CHANNEL, "screenshot demo — channel Edit box", window, cx);
    }

    /// `QUILL_DEMO_GROUP_EDIT_FAILED=settings`: the upgrade a save asked
    /// for was refused, so the box shows why under the form.
    fn demo_basic_group_edit_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.demo_edit_box(BASIC, "screenshot demo — basic group Edit box", window, cx);
        let failed = std::env::var("QUILL_DEMO_GROUP_EDIT_FAILED").unwrap_or_default();
        if failed == "settings"
            && let Some(session) = self.demo_session.as_mut()
        {
            session.groups.info_edit_errors.insert(
                BASIC,
                vec![quill::state::GroupInfoEditError {
                    request: quill::ids::RequestId(1),
                    field: quill::state::GroupInfoField::Settings,
                    reason: "CHAT_NOT_MODIFIED".into(),
                }],
            );
            // A Save went out as that request, and it was answered.
            if let Some(edit) = self.group_edit_box_mut() {
                edit.saving = super::SaveStage::Saving(vec![quill::ids::RequestId(1)]);
            }
        }
    }

    fn demo_group_photo_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.demo_edit_box(GROUP, "screenshot demo — group photo crop", window, cx);
        self.open_profile_photo_crop(PhotoTarget::Chat(ChatId(GROUP)), demo_picture(), cx);
    }
}
