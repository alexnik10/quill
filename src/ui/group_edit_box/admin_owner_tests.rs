//! What differs between a test driver and the owner's real run
//! (issue #1743): late and unusual own-member status, late full info,
//! errors, a request still out, an upgrade, and the profile's entry.

#![cfg(feature = "demo-capture")]

use super::admin_ui_tests::{ADA, BASIC, BOB, GROUP, Rig, Viewer, member};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::json;

/// The owner's rows each open something.
fn owner_rows_work(rig: &mut Rig, wrong: &mut Vec<String>, case: &str) {
    if rig.shown() != Some("GroupEditBox") {
        wrong.push(format!("{case}: Edit group shows {:?}", rig.shown()));
        return;
    }
    for row in [
        "g1-administrators",
        "g1-open-members",
        "g1-open-permissions",
    ] {
        if !rig.has(row) {
            wrong.push(format!("{case}: no {row}"));
        }
    }
    if rig.has("g1-administrators") {
        rig.click("g1-administrators");
        rig.answer_admins(&[BOB]);
        if !rig.has("admin-promote-open") {
            wrong.push(format!("{case}: no Add administrator"));
        }
        if !rig.labelled("Bob") {
            wrong.push(format!("{case}: the administrators are not listed"));
        }
    }
}

#[gpui_kit::test]
fn unusual_owner_statuses_keep_the_rows(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (case, status) in [
        (
            "owner who left",
            json!({"@type": "chatMemberStatusCreator", "is_member": false}),
        ),
        (
            "anonymous owner",
            json!({"@type": "chatMemberStatusCreator", "is_member": true,
                "is_anonymous": true}),
        ),
    ] {
        let mut rig = Rig::new(cx, Viewer::Owner);
        rig.supergroup(status);
        rig.edit_group(GROUP);
        owner_rows_work(&mut rig, &mut wrong, case);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The box opens before TDLib said what the viewer is.
#[gpui_kit::test]
fn a_status_arriving_after_the_box_opened_fills_it(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    let mut rig = Rig::new(cx, Viewer::Moderator);
    rig.edit_group(GROUP);
    rig.supergroup(json!({"@type": "chatMemberStatusCreator", "is_member": true}));
    rig.take(
        json!({"@type": "updateSupergroupFullInfo", "supergroup_id": 16,
        "supergroup_full_info": {"@type": "supergroupFullInfo", "description": "",
            "member_count": 324, "administrator_count": 5, "can_get_members": true}}),
    );
    owner_rows_work(&mut rig, &mut wrong, "late status");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A members request is still out when the row is clicked again, and when
/// the other page asks.
#[gpui_kit::test]
fn a_request_still_out_swallows_no_click(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-open-members");
    rig.vcx.simulate_keystrokes("escape");
    rig.frame();
    rig.click("g1-open-members");
    assert_eq!(rig.shown(), Some("Member"), "opens again");
    rig.answer(
        "getSupergroupMembers",
        json!({"@type": "chatMembers", "total_count": 1, "members": [member(ADA)]}),
    );
    assert!(rig.labelled("Ada"));
    rig.vcx.simulate_keystrokes("escape");
    rig.frame();
    rig.click("g1-administrators");
    rig.click("b7-close");
    rig.click("g1-administrators");
    rig.answer_admins(&[BOB]);
    assert!(rig.labelled("Bob"), "the second ask is answered");
}

#[gpui_kit::test]
fn a_flood_wait_is_said_with_a_retry(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.edit_group(GROUP);
    rig.click("g1-administrators");
    let ask = rig.sent("getSupergroupMembers").len();
    rig.answer(
        "getSupergroupMembers",
        json!({"@type": "error", "code": 429, "message": "Too Many Requests: retry after 30"}),
    );
    // The driver may hold it for the wait itself; either way the page
    // does not claim to hold a list.
    let retry = rig.labelled("Retry");
    assert!(retry || rig.sent("getSupergroupMembers").len() > ask || rig.has("admin-list-refresh"));
    assert!(!rig.labelled("Bob"));
}

/// Another client upgrades the basic group: its boxes must not stay up
/// with rows the dead group refuses (tdesktop closes them on migration).
#[gpui_kit::test]
fn an_upgrade_from_elsewhere_closes_the_dead_groups_boxes(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for open in ["edit", "g1-open-members", "g1-administrators"] {
        let mut rig = Rig::new(cx, Viewer::Owner);
        rig.basic_group();
        rig.edit_group(BASIC);
        if open != "edit" {
            rig.click(open);
        }
        rig.take(
            json!({"@type": "updateBasicGroup", "basic_group": {"@type": "basicGroup",
            "id": 77, "member_count": 0, "is_active": false,
            "upgraded_to_supergroup_id": 99,
            "status": {"@type": "chatMemberStatusCreator", "is_member": true}}}),
        );
        if let Some(shown) = rig.shown() {
            wrong.push(format!("{open}: {shown} stays"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// "Manage" in the profile (the info panel's action row).
#[gpui_kit::test]
fn the_profiles_manage_entry_opens_working_rows(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.select_listed_chat(GROUP, window, cx);
    });
    rig.frame();
    rig.click("chat-info-toggle");
    if rig.has("info-panel-manage") {
        rig.click("info-panel-manage");
    } else {
        rig.click("group-manage");
    }
    owner_rows_work(&mut rig, &mut wrong, "from the profile");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A forum, with a topic open behind the box.
#[gpui_kit::test]
fn a_forum_with_a_topic_open_keeps_the_rows(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    let mut rig = Rig::new(cx, Viewer::Owner);
    rig.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": 16, "member_count": 324, "is_forum": true,
        "status": {"@type": "chatMemberStatusCreator", "is_member": true}}}),
    );
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.select_listed_chat(GROUP, window, cx);
        if let Some(live) = app.live.as_mut() {
            live.driver.session.select_topic(GROUP, 2);
        }
        cx.notify();
    });
    rig.frame();
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_group_edit_box(GROUP, window, cx);
    });
    rig.frame();
    owner_rows_work(&mut rig, &mut wrong, "forum topic");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// In a small window the boxes the rows open keep their buttons in view.
#[gpui_kit::test]
fn a_small_window_keeps_the_boxes_buttons_in_view(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (case, button) in [
        ("add administrator", "admin-box-submit"),
        ("permissions", "g1-permissions-submit"),
    ] {
        let mut rig = Rig::sized(cx, Viewer::Owner, (700., 480.));
        rig.app.update_in(&mut rig.vcx, |app, window, cx| {
            app.select_listed_chat(GROUP, window, cx);
            if case == "permissions" {
                app.open_permissions_dialog(GROUP, cx);
            } else {
                app.open_promote_picker(GROUP, window, cx);
            }
        });
        rig.frame();
        let inside = rig.vcx.update(|window, cx| {
            window.render_frame(cx);
            let view = window.viewport_size();
            window.try_find(button).is_some_and(|found| {
                let bounds = found.bounds();
                bounds.origin.y >= gpui_kit::px(0.)
                    && bounds.bottom() <= view.height
                    && bounds.right() <= view.width
            })
        });
        if !inside {
            wrong.push(format!("{case}: its button is out of the window"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
