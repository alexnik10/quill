//! The review of #1744: each finding through the real window.

#![cfg(feature = "demo-capture")]

use super::admin_ui_tests::{ADA, BASIC, BOB, CY, GROUP, Rig, Viewer, admin, member};
use gpui_kit::{SharedString, TestAppContext};
use serde_json::{Value, json};

fn members(list: Vec<Value>) -> Value {
    json!({"@type": "chatMembers", "total_count": list.len(), "members": list})
}

fn last_search(rig: &mut Rig) -> Option<Value> {
    rig.sent("getSupergroupMembers")
        .into_iter()
        .rfind(|ask| ask["filter"]["@type"] == "supergroupMembersFilterSearch")
}

fn searches(rig: &mut Rig) -> usize {
    rig.sent("getSupergroupMembers")
        .iter()
        .filter(|ask| ask["filter"]["@type"] == "supergroupMembersFilterSearch")
        .count()
}

/// Administrators, with Bob listed and "cyr" searched and answered.
fn searched_cyr(cx: &mut TestAppContext) -> Rig {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    rig.answer_admins(&[BOB]);
    rig.type_into("admin-search-field", "cyr");
    rig.answer("getSupergroupMembers", members(vec![member(CY)]));
    rig
}

#[gpui_kit::test]
fn the_admin_search_is_asked_again_after_a_promotion(cx: &mut TestAppContext) {
    let mut rig = searched_cyr(cx);
    rig.click_label("Cy");
    let before = searches(&mut rig);
    rig.click("admin-box-submit");
    rig.answer("setChatMemberStatus", json!({"@type": "ok"}));
    rig.frame();
    assert_eq!(searches(&mut rig), before + 1, "the changed list is asked");
    assert_eq!(
        last_search(&mut rig).expect("asked")["filter"]["query"],
        "cyr"
    );
}

#[gpui_kit::test]
fn a_basic_groups_admin_search_is_asked_again_after_a_promotion(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.basic_group();
    rig.edit_group(BASIC);
    let info = json!({"@type": "basicGroupFullInfo", "description": "",
        "members": [member(CY)]});
    rig.answer("getBasicGroupFullInfo", info);
    rig.click("g1-administrators");
    rig.answer(
        "getChatAdministrators",
        json!({"@type": "chatAdministrators", "administrators": []}),
    );
    rig.type_into("admin-search-field", "cyr");
    rig.click_label("Cy");
    let before = rig.sent("getBasicGroupFullInfo").len();
    rig.click("admin-box-submit");
    rig.answer("setChatMemberStatus", json!({"@type": "ok"}));
    rig.frame();
    assert_eq!(rig.sent("getBasicGroupFullInfo").len(), before + 1);
}

#[gpui_kit::test]
fn the_admin_search_comes_back_after_the_add_box_searched_something_else(cx: &mut TestAppContext) {
    let mut rig = searched_cyr(cx);
    rig.click_label("Cy");
    rig.vcx.simulate_input("ada");
    rig.frame();
    rig.pause();
    rig.answer("getSupergroupMembers", members(vec![member(ADA)]));
    rig.click("admin-box-cancel");
    let ask = last_search(&mut rig).expect("asked");
    assert_eq!(ask["filter"]["query"], "cyr", "the page's own text again");
    rig.answer("getSupergroupMembers", members(vec![member(CY)]));
    assert!(rig.labelled("Cy"));
}

#[gpui_kit::test]
fn supergroup_administrators_are_asked_of_the_server(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    let ask = rig.sent("getSupergroupMembers").pop().expect("asked");
    assert_eq!(
        ask["filter"]["@type"],
        "supergroupMembersFilterAdministrators"
    );
    assert!(rig.sent("getChatAdministrators").is_empty(), "not twice");
    rig.answer("getSupergroupMembers", members(vec![admin(BOB)]));
    assert!(rig.labelled("Bob"));
}

#[gpui_kit::test]
fn a_basic_group_has_no_rights_checkboxes(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.basic_group();
    rig.edit_group(BASIC);
    let info = json!({"@type": "basicGroupFullInfo", "description": "",
        "members": [member(ADA), admin(BOB)]});
    rig.answer("getBasicGroupFullInfo", info);
    rig.click("g1-administrators");
    rig.answer(
        "getChatAdministrators",
        json!({"@type": "chatAdministrators", "administrators": super::admin_ui_tests::admins()}),
    );
    rig.click("admin-promote-open");
    assert_eq!(rig.shown(), Some("AdminPromote"));
    assert!(!rig.has(SharedString::from("admin-right-0")), "add box");
    rig.click("admin-box-cancel");
    rig.click(SharedString::from("admin-edit-6"));
    rig.answer("getChatMember", admin(BOB));
    assert_eq!(rig.shown(), Some("AdminRights"));
    assert!(
        !rig.has(SharedString::from("admin-edit-right-0")),
        "edit box"
    );
}

/// The rights a non-owner holds: everything a promotion may hand out.
fn some_rights() -> Value {
    json!({"@type": "chatMemberStatusAdministrator", "can_be_edited": false,
        "rights": {"@type": "chatAdministratorRights", "can_promote_members": true,
            "can_restrict_members": true, "can_change_info": true,
            "can_invite_users": true}})
}

#[gpui_kit::test]
fn a_new_administrator_gets_no_more_than_the_viewer_holds(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Moderator);
    rig.supergroup(some_rights());
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    rig.answer_admins(&[BOB]);
    rig.click("admin-promote-open");
    rig.answer("getSupergroupMembers", members(vec![member(CY)]));
    rig.click(SharedString::from("admin-promote-member-7"));
    // A right the viewer lacks cannot be ticked.
    rig.click(SharedString::from("admin-right-2"));
    rig.click("admin-box-submit");
    let sent = rig.sent("setChatMemberStatus").pop().expect("promoted");
    let rights = &sent["status"]["rights"];
    assert_eq!(rights["can_restrict_members"], true);
    assert_eq!(rights["can_promote_members"], true);
    for lacked in [
        "can_post_messages",
        "can_delete_messages",
        "can_pin_messages",
        "can_manage_video_chats",
        "is_anonymous",
    ] {
        assert_eq!(rights[lacked], false, "{lacked}");
    }
}

#[gpui_kit::test]
fn a_person_picked_during_the_typing_pause_stays_picked(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    rig.answer_admins(&[BOB]);
    rig.click("admin-promote-open");
    rig.answer(
        "getSupergroupMembers",
        members(vec![member(ADA), member(CY)]),
    );
    rig.vcx.simulate_input("c");
    rig.frame();
    rig.click(SharedString::from("admin-promote-member-5"));
    rig.pause();
    rig.answer("getSupergroupMembers", members(vec![member(CY)]));
    rig.click("admin-box-submit");
    let sent = rig.sent("setChatMemberStatus").pop().expect("promoted");
    assert_eq!(sent["member_id"]["user_id"], ADA);
}

/// Whether the viewer may (manage administrators, invite) in `chat`.
fn may(rig: &mut Rig, chat: quill::ids::ChatId) -> (bool, bool) {
    rig.app.read_with(&rig.vcx, |app, _| {
        let session = &app.live.as_ref().expect("live").driver.session;
        (
            session.chat_can_manage_admins(chat),
            session.chat_can_invite_users(chat),
        )
    })
}

#[gpui_kit::test]
fn a_reduced_or_lost_administrator_right_takes_effect(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Moderator);
    rig.take(json!({"@type": "updateOption", "name": "my_id",
        "value": {"@type": "optionValueInteger", "value": "1"}}));
    rig.supergroup(some_rights());
    rig.edit_group(GROUP);
    // The own member record, when opening the chat asks for it.
    if !rig.sent("getChatMember").is_empty() {
        rig.answer(
            "getChatMember",
            json!({"@type": "chatMember",
                "member_id": {"@type": "messageSenderUser", "user_id": 1},
                "tag": "", "status": some_rights()}),
        );
    }
    assert_eq!(may(&mut rig, GROUP), (true, true));
    rig.supergroup(
        json!({"@type": "chatMemberStatusAdministrator", "can_be_edited": false,
        "rights": {"@type": "chatAdministratorRights", "can_change_info": true}}),
    );
    assert_eq!(may(&mut rig, GROUP), (false, false), "rights reduced");
    rig.supergroup(some_rights());
    assert_eq!(may(&mut rig, GROUP), (true, true), "given back");
    rig.supergroup(json!({"@type": "chatMemberStatusMember"}));
    assert_eq!(may(&mut rig, GROUP), (false, false), "demoted");
}

#[gpui_kit::test]
fn a_basic_group_owner_has_the_invite_links_row(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.basic_group();
    rig.edit_group(BASIC);
    assert!(rig.has("g1-invite-links"));
}

/// A channel the viewer administers with the invite right, known only from
/// `updateSupergroup`.
fn channel(rig: &mut Rig, status: Value) -> quill::ids::ChatId {
    rig.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": 20, "member_count": 10, "is_channel": true, "status": status}}),
    );
    rig.take(json!({"@type": "updateNewChat", "chat": {"@type": "chat",
        "id": -1_000_020, "title": "News", "unread_count": 0,
        "type": {"@type": "chatTypeSupergroup", "supergroup_id": 20, "is_channel": true},
        "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
            "order": "7", "is_pinned": false}]}}));
    quill::ids::ChatId(-1_000_020)
}

#[gpui_kit::test]
fn a_channel_administrator_with_the_invite_right_has_the_row(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    let chat = channel(&mut rig, some_rights());
    rig.edit_group(chat);
    assert!(rig.has("g1-invite-links"));
}

#[gpui_kit::test]
fn a_former_channel_owner_keeps_the_invite_links_row(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    let chat = channel(
        &mut rig,
        json!({"@type": "chatMemberStatusCreator", "is_member": true}),
    );
    channel(&mut rig, some_rights());
    rig.edit_group(chat);
    assert!(rig.has("g1-invite-links"));
}

/// The name typed into "Edit group" and not saved yet.
fn typed_title(rig: &mut Rig) -> Option<String> {
    rig.app.read_with(&rig.vcx, |app, cx| {
        app.group_edit_box()
            .map(|edit| edit.title_input.read(cx).value().to_string())
    })
}

fn retitle(rig: &mut Rig) {
    rig.edit_group(GROUP);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        if let Some(edit) = app.admin.group_edit_box.as_mut() {
            edit.title_input
                .update(cx, |input, cx| input.set_value("Climbers", window, cx));
        }
    });
    rig.frame();
}

fn open_members(rig: &mut Rig) {
    rig.click("g1-open-members");
    rig.answer(
        "getSupergroupMembers",
        members(vec![member(ADA), admin(BOB)]),
    );
}

/// tdesktop shows the profile over the boxes; closing it gives them back.
#[gpui_kit::test]
fn a_profile_opened_from_the_members_keeps_the_typed_name(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Moderator);
    retitle(&mut rig);
    rig.click("g1-open-members");
    // An administrator this viewer may neither edit nor restrict.
    let mut fixed = admin(BOB);
    fixed["status"]["can_be_edited"] = json!(false);
    rig.answer("getSupergroupMembers", members(vec![member(ADA), fixed]));
    rig.click_label("Bob");
    assert_eq!(rig.shown(), None, "the profile is not covered");
    assert!(
        rig.app
            .read_with(&rig.vcx, |app, _| app.profile_modal_active())
    );
    rig.vcx.simulate_keystrokes("escape");
    rig.frame();
    assert_eq!(rig.shown(), Some("Member"), "the list is back");
    rig.vcx.simulate_keystrokes("escape");
    rig.frame();
    assert_eq!(typed_title(&mut rig).as_deref(), Some("Climbers"));
}

#[gpui_kit::test]
fn mention_asks_before_dropping_a_typed_name(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    retitle(&mut rig);
    open_members(&mut rig);
    rig.click(SharedString::from("g1-member-more-5"));
    rig.click_label("Mention");
    assert_eq!(rig.shown(), Some("GroupConfirm"), "asked first");
    rig.click("g1-confirm-cancel");
    rig.vcx.simulate_keystrokes("escape");
    rig.frame();
    assert_eq!(typed_title(&mut rig).as_deref(), Some("Climbers"), "kept");

    open_members(&mut rig);
    rig.click(SharedString::from("g1-member-more-5"));
    rig.click_label("Mention");
    rig.click("g1-confirm-submit");
    assert_eq!(rig.shown(), None, "discarded on request");
}
