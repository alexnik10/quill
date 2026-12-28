//! Group management through the real window (issue #1743): "Edit group",
//! the pages and boxes its rows open, and what each click does, over a
//! live driver whose `tdjson` only records. Answers are TDLib-shaped.

#![cfg(feature = "demo-capture")]

use crate::ui::app::QuillApp;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use quill::connect::{LiveConnect, prepare_connect};
use quill::credentials::TelegramCredentials;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{AccountKey, ChatId};
use quill::platform::MemorySecretStore;
use quill::telegram::client::{OwnedEnvelope, copy_and_parse};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

pub(super) const GROUP: ChatId = ChatId(-1_000_016);
pub(super) const BASIC: ChatId = ChatId(-77);
/// A member, an administrator the viewer may edit, a second member.
pub(super) const ADA: i64 = 5;
pub(super) const BOB: i64 = 6;
pub(super) const CY: i64 = 7;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Viewer {
    Owner,
    /// May restrict and delete, may not add administrators.
    Moderator,
}

pub(super) struct Rig {
    pub(super) app: Entity<QuillApp>,
    pub(super) vcx: VisualTestContext,
    answers: std::sync::mpsc::Sender<OwnedEnvelope>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    dir: std::path::PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(super) fn user(id: i64, name: &str, username: &str) -> Value {
    json!({"@type": "updateUser", "user": {"@type": "user", "id": id,
        "first_name": name, "last_name": "", "type": {"@type": "userTypeRegular"},
        "usernames": {"@type": "usernames", "active_usernames": [username],
            "disabled_usernames": [], "editable_username": username,
            "collectible_usernames": []}}})
}

pub(super) fn member(id: i64) -> Value {
    json!({"@type": "chatMember", "member_id": {"@type": "messageSenderUser", "user_id": id},
        "tag": "", "status": {"@type": "chatMemberStatusMember"}})
}

pub(super) fn admin(id: i64) -> Value {
    json!({"@type": "chatMember", "member_id": {"@type": "messageSenderUser", "user_id": id},
        "tag": "", "status": {"@type": "chatMemberStatusAdministrator", "can_be_edited": true,
            "rights": {"@type": "chatAdministratorRights", "can_delete_messages": true}}})
}

pub(super) fn admins() -> Value {
    json!([{"@type": "chatAdministrator", "user_id": BOB, "custom_title": "",
        "is_owner": false, "can_be_edited": true}])
}

impl Rig {
    pub(super) fn new(cx: &mut TestAppContext, viewer: Viewer) -> Self {
        Self::sized(cx, viewer, (1200., 1600.))
    }

    /// A window of `width` by `height`.
    pub(super) fn sized(
        cx: &mut TestAppContext,
        viewer: Viewer,
        (width, height): (f32, f32),
    ) -> Self {
        cx.update(gpui_kit::init);
        cx.update(crate::ui::keybindings::bind_keys);
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_in = slot.clone();
        let demo = crate::ui::screenshot_demo::ScreenshotDemo::named("ready-chats");
        let handle = cx.open_window(size(px(width), px(height)), move |window, cx| {
            let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
            *slot_in.borrow_mut() = Some(view.clone());
            // As the app starts: Escape reaches the view.
            let focus = gpui_kit::Focusable::focus_handle(view.read(cx), cx);
            window.focus(&focus, cx);
            let shell = cx.new(|_| QuillShell::new(view));
            Root::new(shell, window, cx)
        });
        let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let dir = quill::scratch::unique_dir("quill-admin-ui");
        let credentials = TelegramCredentials {
            api_id: 99,
            api_hash: "unit-test-hash-not-for-network".into(),
        };
        let prepared = prepare_connect(
            &dir,
            AccountKey::primary(),
            &MemorySecretStore::new(),
            &credentials,
        )
        .expect("prepare");
        let (live, answers) = LiveConnect::stub(credentials, prepared, sink.clone()).expect("stub");
        let mut rig = Self {
            app,
            vcx,
            answers,
            seq: AtomicU64::new(0),
            sink,
            dir,
        };
        rig.app.update(&mut rig.vcx, |app, cx| {
            app.demo_session = None;
            app.live = Some(live);
            cx.notify();
        });
        rig.take(json!({"@type": "updateAuthorizationState",
            "authorization_state": {"@type": "authorizationStateReady"}}));
        // TDLib sends the viewer's id at startup.
        rig.take(json!({"@type": "updateOption", "name": "my_id",
            "value": {"@type": "optionValueInteger", "value": "1"}}));
        rig.take(user(ADA, "Ada", "ada"));
        rig.take(user(BOB, "Bob", "bobby"));
        rig.take(user(CY, "Cy", "cyrus"));
        rig.supergroup(match viewer {
            Viewer::Owner => json!({"@type": "chatMemberStatusCreator", "is_member": true}),
            Viewer::Moderator => json!({"@type": "chatMemberStatusAdministrator",
                "can_be_edited": false, "rights": {"@type": "chatAdministratorRights",
                    "can_restrict_members": true, "can_delete_messages": true,
                    "can_change_info": true}}),
        });
        rig.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": GROUP.0,
            "title": "Hikers", "unread_count": 0,
            "can_be_deleted_for_all_users": viewer == Viewer::Owner,
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": 16, "is_channel": false},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "9", "is_pinned": false}]}}),
        );
        rig.take(
            json!({"@type": "updateSupergroupFullInfo", "supergroup_id": 16,
            "supergroup_full_info": {"@type": "supergroupFullInfo", "description": "",
                "member_count": 324, "administrator_count": 5, "can_get_members": true,
                "can_toggle_aggressive_anti_spam": true}}),
        );
        rig
    }

    pub(super) fn supergroup(&mut self, status: Value) {
        self.take(
            json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
            "id": 16, "member_count": 324, "status": status}}),
        );
    }

    /// The viewer's own basic group, with Ada as a member.
    pub(super) fn basic_group(&mut self) {
        self.take(
            json!({"@type": "updateBasicGroup", "basic_group": {"@type": "basicGroup",
            "id": 77, "member_count": 3, "is_active": true,
            "status": {"@type": "chatMemberStatusCreator", "is_member": true}}}),
        );
        self.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": BASIC.0,
            "title": "Family", "unread_count": 0,
            "type": {"@type": "chatTypeBasicGroup", "basic_group_id": 77},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "8", "is_pinned": false}]}}),
        );
    }

    /// `value` arrives from TDLib and the app's own pump takes it in.
    pub(super) fn take(&mut self, value: Value) {
        let parsed =
            copy_and_parse(&value.to_string(), &self.seq, &self.sink).expect("a parsed answer");
        self.answers.send(parsed).expect("the app holds the bridge");
        self.app.update(&mut self.vcx, |app, cx| {
            app.poll_pass(cx);
        });
        self.frame();
    }

    pub(super) fn frame(&mut self) {
        self.vcx.run_until_parked();
        self.vcx.update(|window, cx| window.render_frame(cx));
        self.vcx.run_until_parked();
    }

    pub(super) fn sent(&mut self, kind: &str) -> Vec<Value> {
        self.app.read_with(&self.vcx, |app, _| {
            app.live
                .as_ref()
                .map(|live| live.stub_sent())
                .unwrap_or_default()
                .iter()
                .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
                .filter(|ask| ask["@type"] == kind)
                .collect()
        })
    }

    /// Answer the last `kind` request with `answer`.
    pub(super) fn answer(&mut self, kind: &str, mut answer: Value) {
        let ask = self.sent(kind).pop().unwrap_or_else(|| panic!("no {kind}"));
        answer["@extra"] = ask["@extra"].clone();
        self.take(answer);
    }

    pub(super) fn click(&mut self, id: impl Into<gpui_kit::ElementId>) {
        let id = id.into();
        let at = self.vcx.update(|window, cx| {
            window.render_frame(cx);
            window.find(id).bounds().center()
        });
        self.vcx.simulate_click(at, Modifiers::default());
        self.frame();
    }

    pub(super) fn click_label(&mut self, label: &str) {
        let at = self.vcx.update(|window, cx| {
            window.render_frame(cx);
            window.find_by_label(label).bounds().center()
        });
        self.vcx.simulate_click(at, Modifiers::default());
        self.frame();
    }

    pub(super) fn labelled(&mut self, label: &str) -> bool {
        self.vcx.update(|window, cx| {
            window.render_frame(cx);
            !window.find_all_by_label(label).is_empty()
        })
    }

    pub(super) fn has(&mut self, id: impl Into<gpui_kit::ElementId>) -> bool {
        let id = id.into();
        self.vcx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
    }

    /// The box the window shows.
    pub(super) fn shown(&mut self) -> Option<&'static str> {
        self.app
            .read_with(&self.vcx, |app, _| QuillShell::open_dialog_name(app))
    }

    pub(super) fn edit_group(&mut self, chat: ChatId) {
        self.app.update_in(&mut self.vcx, |app, window, cx| {
            app.select_listed_chat(chat, window, cx);
            app.open_group_edit_box(chat, window, cx);
            cx.notify();
        });
        self.frame();
    }

    /// "Edit group" > Members, with Ada (member) and Bob (administrator).
    pub(super) fn members(&mut self) {
        self.edit_group(GROUP);
        self.click("g1-open-members");
        self.answer(
            "getSupergroupMembers",
            json!({"@type": "chatMembers", "total_count": 2, "members": [member(ADA), admin(BOB)]}),
        );
    }

    /// Ada's "more" button, then the item `item`.
    pub(super) fn member_menu(&mut self, item: &str) {
        self.members();
        self.click(gpui_kit::SharedString::from("g1-member-more-5"));
        self.click_label(item);
    }

    /// Answer the administrators request, whichever method asked.
    pub(super) fn answer_admins(&mut self, others: &[i64]) {
        let by_members = self
            .sent("getSupergroupMembers")
            .pop()
            .is_some_and(|ask| ask["filter"]["@type"] == "supergroupMembersFilterAdministrators");
        if by_members {
            let members: Vec<Value> = others.iter().map(|id| admin(*id)).collect();
            self.answer(
                "getSupergroupMembers",
                json!({"@type": "chatMembers", "total_count": members.len(), "members": members}),
            );
        } else {
            let list: Vec<Value> = others
                .iter()
                .map(|id| {
                    json!({"@type": "chatAdministrator", "user_id": id,
                        "custom_title": "", "is_owner": false, "can_be_edited": true})
                })
                .collect();
            self.answer(
                "getChatAdministrators",
                json!({"@type": "chatAdministrators", "administrators": list}),
            );
        }
    }

    /// The kinds of every request sent, for a failing assertion's text.
    pub(super) fn asked_after_edit(&mut self) -> Vec<String> {
        self.app.read_with(&self.vcx, |app, _| {
            app.live
                .as_ref()
                .map(|live| live.stub_sent())
                .unwrap_or_default()
                .iter()
                .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
                .filter_map(|ask| ask["@type"].as_str().map(str::to_string))
                .collect()
        })
    }

    /// Wait out the typing pause on the test clock.
    pub(super) fn pause(&mut self) {
        self.vcx.executor().advance_clock(Duration::from_secs(1));
        self.frame();
    }

    pub(super) fn type_into(&mut self, field: &'static str, text: &str) {
        self.click(field);
        self.vcx.simulate_input(text);
        self.frame();
        self.pause();
    }
}

#[gpui_kit::test]
fn remove_from_group_asks_over_the_members_box(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.member_menu("Remove from Group");
    assert_eq!(rig.shown(), Some("GroupConfirm"));
    rig.vcx.simulate_keystrokes("escape");
    rig.frame();
    assert_eq!(rig.shown(), Some("Member"), "the list comes back");
}

#[gpui_kit::test]
fn add_member_tag_opens_over_the_members_box(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.member_menu("Add member tag");
    assert_eq!(rig.shown(), Some("Username"), "the tag box");
    rig.vcx.simulate_keystrokes("escape");
    rig.frame();
    assert_eq!(rig.shown(), Some("Member"));
}

#[gpui_kit::test]
fn mention_closes_every_box_over_the_chat(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.member_menu("Mention");
    assert_eq!(rig.shown(), None, "Edit group no longer covers the chat");
}

#[gpui_kit::test]
fn search_messages_closes_every_box_over_the_chat(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.member_menu("Search messages");
    assert_eq!(rig.shown(), None);
    assert!(!rig.sent("searchChatMessages").is_empty());
}

#[gpui_kit::test]
fn a_member_row_opens_the_rights_box(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.members();
    rig.click_label("Ada");
    assert_eq!(rig.shown(), Some("Restrict"), "a member you may restrict");
    rig.vcx.simulate_keystrokes("escape");
    rig.frame();
    rig.click_label("Bob");
    assert_eq!(
        rig.shown(),
        Some("AdminRights"),
        "an administrator you may edit"
    );
}

#[gpui_kit::test]
fn an_administrator_row_opens_its_rights(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    rig.answer_admins(&[BOB]);
    rig.click_label("Bob");
    assert_eq!(rig.shown(), Some("AdminRights"));
}

/// The report's screenshot: the row says 5, the window shows nothing.
#[gpui_kit::test]
fn a_moderator_sees_the_administrators(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Moderator);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    assert!(
        !rig.sent("getSupergroupMembers").is_empty(),
        "the list is asked for"
    );
    rig.answer_admins(&[BOB]);
    assert!(rig.labelled("Bob"), "the administrator is listed");
    assert!(!rig.has("admin-promote-open"), "no Add without the right");
    assert!(!rig.has(gpui_kit::SharedString::from("admin-edit-6")));
}

#[gpui_kit::test]
fn a_refused_administrators_list_says_so_and_retries(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Moderator);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    rig.answer(
        "getSupergroupMembers",
        json!({"@type": "error", "code": 400, "message": "CHAT_ADMIN_REQUIRED"}),
    );
    let before = rig.sent("getSupergroupMembers").len();
    rig.click("admin-list-retry");
    assert_eq!(rig.sent("getSupergroupMembers").len(), before + 1);
}

#[gpui_kit::test]
fn opening_the_administrators_again_asks_again(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    rig.answer_admins(&[BOB]);
    rig.click("b7-close");
    let before = rig.sent("getSupergroupMembers").len();
    rig.click("g1-administrators");
    assert_eq!(rig.sent("getSupergroupMembers").len(), before + 1);
}

#[gpui_kit::test]
fn the_administrators_window_searches_admins_and_members(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    rig.answer_admins(&[BOB]);
    rig.type_into("admin-search-field", "cyr");
    let ask = rig.sent("getSupergroupMembers").pop().expect("a search");
    assert_eq!(ask["filter"]["@type"], "supergroupMembersFilterSearch");
    assert_eq!(ask["filter"]["query"], "cyr");
    rig.answer(
        "getSupergroupMembers",
        json!({"@type": "chatMembers", "total_count": 1, "members": [member(CY)]}),
    );
    assert!(rig.labelled("Cy"), "the member found");
    assert!(!rig.labelled("Bob"), "an administrator who does not match");
    rig.click_label("Cy");
    assert_eq!(rig.shown(), Some("AdminPromote"), "appoint the one found");
}

#[gpui_kit::test]
fn the_admins_tab_search_narrows_the_list(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.members();
    rig.click_label("Admins");
    rig.answer(
        "getSupergroupMembers",
        json!({"@type": "chatMembers", "total_count": 2, "members": [admin(ADA), admin(BOB)]}),
    );
    rig.type_into("g1-member-search-field", "bobb");
    assert!(rig.labelled("Bob"), "found by username");
    assert!(!rig.labelled("Ada"));
}

#[gpui_kit::test]
fn typing_searches_the_members(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.members();
    rig.type_into("g1-member-search-field", "cy");
    let ask = rig.sent("getSupergroupMembers").pop().expect("a search");
    assert_eq!(ask["filter"]["query"], "cy");
}

#[gpui_kit::test]
fn a_basic_groups_members_can_be_searched(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.basic_group();
    rig.edit_group(BASIC);
    rig.answer(
        "getBasicGroupFullInfo",
        json!({"@type": "basicGroupFullInfo", "description": "",
            "members": [member(ADA), member(CY)]}),
    );
    rig.click("g1-open-members");
    rig.type_into("g1-member-search-field", "cyr");
    assert!(rig.labelled("Cy"));
    assert!(!rig.labelled("Ada"));
}

#[gpui_kit::test]
fn a_basic_group_can_pick_a_new_administrator(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.basic_group();
    rig.edit_group(BASIC);
    rig.answer(
        "getBasicGroupFullInfo",
        json!({"@type": "basicGroupFullInfo", "description": "", "members": [member(ADA)]}),
    );
    rig.click("g1-administrators");
    rig.answer(
        "getChatAdministrators",
        json!({"@type": "chatAdministrators", "administrators": []}),
    );
    rig.click("admin-promote-open");
    assert!(rig.labelled("Ada"), "the group's members are offered");
}

#[gpui_kit::test]
fn a_refused_anti_spam_change_is_reported(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g2-toggle-anti-spam");
    rig.answer(
        "toggleSupergroupHasAggressiveAntiSpamEnabled",
        json!({"@type": "error", "code": 400, "message": "CHAT_NOT_MODIFIED"}),
    );
    rig.app.read_with(&rig.vcx, |app, _| {
        assert!(app.connection.status_note().contains("400"));
    });
}

/// After handing the group over, the old owner's rows go.
#[gpui_kit::test]
fn a_former_owner_is_not_shown_owner_rows(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    assert!(rig.has("g1-transfer-ownership"));
    rig.supergroup(
        json!({"@type": "chatMemberStatusAdministrator", "can_be_edited": false,
        "rights": {"@type": "chatAdministratorRights", "can_change_info": true}}),
    );
    assert!(!rig.has("g1-transfer-ownership"));
}
