//! Offline demo fixtures and screenshot harness for TDLib parity slice #1.
#![cfg(feature = "demo-capture")]
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use gpui_kit::*;
use quill::diagnostics::DiagnosticSink;
use quill::folder_icons::FolderTabsView;
use quill::glass::Material;
use quill::ids::{ChatId, FileId, MessageId};
use quill::local_time::now_unix;
use quill::search_filters::local_day_number;
use quill::state::{InfoPanelTarget, RequestPurpose, Session};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::MessageActions;
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub(super) const PARITY_PRIVATE_CHAT: ChatId = ChatId(11);
pub(super) const PARITY_CHECKLIST_CHAT: ChatId = ChatId(-2099);
pub(super) const PARITY_CHECKLIST_MSG: MessageId = MessageId(2099);
pub(super) const PARITY_FORUM_CHAT: ChatId = ChatId(9016);
pub(super) const PARITY_FORUM_TOPIC: i32 = 9;
pub(super) const PARITY_SUGGEST_USER: i64 = 9099;
pub(super) const PARITY_CHANNEL_CHAT: ChatId = ChatId(-1002099000001);
pub(super) const PARITY_CHANNEL_SUPERGROUP: i64 = 2099000001;
pub(super) const PARITY_SECRET_CHAT: ChatId = ChatId(9041);
pub(super) const PARITY_SECRET_ID: i64 = 41;
pub(super) const PARITY_SECRET_USER: i64 = 9042;
pub(super) const PARITY_DL_ACTIVE: i32 = 9101;
pub(super) const PARITY_DL_PAUSED: i32 = 9102;
pub(super) const PARITY_DL_DONE: i32 = 9103;

const NOW_STAMP: i64 = 1_790_632_300;

register_demos![
    DemoSpec::chats(
        "ready-parity-slice1",
        "screenshot demo — TDLib parity slice #1 surfaces"
    )
    .setup(QuillApp::demo_parity_slice1)
];

impl QuillApp {
    fn apply_parity_json(&self, session: &mut Session, json: &str) {
        self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
        let dyn_sink: Arc<dyn DiagnosticSink> = self.demo_ui.sink.clone();
        if let Some(owned) = copy_and_parse(json, &self.demo_ui.seq, &dyn_sink) {
            session.apply(owned);
        }
    }

    pub(super) fn seed_parity_checklist(&self, session: &mut Session) {
        let task = |id: i32, label: &str, done: i64| {
            serde_json::json!({
                "@type": "checklistTask",
                "id": id,
                "text": {"@type": "formattedText", "text": label, "entities": []},
                "completion_date": done,
            })
        };
        let chat = serde_json::json!({
            "@type": "updateNewChat",
            "chat": {
                "id": PARITY_CHECKLIST_CHAT.0,
                "title": "Product Launch",
                "type": {"@type": "chatTypeBasicGroup", "basic_group_id": 2099},
                "unread_count": 0
            }
        });
        let pos = serde_json::json!({
            "@type": "updateChatPosition",
            "chat_id": PARITY_CHECKLIST_CHAT.0,
            "position": {"@type": "chatPosition", "list": {"@type": "chatListMain"}, "order": "90", "is_pinned": false}
        });
        let msg = serde_json::json!({
            "@type": "updateNewMessage",
            "message": {
                "id": PARITY_CHECKLIST_MSG.0,
                "chat_id": PARITY_CHECKLIST_CHAT.0,
                "sender_id": {"@type": "messageSenderUser", "user_id": 1},
                "is_outgoing": true,
                "date": NOW_STAMP,
                "content": {
                    "@type": "messageChecklist",
                    "list": {
                        "@type": "checklist",
                        "title": {"@type": "formattedText", "text": "Release checklist", "entities": []},
                        "tasks": [
                            task(1, "Freeze release branch", 1_790_630_000),
                            task(2, "Verify downloads & reactions", 0),
                            task(3, "Publish desktop changelog", 0),
                        ],
                        "others_can_add_tasks": true,
                        "can_add_tasks": true,
                        "others_can_mark_tasks_as_done": true,
                        "can_mark_tasks_as_done": true,
                    }
                }
            }
        });
        for payload in [chat, pos, msg] {
            self.apply_parity_json(session, &payload.to_string());
        }
        session.messages.menu_actions.set(
            PARITY_CHECKLIST_CHAT,
            PARITY_CHECKLIST_MSG,
            MessageActions {
                can_be_edited: true,
                can_be_replied: true,
                can_be_copied: true,
                ..MessageActions::default()
            },
        );
    }

    pub(super) fn seed_parity_downloads(&self, session: &mut Session) {
        let docs = [
            (
                301_i64,
                PARITY_DL_ACTIVE,
                "release-archive.tar.gz",
                10_000_000_i64,
                5_400_000_i64,
                true,
                "",
            ),
            (
                302_i64,
                PARITY_DL_PAUSED,
                "design-spec.pdf",
                4_000_000_i64,
                1_200_000_i64,
                true,
                "",
            ),
            (
                303_i64,
                PARITY_DL_DONE,
                "roadmap-notes.md",
                460_800_i64,
                460_800_i64,
                false,
                "/tmp/roadmap-notes.md",
            ),
        ];
        for (msg_id, file_id, name, size, downloaded, active, path) in docs {
            let msg = serde_json::json!({
                "@type": "updateNewMessage",
                "message": {
                    "id": msg_id,
                    "chat_id": PARITY_PRIVATE_CHAT.0,
                    "is_outgoing": false,
                    "date": NOW_STAMP,
                    "content": {
                        "@type": "messageDocument",
                        "document": {
                            "@type": "document",
                            "file_name": name,
                            "mime_type": "application/octet-stream",
                            "document": {
                                "@type": "file",
                                "id": file_id,
                                "size": size,
                                "expected_size": size,
                                "local": {
                                    "@type": "localFile",
                                    "path": "",
                                    "can_be_downloaded": true,
                                    "can_be_deleted": false,
                                    "is_downloading_active": false,
                                    "is_downloading_completed": false,
                                    "download_offset": 0,
                                    "downloaded_prefix_size": 0,
                                    "downloaded_size": 0
                                },
                                "remote": {
                                    "@type": "remoteFile",
                                    "id": "dl",
                                    "unique_id": format!("u-{file_id}"),
                                    "is_uploading_active": false,
                                    "is_uploading_completed": true,
                                    "uploaded_size": size
                                }
                            }
                        },
                        "caption": {"@type": "formattedText", "text": "", "entities": []}
                    }
                }
            });
            self.apply_parity_json(session, &msg.to_string());
            session.begin_download(FileId(file_id));
            session.begin_user_download(FileId(file_id));
            session
                .media
                .downloads
                .note_chat(file_id, PARITY_PRIVATE_CHAT);
            session
                .sync
                .download_names
                .insert(file_id, name.to_string());
            let file_up = serde_json::json!({
                "@type": "updateFile",
                "file": {
                    "@type": "file",
                    "id": file_id,
                    "size": size,
                    "expected_size": size,
                    "local": {
                        "@type": "localFile",
                        "path": path,
                        "can_be_downloaded": true,
                        "can_be_deleted": false,
                        "is_downloading_active": active,
                        "is_downloading_completed": !active && downloaded >= size,
                        "download_offset": 0,
                        "downloaded_prefix_size": downloaded,
                        "downloaded_size": downloaded
                    },
                    "remote": {
                        "@type": "remoteFile",
                        "id": "dl",
                        "unique_id": format!("u-{file_id}"),
                        "is_uploading_active": false,
                        "is_uploading_completed": true,
                        "uploaded_size": size
                    }
                }
            });
            self.apply_parity_json(session, &file_up.to_string());
        }
        session.media.downloads.set_paused(PARITY_DL_PAUSED, true);
    }

    pub(super) fn seed_parity_secret_chat(&self, session: &mut Session) {
        let user = serde_json::json!({
            "@type": "updateUser",
            "user": {
                "id": PARITY_SECRET_USER,
                "first_name": "Elena",
                "last_name": "Vance",
                "type": {"@type": "userTypeRegular"},
                "status": {"@type": "userStatusOnline", "expires": 1}
            }
        });
        let secret = serde_json::json!({
            "@type": "updateSecretChat",
            "secret_chat": {
                "@type": "secretChat",
                "id": PARITY_SECRET_ID,
                "user_id": PARITY_SECRET_USER,
                "state": {"@type": "secretChatStateReady"},
                "is_outbound": true,
                "key_hash": "",
                "layer": 144
            }
        });
        let chat = serde_json::json!({
            "@type": "updateNewChat",
            "chat": {
                "id": PARITY_SECRET_CHAT.0,
                "title": "Elena Vance",
                "type": {
                    "@type": "chatTypeSecret",
                    "secret_chat_id": PARITY_SECRET_ID,
                    "user_id": PARITY_SECRET_USER
                },
                "unread_count": 0
            }
        });
        let pos = serde_json::json!({
            "@type": "updateChatPosition",
            "chat_id": PARITY_SECRET_CHAT.0,
            "position": {"@type": "chatPosition", "list": {"@type": "chatListMain"}, "order": "85", "is_pinned": false}
        });
        let hit_msg_1 = serde_json::json!({
            "@type": "updateNewMessage",
            "message": {
                "id": 9501_i64,
                "chat_id": PARITY_SECRET_CHAT.0,
                "sender_id": {"@type": "messageSenderUser", "user_id": PARITY_SECRET_USER},
                "is_outgoing": false,
                "date": NOW_STAMP - 600,
                "content": {
                    "@type": "messageText",
                    "text": {"@type": "formattedText", "text": "Shared the encrypted roadmap notes", "entities": []}
                }
            }
        });
        let hit_msg_2 = serde_json::json!({
            "@type": "updateNewMessage",
            "message": {
                "id": 9502_i64,
                "chat_id": PARITY_SECRET_CHAT.0,
                "sender_id": {"@type": "messageSenderUser", "user_id": 1},
                "is_outgoing": true,
                "date": NOW_STAMP - 120,
                "content": {
                    "@type": "messageText",
                    "text": {"@type": "formattedText", "text": "Confirmed roadmap review for Friday", "entities": []}
                }
            }
        });
        for payload in [user, secret, chat, pos, hit_msg_1, hit_msg_2] {
            self.apply_parity_json(session, &payload.to_string());
        }
    }

    pub(super) fn seed_parity_drafts(&self, session: &mut Session) {
        self.seed_parity_secret_chat(session);
        let mk_draft = |chat_id: i64, text: &str| {
            serde_json::json!({
                "@type": "updateChatDraftMessage",
                "chat_id": chat_id,
                "draft_message": {
                    "@type": "draftMessage",
                    "reply_to": null,
                    "date": 2,
                    "content": {
                        "@type": "draftMessageContentText",
                        "text": {"@type": "formattedText", "text": text, "entities": []},
                        "link_preview_options": null
                    },
                    "effect_id": "0",
                    "suggested_post_info": null
                },
                "positions": []
            })
        };
        for payload in [
            mk_draft(PARITY_PRIVATE_CHAT.0, "Draft message for cloud sync"),
            mk_draft(PARITY_SECRET_CHAT.0, "Draft note in secret chat"),
        ] {
            self.apply_parity_json(session, &payload.to_string());
        }
    }

    pub(super) fn seed_parity_forum(&self, session: &mut Session) {
        let sg = serde_json::json!({
            "@type": "updateSupergroup",
            "supergroup": {
                "@type": "supergroup",
                "id": PARITY_FORUM_CHAT.0,
                "is_forum": true,
                "is_channel": false,
                "status": {"@type": "chatMemberStatusMember", "member_until_date": 0},
                "member_count": 24
            }
        });
        let chat = serde_json::json!({
            "@type": "updateNewChat",
            "chat": {
                "id": PARITY_FORUM_CHAT.0,
                "title": "Platform Engineering",
                "type": {"@type": "chatTypeSupergroup", "supergroup_id": PARITY_FORUM_CHAT.0, "is_channel": false},
                "unread_count": 0
            }
        });
        let pos = serde_json::json!({
            "@type": "updateChatPosition",
            "chat_id": PARITY_FORUM_CHAT.0,
            "position": {"@type": "chatPosition", "list": {"@type": "chatListMain"}, "order": "82", "is_pinned": false}
        });
        for payload in [sg, chat, pos] {
            self.apply_parity_json(session, &payload.to_string());
        }
        let mk_topic = |id: i32, name: &str, said: &str, muted: bool| {
            let (use_default, mute_for) = if muted {
                (false, 2_000_000_000)
            } else {
                (true, 0)
            };
            serde_json::json!({
                "info": {
                    "@type": "forumTopicInfo",
                    "chat_id": PARITY_FORUM_CHAT.0,
                    "forum_topic_id": id,
                    "name": name,
                    "icon": {"@type": "forumTopicIcon", "color": 16766590, "custom_emoji_id": "0"},
                    "is_general": false,
                    "is_closed": false,
                    "is_hidden": false,
                    "is_outgoing": false
                },
                "last_message": {
                    "id": 400 + i64::from(id),
                    "chat_id": PARITY_FORUM_CHAT.0,
                    "date": NOW_STAMP - i64::from(id) * 60,
                    "is_outgoing": false,
                    "sender_id": {"@type": "messageSenderUser", "user_id": 11},
                    "content": {
                        "@type": "messageText",
                        "text": {"@type": "formattedText", "text": said, "entities": []}
                    }
                },
                "order": id.to_string(),
                "is_pinned": false,
                "unread_count": 0,
                "unread_mention_count": 0,
                "last_read_inbox_message_id": 400 + i64::from(id),
                "notification_settings": {
                    "@type": "chatNotificationSettings",
                    "use_default_mute_for": use_default,
                    "mute_for": mute_for
                }
            })
        };
        let extra = session.ask_forum_topics(PARITY_FORUM_CHAT);
        let topics = serde_json::json!({
            "@type": "forumTopics",
            "@extra": extra.0,
            "total_count": 3,
            "topics": [
                mk_topic(7, "Releases", "All builds green", false),
                mk_topic(8, "Alerts", "Pager quiet", true),
                mk_topic(PARITY_FORUM_TOPIC, "Build Infra", "Cache hit rate up", false),
            ],
            "next_offset_date": 0,
            "next_offset_message_id": 0,
            "next_offset_forum_topic_id": 0
        });
        self.apply_parity_json(session, &topics.to_string());
    }

    pub(super) fn seed_parity_suggest_user(&self, session: &mut Session) {
        let user = serde_json::json!({
            "@type": "updateUser",
            "user": {
                "id": PARITY_SUGGEST_USER,
                "first_name": "Camille",
                "last_name": "Durand",
                "is_contact": true,
                "type": {"@type": "userTypeRegular"},
                "status": {"@type": "userStatusOffline", "was_online": 1_790_630_000}
            }
        });
        self.apply_parity_json(session, &user.to_string());
        let extra = session.request_for_user(RequestPurpose::GetUserFullInfo, PARITY_SUGGEST_USER);
        let full = serde_json::json!({
            "@type": "userFullInfo",
            "@extra": extra.0,
            "bio": {"@type": "formattedText", "text": "Product designer in Lyon.", "entities": []},
            "birthdate": null
        });
        self.apply_parity_json(session, &full.to_string());
    }

    pub(super) fn seed_parity_channel(&self, session: &mut Session) {
        let chat = serde_json::json!({
            "@type": "updateNewChat",
            "chat": {
                "id": PARITY_CHANNEL_CHAT.0,
                "title": "Quill Dispatch",
                "type": {
                    "@type": "chatTypeSupergroup",
                    "supergroup_id": PARITY_CHANNEL_SUPERGROUP,
                    "is_channel": true
                },
                "unread_count": 0
            }
        });
        let pos = serde_json::json!({
            "@type": "updateChatPosition",
            "chat_id": PARITY_CHANNEL_CHAT.0,
            "position": {"@type": "chatPosition", "list": {"@type": "chatListMain"}, "order": "81", "is_pinned": false}
        });
        let sg = serde_json::json!({
            "@type": "updateSupergroup",
            "supergroup": {
                "@type": "supergroup",
                "id": PARITY_CHANNEL_SUPERGROUP,
                "is_channel": true,
                "is_forum": false,
                "status": {"@type": "chatMemberStatusCreator", "is_anonymous": false, "custom_title": ""},
                "member_count": 1240
            }
        });
        let full = serde_json::json!({
            "@type": "updateSupergroupFullInfo",
            "supergroup_id": PARITY_CHANNEL_SUPERGROUP,
            "supergroup_full_info": {
                "description": "Official release channel.",
                "member_count": 1240,
                "main_profile_tab": {"@type": "profileTabPosts"}
            }
        });
        for payload in [chat, pos, sg, full] {
            self.apply_parity_json(session, &payload.to_string());
        }
    }

    pub(super) fn seed_parity_delete_eligible_chat(&self, session: &mut Session) {
        if let Some(chat) = session.chats.get_mut(&PARITY_PRIVATE_CHAT.0) {
            chat.can_be_deleted_only_for_self = true;
            chat.can_be_deleted_for_all_users = true;
        }
    }

    pub(super) fn seed_parity_secret_search_hits(&self, session: &mut Session) {
        self.seed_parity_secret_chat(session);
        session.open_chat(PARITY_SECRET_CHAT);
        session.open_chat_search();
        session.search.chat_search.begin_query("roadmap");
        let extra = session.request(
            RequestPurpose::SearchSecretMessages,
            Some(PARITY_SECRET_CHAT),
        );
        session.search.chat_search.searching(extra);
        let found = serde_json::json!({
            "@type": "foundMessages",
            "@extra": extra.0,
            "total_count": 2,
            "messages": [
                {
                    "id": 9502_i64,
                    "chat_id": PARITY_SECRET_CHAT.0,
                    "sender_id": {"@type": "messageSenderUser", "user_id": 1},
                    "is_outgoing": true,
                    "date": NOW_STAMP - 120,
                    "content": {
                        "@type": "messageText",
                        "text": {"@type": "formattedText", "text": "Confirmed roadmap review for Friday", "entities": []}
                    }
                },
                {
                    "id": 9501_i64,
                    "chat_id": PARITY_SECRET_CHAT.0,
                    "sender_id": {"@type": "messageSenderUser", "user_id": PARITY_SECRET_USER},
                    "is_outgoing": false,
                    "date": NOW_STAMP - 600,
                    "content": {
                        "@type": "messageText",
                        "text": {"@type": "formattedText", "text": "Shared the encrypted roadmap notes", "entities": []}
                    }
                }
            ],
            "next_offset": "offset-2"
        });
        self.apply_parity_json(session, &found.to_string());
    }

    fn apply_parity_demo_layout(&mut self, cx: &mut Context<Self>) {
        if std::env::var("QUILL_DEMO_LAYOUT").as_deref() == Ok("floating") {
            self.set_appearance(cx, |a| {
                a.material = Material::Glass;
                a.folder_tabs_view = FolderTabsView::Left;
            });
        }
    }

    fn demo_parity_slice1(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_parity_demo_layout(cx);
        let surface = std::env::var("QUILL_DEMO_PARITY_SURFACE")
            .unwrap_or_else(|_| "checklist-edit".to_string());
        let sub = std::env::var("QUILL_DEMO_PARITY_SUB").unwrap_or_default();
        match surface.as_str() {
            "downloads" => {
                if let Some(mut session) = self.demo_session.take() {
                    self.seed_parity_downloads(&mut session);
                    self.demo_session = Some(session);
                }
                self.chat_list.downloads_panel_open = true;
                if sub == "clear" {
                    self.defer_screen_in(window, cx, |this, window, cx| {
                        this.open_clear_downloads_box(window, cx);
                    });
                }
            }
            "clear-drafts" => {
                if let Some(mut session) = self.demo_session.take() {
                    self.seed_parity_drafts(&mut session);
                    self.demo_session = Some(session);
                }
                self.open_data_storage(cx);
                if sub == "confirm" {
                    self.defer_screen_in(window, cx, |this, window, cx| {
                        this.open_clear_drafts_box(window, cx);
                    });
                }
            }
            "clear-reactions" => {
                if let Some(mut session) = self.demo_session.take() {
                    crate::ui::reactions::apply_ready_reactions(
                        &mut session,
                        &self.demo_ui.sink,
                        &self.demo_ui.seq,
                    );
                    crate::ui::demos::reaction_fixtures::seed_reaction_options(
                        &mut session,
                        PARITY_PRIVATE_CHAT,
                        MessageId(101),
                    );
                    if let Some(options) = session
                        .stickers
                        .message_reaction_options
                        .ready_mut(PARITY_PRIVATE_CHAT, MessageId(101))
                    {
                        options.recent = ["❤", "👍", "🔥", "👏"]
                            .into_iter()
                            .map(|e| quill::state::ReactionChoice::Emoji(e.to_string()))
                            .collect();
                    }
                    self.demo_session = Some(session);
                }
                self.open_reaction_selector(
                    PARITY_PRIVATE_CHAT,
                    MessageId(101),
                    point(px(420.), px(220.)),
                    window,
                    cx,
                );
            }
            "topic-notify" => {
                if let Some(mut session) = self.demo_session.take() {
                    self.seed_parity_forum(&mut session);
                    session.open_chat(PARITY_FORUM_CHAT);
                    session.select_topic(PARITY_FORUM_CHAT, PARITY_FORUM_TOPIC);
                    self.demo_session = Some(session);
                }
                self.sync_chat_ui(cx);
                if sub != "header-only" {
                    self.open_mute_menu_for_topic(PARITY_FORUM_CHAT, PARITY_FORUM_TOPIC, cx);
                }
            }
            "suggest-birthday" => {
                if let Some(mut session) = self.demo_session.take() {
                    self.seed_parity_suggest_user(&mut session);
                    self.demo_session = Some(session);
                }
                self.open_info_panel_target(InfoPanelTarget::User(PARITY_SUGGEST_USER), window, cx);
                if sub == "dialog" {
                    self.open_suggest_birthday_dialog(PARITY_SUGGEST_USER, window, cx);
                    if let Some(crate::ui::dialogs::ProfileDialog::Birthday(dialog)) =
                        &self.dialogs.profile_dialog
                    {
                        dialog
                            .day_input
                            .update(cx, |i, cx| i.set_value("14", window, cx));
                        dialog
                            .month_input
                            .update(cx, |i, cx| i.set_value("5", window, cx));
                    }
                }
            }
            "channel-main-tab" => {
                if let Some(mut session) = self.demo_session.take() {
                    self.seed_parity_channel(&mut session);
                    session.open_chat(PARITY_CHANNEL_CHAT);
                    self.demo_session = Some(session);
                }
                self.sync_chat_ui(cx);
                self.open_group_edit_box(PARITY_CHANNEL_CHAT, window, cx);
                if sub == "picker" {
                    self.open_supergroup_main_tab(cx);
                }
            }
            "secret-search" => {
                if let Some(mut session) = self.demo_session.take() {
                    self.seed_parity_secret_chat(&mut session);
                    session.open_chat(PARITY_SECRET_CHAT);
                    self.demo_session = Some(session);
                }
                self.sync_chat_ui(cx);
                self.open_chat_search_ui(window, cx);
                self.search_ui
                    .chat_input
                    .update(cx, |input, cx| input.set_value("roadmap", window, cx));
                if let Some(mut session) = self.demo_session.take() {
                    self.seed_parity_secret_search_hits(&mut session);
                    self.demo_session = Some(session);
                }
            }
            "delete-by-date" => {
                if let Some(mut session) = self.demo_session.take() {
                    self.seed_parity_delete_eligible_chat(&mut session);
                    session.open_chat(PARITY_PRIVATE_CHAT);
                    self.demo_session = Some(session);
                }
                self.sync_chat_ui(cx);
                let today = local_day_number(now_unix());
                let first_day = today - 2;
                if sub == "confirm" {
                    self.defer_screen_in(window, cx, move |this, window, cx| {
                        this.open_delete_by_date_confirm(
                            PARITY_PRIVATE_CHAT,
                            first_day,
                            today,
                            window,
                            cx,
                        );
                    });
                } else {
                    self.open_delete_by_date_calendar(PARITY_PRIVATE_CHAT, cx);
                    self.pick_delete_by_date_day(first_day, cx);
                    self.pick_delete_by_date_day(today, cx);
                }
            }
            _ => {
                if let Some(mut session) = self.demo_session.take() {
                    self.seed_parity_checklist(&mut session);
                    session.open_chat(PARITY_CHECKLIST_CHAT);
                    self.demo_session = Some(session);
                }
                self.sync_chat_ui(cx);
                self.open_checklist_edit(PARITY_CHECKLIST_CHAT, PARITY_CHECKLIST_MSG, window, cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "tdlib_parity_slice1_tests.rs"]
mod tests;
