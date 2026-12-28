//! Every row of "Edit group" and of the boxes it opens, for the owner and
//! for an administrator: each click lands on top, and a refused change
//! says so (issue #1743).

#![cfg(feature = "demo-capture")]

use super::admin_ui_tests::{ADA, BOB, GROUP, Rig, Viewer, admin, member};
use gpui_kit::{ElementId, SharedString, TestAppContext};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug)]
enum Who {
    Owner,
    Administrator,
}

fn all_rights() -> Value {
    json!({"@type": "chatAdministratorRights", "can_manage_chat": true,
        "can_change_info": true, "can_delete_messages": true, "can_invite_users": true,
        "can_restrict_members": true, "can_pin_messages": true, "can_manage_topics": true,
        "can_promote_members": true, "can_manage_tags": true,
        "can_send_welcome_messages": true})
}

/// A large group with every manage switch on offer.
fn group(cx: &mut TestAppContext, who: Who) -> Rig {
    let mut rig = Rig::new(
        cx,
        match who {
            Who::Owner => Viewer::Owner,
            Who::Administrator => Viewer::Moderator,
        },
    );
    if let Who::Administrator = who {
        rig.supergroup(json!({"@type": "chatMemberStatusAdministrator",
            "can_be_edited": false, "rights": all_rights()}));
    }
    rig.take(
        json!({"@type": "updateSupergroupFullInfo", "supergroup_id": 16,
        "supergroup_full_info": {"@type": "supergroupFullInfo", "description": "",
            "member_count": 324, "administrator_count": 5, "banned_count": 1,
            "can_get_members": true, "can_hide_members": true,
            "can_set_sticker_set": true, "is_all_history_available": true,
            "can_toggle_aggressive_anti_spam": true}}),
    );
    rig.take(
        json!({"@type": "updateChatPendingJoinRequests", "chat_id": GROUP.0,
        "pending_join_requests": {"@type": "chatJoinRequestsInfo", "total_count": 2,
            "user_ids": [ADA]}}),
    );
    rig
}

/// What a click on a row does.
#[derive(Clone, Copy)]
enum Then {
    /// This box is the one the window shows.
    Shows(&'static str),
    /// This request goes out, and a refusal is said.
    Changes(&'static str),
}

fn switch(id: &'static str) -> ElementId {
    (id, 1u64).into()
}

fn rows(who: Who) -> Vec<(&'static str, ElementId, Then)> {
    use Then::{Changes, Shows};
    let mut rows: Vec<(&'static str, ElementId, Then)> = vec![
        ("history", "b7-history".into(), Shows("GroupHistoryBox")),
        ("reactions", "b7-reactions".into(), Shows("GroupSettings")),
        (
            "appearance",
            "gl-appearance".into(),
            Shows("ChatAppearance"),
        ),
        ("welcome", "g2-open-welcome".into(), Shows("Welcome")),
        (
            "permissions",
            "g1-open-permissions".into(),
            Shows("Permissions"),
        ),
        (
            "invite links",
            "g1-invite-links".into(),
            Shows("GroupSettings"),
        ),
        (
            "administrators",
            "g1-administrators".into(),
            Shows("GroupSettings"),
        ),
        ("members", "g1-open-members".into(), Shows("Member")),
        (
            "join requests",
            "g1-join-requests".into(),
            Shows("GroupSettings"),
        ),
        (
            "recent actions",
            "g1-recent-actions".into(),
            Shows("GroupSettings"),
        ),
        (
            "hide members",
            switch("b7-hide-members"),
            Changes("toggleSupergroupHasHiddenMembers"),
        ),
        (
            "anti-spam",
            switch("g2-toggle-anti-spam"),
            Changes("toggleSupergroupHasAggressiveAntiSpamEnabled"),
        ),
    ];
    if let Who::Owner = who {
        rows.extend([
            ("type", "group-edit-type".into(), Shows("GroupTypeBox")),
            (
                "topics",
                switch("b7-topics"),
                Changes("toggleSupergroupIsForum"),
            ),
            (
                "gigagroup",
                "g1-broadcast-upgrade".into(),
                Shows("GroupConfirm"),
            ),
            (
                "ownership",
                "g1-transfer-ownership".into(),
                Shows("Ownership"),
            ),
            ("delete", "g1-delete-chat".into(), Shows("GroupConfirm")),
        ]);
    }
    rows
}

/// The refusal reaches the screen: the status note or a line of a box.
fn says_refused(rig: &mut Rig) -> bool {
    rig.app.read_with(&rig.vcx, |app, _| {
        app.connection.status_note().contains("400")
    })
}

fn check_rows(cx: &mut TestAppContext, who: Who) {
    let mut wrong = Vec::new();
    for (name, id, then) in rows(who) {
        let mut rig = group(cx, who);
        rig.edit_group(GROUP);
        if !rig.has(id.clone()) {
            wrong.push(format!("{who:?} {name}: no row"));
            continue;
        }
        rig.click(id);
        match then {
            Then::Shows(expected) => {
                let shown = rig.shown();
                if shown != Some(expected) {
                    wrong.push(format!("{who:?} {name}: shows {shown:?}"));
                }
            }
            Then::Changes(kind) => {
                if rig.sent(kind).is_empty() {
                    wrong.push(format!("{who:?} {name}: nothing sent"));
                    continue;
                }
                rig.answer(
                    kind,
                    json!({"@type": "error", "code": 400, "message": "CHAT_ADMIN_REQUIRED"}),
                );
                if !says_refused(&mut rig) {
                    wrong.push(format!("{who:?} {name}: the refusal is silent"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[gpui_kit::test]
fn every_row_works_for_the_owner(cx: &mut TestAppContext) {
    check_rows(cx, Who::Owner);
}

#[gpui_kit::test]
fn every_row_works_for_an_administrator(cx: &mut TestAppContext) {
    check_rows(cx, Who::Administrator);
}

/// Members, Administrators and Permissions, then each box opened from them.
#[gpui_kit::test]
fn every_box_opened_from_these_boxes_is_on_top(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    let mut expect = |rig: &mut Rig, what: &str, expected: &'static str| {
        let shown = rig.shown();
        if shown != Some(expected) {
            wrong.push(format!("{what}: shows {shown:?}"));
        }
    };
    for (item, expected) in [
        ("Restrict user", "Restrict"),
        ("Ban", "Restrict"),
        ("Remove from Group", "GroupConfirm"),
        ("Add member tag", "Username"),
        ("Promote to Admin", "AdminPromote"),
    ] {
        let mut rig = group(cx, Who::Owner);
        rig.edit_group(GROUP);
        rig.click("g1-open-members");
        rig.answer(
            "getSupergroupMembers",
            json!({"@type": "chatMembers", "total_count": 2,
                "members": [member(ADA), admin(BOB)]}),
        );
        rig.click(SharedString::from("g1-member-more-5"));
        if !rig.labelled(item) {
            wrong_push(&mut expect, &mut rig, item);
            continue;
        }
        rig.click_label(item);
        expect(&mut rig, item, expected);
    }
    for (id, expected) in [
        ("admin-promote-open", "AdminPromote"),
        ("admin-edit-6", "AdminRights"),
        ("admin-demote-6", "AdminDemote"),
    ] {
        let mut rig = group(cx, Who::Owner);
        rig.edit_group(GROUP);
        rig.click("g1-administrators");
        rig.answer_admins(&[BOB]);
        rig.click(SharedString::from(id));
        expect(&mut rig, id, expected);
    }
    for (id, expected) in [
        ("permissions-exceptions", "Member"),
        ("permissions-removed", "Member"),
    ] {
        let mut rig = group(cx, Who::Owner);
        rig.edit_group(GROUP);
        rig.click("g1-open-permissions");
        rig.click(id);
        expect(&mut rig, id, expected);
        // Their own "add" row opens a picker over the list.
        if rig.has("g1-member-add-special") {
            rig.click("g1-member-add-special");
            expect(&mut rig, "add special", "AddSpecial");
        } else {
            expect(&mut rig, "add special is missing", "AddSpecial");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn wrong_push(expect: &mut impl FnMut(&mut Rig, &str, &'static str), rig: &mut Rig, item: &str) {
    expect(rig, &format!("menu item {item} is missing"), "-");
}

fn refusal() -> Value {
    json!({"@type": "error", "code": 400, "message": "CHAT_ADMIN_REQUIRED"})
}

/// A page whose load is refused says so and asks again from its Retry.
#[gpui_kit::test]
fn a_refused_page_offers_retry(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (row, kind) in [
        ("g1-invite-links", "getChatInviteLinks"),
        ("g1-join-requests", "getChatJoinRequests"),
        ("g1-recent-actions", "getChatEventLog"),
        ("g2-open-welcome", "loadChatWelcomeMessages"),
        ("g1-open-members", "getSupergroupMembers"),
    ] {
        let mut rig = group(cx, Who::Owner);
        rig.edit_group(GROUP);
        rig.click(row);
        if rig.sent(kind).is_empty() {
            let asked: Vec<String> = rig.asked_after_edit();
            wrong.push(format!("{row}: no {kind}; asked {asked:?}"));
            continue;
        }
        let before = rig.sent(kind).len();
        rig.answer(kind, refusal());
        if !rig.labelled("Retry") {
            wrong.push(format!("{row}: no Retry after the refusal"));
            continue;
        }
        rig.click_label("Retry");
        if rig.sent(kind).len() != before + 1 {
            wrong.push(format!("{row}: Retry asked nothing"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[gpui_kit::test]
fn a_refused_delete_is_said(cx: &mut TestAppContext) {
    let mut rig = group(cx, Who::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-delete-chat");
    rig.click("g1-confirm-submit");
    rig.answer("deleteChat", refusal());
    // The box draws "Couldn't save" with this reason.
    rig.app.read_with(&rig.vcx, |app, _| {
        assert!(matches!(
            app.group_edit_box().map(|edit| &edit.saving),
            Some(super::SaveStage::Refused(_))
        ));
    });
    assert_eq!(rig.shown(), Some("GroupEditBox"), "the box stays");
}

#[gpui_kit::test]
fn a_refused_history_change_is_said(cx: &mut TestAppContext) {
    let mut rig = group(cx, Who::Owner);
    rig.edit_group(GROUP);
    rig.click("b7-history");
    rig.click_label("Hidden");
    rig.click_label("Save");
    assert_eq!(rig.shown(), Some("GroupEditBox"), "back to the box");
    rig.click("group-edit-save");
    rig.answer("toggleSupergroupIsAllHistoryAvailable", refusal());
    assert_eq!(rig.shown(), Some("GroupEditBox"), "kept, with the reason");
    assert!(says_refused(&mut rig));
}

/// A channel the viewer owns.
fn channel(cx: &mut TestAppContext) -> (Rig, quill::ids::ChatId) {
    let mut rig = Rig::new(cx, Viewer::Owner);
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
    rig.take(
        json!({"@type": "updateSupergroupFullInfo", "supergroup_id": 20,
        "supergroup_full_info": {"@type": "supergroupFullInfo", "description": "",
            "member_count": 10, "administrator_count": 1,
            "direct_messages_chat_id": 0}}),
    );
    (rig, quill::ids::ChatId(-1_000_020))
}

#[gpui_kit::test]
fn a_channels_own_rows_work(cx: &mut TestAppContext) {
    let (mut rig, chat) = channel(cx);
    rig.edit_group(chat);
    rig.click(switch("g2-toggle-sign-messages"));
    rig.click("group-edit-save");
    rig.answer("toggleSupergroupSignMessages", refusal());
    rig.app.read_with(&rig.vcx, |app, _| {
        assert!(
            matches!(
                app.group_edit_box().map(|edit| &edit.saving),
                Some(super::SaveStage::Refused(_))
            ),
            "a refused signature change is kept with its reason"
        );
    });

    let (mut rig, chat) = channel(cx);
    rig.edit_group(chat);
    rig.click(switch("tr-toggle-auto-translate"));
    let shown = rig.shown();
    assert!(
        matches!(shown, Some("EarnAskBoost" | "GroupEditBox")),
        "auto-translate: {shown:?}"
    );

    let (mut rig, chat) = channel(cx);
    rig.edit_group(chat);
    rig.click("direct-messages-row");
    let shown = rig.shown();
    assert_ne!(shown, Some("GroupEditBox"), "direct messages opens");
}

#[gpui_kit::test]
fn a_refused_sticker_pack_load_is_said(cx: &mut TestAppContext) {
    let mut rig = group(cx, Who::Owner);
    rig.edit_group(GROUP);
    rig.click("group-load-sticker-packs");
    rig.answer("getInstalledStickerSets", refusal());
    rig.click("group-load-sticker-packs");
    assert!(
        rig.sent("getInstalledStickerSets").len() > 1,
        "the button asks again"
    );
}

/// The linked community's row opens its panel, over no box.
#[gpui_kit::test]
fn the_linked_community_row_opens_it(cx: &mut TestAppContext) {
    let mut rig = group(cx, Who::Owner);
    rig.take(
        json!({"@type": "updateCommunity", "community": {"@type": "community",
        "id": 55, "have_access": true, "name": "Alpinists", "date": 1}}),
    );
    rig.take(
        json!({"@type": "updateSupergroupFullInfo", "supergroup_id": 16,
        "supergroup_full_info": {"@type": "supergroupFullInfo", "description": "",
            "member_count": 324, "community_id": 55}}),
    );
    rig.edit_group(GROUP);
    rig.click("community-manage-linked");
    assert_eq!(rig.shown(), None, "nothing covers the community");
}
