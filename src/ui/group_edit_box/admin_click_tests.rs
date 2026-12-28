//! Clicks that were dropped without a word, from the comparison with
//! Telegram Desktop and TDLib (issue #1743).

#![cfg(feature = "demo-capture")]

use super::admin_ui_tests::{BASIC, BOB, CY, GROUP, Rig, Viewer, member};
use crate::ui::status_note::NoteKind;
use gpui_kit::{SharedString, TestAppContext};
use serde_json::{Value, json};

fn refusal() -> Value {
    json!({"@type": "error", "code": 400, "message": "CHAT_ADMIN_REQUIRED"})
}

/// The note on screen, if it is one the person sees (a toast).
fn said(rig: &mut Rig) -> Option<String> {
    rig.app.read_with(&rig.vcx, |app, _| {
        let note = app.connection.toasts.note();
        (note.kind() != NoteKind::Silent && !note.is_empty()).then(|| note.text().to_string())
    })
}

/// A click on `id` does nothing at all, as on a disabled button.
fn inert(rig: &mut Rig, id: &'static str) -> bool {
    let note = |rig: &mut Rig| {
        rig.app
            .read_with(&rig.vcx, |app, _| app.connection.status_note().to_string())
    };
    let (sent, before) = (rig.asked_after_edit().len(), note(rig));
    rig.click(id);
    rig.asked_after_edit().len() == sent && note(rig) == before
}

fn picked(rig: &mut Rig) -> Vec<i64> {
    rig.app.read_with(&rig.vcx, |app, _| {
        app.admin
            .member_dialog
            .as_ref()
            .map(|dialog| dialog.add_selected.clone())
            .unwrap_or_default()
    })
}

fn open_add(rig: &mut Rig) {
    rig.members();
    rig.click("g1-add-toggle");
}

#[gpui_kit::test]
fn add_members_asks_for_contacts_and_says_where_it_is(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    open_add(&mut rig);
    assert_eq!(rig.sent("getContacts").len(), 1, "the contacts are asked");
    assert!(rig.has("g1-add-loading"));
    rig.answer("getContacts", refusal());
    assert!(rig.has("g1-add-failed-contacts"));
    rig.click("g1-add-contacts-retry");
    assert_eq!(rig.sent("getContacts").len(), 2, "Retry asks again");
    rig.answer(
        "getContacts",
        json!({"@type": "users", "total_count": 0, "user_ids": []}),
    );
    assert!(rig.has("g1-add-none"), "none found is said");
    assert!(inert(&mut rig, "g1-add-submit"), "nobody picked");
}

#[gpui_kit::test]
fn a_second_add_keeps_the_picked_people(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    open_add(&mut rig);
    rig.answer(
        "getContacts",
        json!({"@type": "users", "total_count": 2, "user_ids": [BOB, CY]}),
    );
    rig.click(SharedString::from("g1-add-toggle-7"));
    rig.click("g1-add-submit");
    assert_eq!(rig.sent("addChatMembers").len(), 1);
    // The first add is not answered yet: the second cannot go.
    rig.click(SharedString::from("g1-add-toggle-6"));
    rig.click("g1-add-submit");
    assert_eq!(rig.sent("addChatMembers").len(), 1);
    assert_eq!(picked(&mut rig), vec![BOB], "kept to try again");
    assert!(said(&mut rig).is_some(), "and said");
}

/// A channel of the viewer's, on its Discussion page, offered the basic
/// group.
fn discussion(cx: &mut TestAppContext) -> Rig {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.basic_group();
    rig.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": 20, "member_count": 10, "is_channel": true,
        "status": {"@type": "chatMemberStatusCreator", "is_member": true}}}),
    );
    rig.take(json!({"@type": "updateNewChat", "chat": {"@type": "chat",
        "id": -1_000_020, "title": "News", "unread_count": 0,
        "type": {"@type": "chatTypeSupergroup", "supergroup_id": 20, "is_channel": true},
        "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
            "order": "7", "is_pinned": false}]}}));
    rig.edit_group(quill::ids::ChatId(-1_000_020));
    rig.click("b7-discussion");
    rig.answer(
        "getSuitableDiscussionChats",
        json!({"@type": "chats", "total_count": 1, "chat_ids": [BASIC.0]}),
    );
    rig.click(("b7-discussion-choice", BASIC.0.unsigned_abs()));
    rig
}

/// TDLib upgrades the basic group into supergroup 99.
fn upgraded(rig: &mut Rig) {
    rig.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": 99, "member_count": 3,
        "status": {"@type": "chatMemberStatusCreator", "is_member": true}}}),
    );
    let chat = json!({"@type": "chat", "id": -1_000_099, "title": "Family",
        "unread_count": 0,
        "type": {"@type": "chatTypeSupergroup", "supergroup_id": 99, "is_channel": false},
        "positions": []});
    rig.take(json!({"@type": "updateNewChat", "chat": chat}));
    rig.answer("upgradeBasicGroupChatToSupergroupChat", chat);
}

#[gpui_kit::test]
fn a_basic_group_is_upgraded_then_linked_after_asking(cx: &mut TestAppContext) {
    let mut rig = discussion(cx);
    assert!(
        rig.sent("upgradeBasicGroupChatToSupergroupChat").is_empty(),
        "asked first"
    );
    rig.click("b7-link-upgrade-confirm");
    assert_eq!(rig.sent("upgradeBasicGroupChatToSupergroupChat").len(), 1);
    upgraded(&mut rig);
    rig.answer(
        "toggleSupergroupIsAllHistoryAvailable",
        json!({"@type": "ok"}),
    );
    let link = rig.sent("setChatDiscussionGroup").pop().expect("linked");
    assert_eq!(link["discussion_chat_id"], -1_000_099);
    rig.answer("setChatDiscussionGroup", refusal());
    assert!(said(&mut rig).is_some_and(|note| note.contains("400")));
}

#[gpui_kit::test]
fn a_refused_upgrade_for_a_discussion_is_said(cx: &mut TestAppContext) {
    let mut rig = discussion(cx);
    rig.click("b7-link-upgrade-confirm");
    rig.answer("upgradeBasicGroupChatToSupergroupChat", refusal());
    assert!(said(&mut rig).is_some_and(|note| note.contains("400")));
    assert!(rig.sent("setChatDiscussionGroup").is_empty());
}

/// A second click while the first is out sends nothing, and says so
/// instead of nothing, or of claiming it was done.
#[gpui_kit::test]
fn a_click_the_driver_does_not_send_is_said(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g2-toggle-anti-spam");
    rig.click("g2-toggle-anti-spam");
    assert_eq!(
        rig.sent("toggleSupergroupHasAggressiveAntiSpamEnabled")
            .len(),
        1
    );
    let note = said(&mut rig).expect("a visible note");
    assert!(note.contains("already"), "{note}");

    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.take(
        json!({"@type": "updateChatPendingJoinRequests", "chat_id": GROUP.0,
        "pending_join_requests": {"@type": "chatJoinRequestsInfo", "total_count": 1,
            "user_ids": [CY]}}),
    );
    rig.edit_group(GROUP);
    rig.click("g1-join-requests");
    rig.answer(
        "getChatJoinRequests",
        json!({"@type": "chatJoinRequests", "total_count": 1, "requests": [
            {"@type": "chatJoinRequest", "user_id": CY, "date": 1, "bio": ""}]}),
    );
    rig.click(SharedString::from("join-request-approve-7"));
    rig.click(SharedString::from("join-request-approve-7"));
    assert_eq!(rig.sent("processChatJoinRequest").len(), 1);
    assert!(said(&mut rig).is_some(), "join request");
}

/// Both halves of a locked permission row say why, the switch too.
#[gpui_kit::test]
fn a_locked_permission_switch_says_why(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    // A public group: pinning is off for everyone.
    rig.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": 16, "member_count": 324,
        "usernames": {"@type": "usernames", "active_usernames": ["hikers"],
            "disabled_usernames": [], "editable_username": "hikers",
            "collectible_usernames": []},
        "status": {"@type": "chatMemberStatusCreator", "is_member": true}}}),
    );
    rig.edit_group(GROUP);
    rig.click("g1-open-permissions");
    rig.click(SharedString::from("permission-pin-messages-switch"));
    let hint = rig.app.read_with(&rig.vcx, |app, _| {
        app.admin
            .permissions_dialog
            .as_ref()
            .and_then(|dialog| dialog.lock_hint)
    });
    assert!(hint.is_some(), "the reason shows");
}

#[gpui_kit::test]
fn a_locked_topics_switch_says_why(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.take(
        json!({"@type": "updateSupergroupFullInfo", "supergroup_id": 16,
        "supergroup_full_info": {"@type": "supergroupFullInfo", "description": "",
            "member_count": 5}}),
    );
    rig.edit_group(GROUP);
    rig.click(("b7-topics", 1u64));
    assert!(rig.sent("toggleSupergroupIsForum").is_empty());
    let note = said(&mut rig).expect("a visible note");
    assert!(note.contains("members"), "{note}");
}

/// While a change is being saved the switches look busy and answer.
#[gpui_kit::test]
fn a_busy_switch_says_it_is_saving(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.take(
        json!({"@type": "updateSupergroupFullInfo", "supergroup_id": 16,
        "supergroup_full_info": {"@type": "supergroupFullInfo", "description": "",
            "member_count": 324, "can_hide_members": true}}),
    );
    rig.edit_group(GROUP);
    rig.click(("b7-hide-members", 1u64));
    rig.click(("b7-hide-members", 1u64));
    assert_eq!(rig.sent("toggleSupergroupHasHiddenMembers").len(), 1);
    assert!(rig.has("b7-hide-members-busy"));
    assert!(said(&mut rig).is_some());
}

fn edit_rights(cx: &mut TestAppContext) -> Rig {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    rig.answer_admins(&[BOB]);
    rig.click(SharedString::from("admin-edit-6"));
    rig
}

#[gpui_kit::test]
fn save_waits_for_the_rights_and_a_failure_offers_retry(cx: &mut TestAppContext) {
    let mut rig = edit_rights(cx);
    assert!(inert(&mut rig, "admin-box-submit"), "still loading");
    rig.answer("getChatMember", refusal());
    assert!(inert(&mut rig, "admin-box-submit"), "failed");
    let before = rig.sent("getChatMember").len();
    rig.click("admin-rights-retry");
    assert_eq!(rig.sent("getChatMember").len(), before + 1);
    let mut bob = member(BOB);
    bob["status"] = json!({"@type": "chatMemberStatusAdministrator", "can_be_edited": true,
        "rights": {"@type": "chatAdministratorRights", "can_delete_messages": true}});
    rig.answer("getChatMember", bob);
    rig.click("admin-box-submit");
    assert_eq!(
        rig.sent("setChatMemberStatus").len(),
        1,
        "saves once loaded"
    );
}

/// What the server's search returns is listed even before the person's
/// record arrived: those lists are not filtered again here.
#[gpui_kit::test]
fn a_searched_person_with_no_record_yet_is_listed(cx: &mut TestAppContext) {
    let unknown = json!({"@type": "chatMembers", "total_count": 1, "members": [member(999)]});
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.members();
    rig.type_into("g1-member-search-field", "zz");
    rig.answer("getSupergroupMembers", unknown.clone());
    assert!(rig.has(SharedString::from("g1-member-more-999")), "Members");

    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    rig.answer_admins(&[BOB]);
    rig.type_into("admin-search-field", "zz");
    rig.answer("getSupergroupMembers", unknown);
    assert!(rig.has(("admin-found", 999u64)), "Administrators");
}

/// A tap with no mouse move before it (touch, pen): the point asked about
/// decides, so a row in a box is not the title bar or the backdrop behind.
#[gpui_kit::test]
fn the_window_control_hit_test_answers_for_the_asked_point(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{WindowControlArea, point, px};
    let mut rig = Rig::new(cx, Viewer::Owner);
    let (title_bar, backdrop) = (point(px(600.), px(12.)), point(px(20.), px(700.)));
    let at = |rig: &mut Rig, asked| {
        rig.vcx.update(|window, cx| {
            window.render_frame(cx);
            window.window_control_area_at(Some(asked))
        })
    };
    assert_eq!(at(&mut rig, title_bar), Some(WindowControlArea::Drag));
    rig.edit_group(GROUP);
    let row = rig.vcx.update(|window, cx| {
        window.render_frame(cx);
        window.find("g1-administrators").bounds().center()
    });
    // What was answered before: the last mouse position, over the backdrop.
    let last = rig
        .vcx
        .update(|window, _| window.window_control_area_at(None));
    assert_eq!(last, Some(WindowControlArea::Drag));
    assert_eq!(at(&mut rig, row), None, "a row in the box");
    assert_eq!(
        at(&mut rig, backdrop),
        Some(WindowControlArea::Drag),
        "the backdrop still drags"
    );
}

/// A restricted member's limits follow every change: `updateSupergroup`
/// carries the whole current status.
#[gpui_kit::test]
fn a_restricted_members_new_limits_take_effect(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    let restricted = |photos: bool, until: i32| {
        json!({"@type": "chatMemberStatusRestricted", "is_member": true,
            "restricted_until_date": until,
            "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true,
                "can_send_photos": photos}})
    };
    let limits = |rig: &mut Rig| {
        rig.app.read_with(&rig.vcx, |app, _| {
            app.session()
                .and_then(|s| s.chats.get(&GROUP.0))
                .and_then(|chat| chat.restriction())
                .map(|r| (r.permissions.can_send_photos, r.until_date))
        })
    };
    rig.supergroup(restricted(true, 100));
    assert_eq!(limits(&mut rig), Some((true, 100)));
    rig.supergroup(restricted(false, 200));
    assert_eq!(limits(&mut rig), Some((false, 200)));
}

/// A Save that upgraded the group first: the boxes are gone by the time a
/// later step is refused, so the refusal is a toast.
#[gpui_kit::test]
fn a_step_refused_after_the_upgrade_is_said(cx: &mut TestAppContext) {
    use quill::group_info_edit::GroupInfoEdit;
    use quill::group_type::GroupTypeEdit;
    use quill::permissions_box::PermissionsSave;

    // "Edit group" Save: a new name that goes after the upgrade.
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.basic_group();
    rig.edit_group(BASIC);
    rig.app.update(&mut rig.vcx, |app, _| {
        let driver = &mut app.live.as_mut().expect("live").driver;
        driver
            .save_group_type(
                BASIC,
                &[GroupTypeEdit::Upgrade],
                &[GroupInfoEdit::Title("Climbers".into())],
            )
            .expect("sent");
    });
    upgraded(&mut rig);
    rig.answer("setChatTitle", refusal());
    assert!(
        said(&mut rig).is_some_and(|note| note.contains("400")),
        "name"
    );

    // Permissions Save with a slow mode, which needs a supergroup.
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.basic_group();
    rig.app.update(&mut rig.vcx, |app, _| {
        let driver = &mut app.live.as_mut().expect("live").driver;
        let save = PermissionsSave::new(Default::default(), 30, 0);
        driver.save_permissions_box(BASIC, save).expect("sent");
    });
    upgraded(&mut rig);
    rig.answer("setChatSlowModeDelay", refusal());
    assert!(
        said(&mut rig).is_some_and(|note| note.contains("400")),
        "slow mode"
    );
}
