//! An edit whose chat the view left.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use crate::ui::message_rig_tests::*;
use crate::ui::task_rig_tests::*;
use gpui_kit::TestAppContext;
use serde_json::json;

/// An edit half-done outlives a look at another chat.
#[gpui_kit::test]
fn an_edit_is_still_there_after_a_chat_switch(cx: &mut TestAppContext) {
    let mut rig = group(cx);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        let edit = app
            .session()
            .and_then(|session| session.last_editable_message(GROUP))
            .expect("an own message");
        app.begin_edit(edit, window, cx);
    });
    frames(&mut rig.vcx);
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, " and better");
    rig.open(CHANNEL);
    rig.open(GROUP);
    assert_eq!(field(&app, &mut rig.vcx), "mine and better");
    assert!(app.read_with(&rig.vcx, |app, _| app.chat_ui.is_editing()));
}

/// A Save sent, the chat left, the answer while away: accepted, the edit is
/// over; refused, it is said at once and the text waits to be fixed.
#[gpui_kit::test]
fn a_sent_save_is_settled_while_the_chat_is_away(cx: &mut TestAppContext) {
    for refused in [false, true] {
        let mut rig = group(cx);
        edit_mine(&mut rig);
        let app = rig.app.clone();
        typed(&app, &mut rig.vcx, " too");
        keys(&mut rig, "enter");
        let save = rig.sent("editMessageText").pop().expect("the save");
        rig.open(CHANNEL);
        assert!(!editing(&mut rig));
        rig.take(if refused {
            json!({"@type": "error", "code": 400, "message": "MESSAGE_ID_INVALID",
                "@extra": save["@extra"]})
        } else {
            json!({"@type": "ok", "@extra": save["@extra"]})
        });
        rig.app
            .update(&mut rig.vcx, |app, cx| app.settle_kept_edits(cx));
        rig.open(GROUP);
        assert_eq!(editing(&mut rig), refused);
        let expected = if refused { "mine too" } else { "" };
        // Enter may leave its newline in the field after the send.
        assert_eq!(field(&app, &mut rig.vcx).trim_end(), expected);
    }
}

/// Formatting comes back with the edit, and cancelling then restores the
/// draft that was set aside.
#[gpui_kit::test]
fn a_kept_edit_keeps_its_formatting_and_the_draft_under_it(cx: &mut TestAppContext) {
    let mut rig = group(cx);
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, "a draft");
    edit_mine(&mut rig);
    keys(&mut rig, "secondary-a");
    keys(&mut rig, "secondary-b");
    let spans = |rig: &mut Live| {
        rig.app.read_with(&rig.vcx, |app, cx| {
            app.composer_formatted(cx).entities.len()
        })
    };
    assert_eq!(spans(&mut rig), 1, "bold");
    rig.open(CHANNEL);
    rig.open(GROUP);
    assert_eq!(spans(&mut rig), 1, "still bold");
    rig.app
        .update_in(&mut rig.vcx, |app, window, cx| app.clear_edit(window, cx));
    assert_eq!(field(&app, &mut rig.vcx), "a draft");
}

/// Logging out drops the edits kept for the account.
#[gpui_kit::test]
fn a_log_out_drops_kept_edits(cx: &mut TestAppContext) {
    let mut rig = group(cx);
    edit_mine(&mut rig);
    rig.open(CHANNEL);
    rig.app.update(&mut rig.vcx, |app, _| {
        let account = app.session().expect("a session").account.clone();
        app.forget_account_sends(&account);
    });
    rig.open(GROUP);
    assert!(!editing(&mut rig));
}

/// A draft cleared on another device while the message was edited does not
/// come back when the edit is cancelled.
#[gpui_kit::test]
fn a_draft_cleared_elsewhere_stays_cleared_under_a_kept_edit(cx: &mut TestAppContext) {
    let mut rig = group(cx);
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, "a draft");
    edit_mine(&mut rig);
    rig.open(CHANNEL);
    let save = rig
        .sent("setChatDraftMessage")
        .pop()
        .expect("the draft was saved on leaving");
    rig.take(json!({"@type": "ok", "@extra": save["@extra"]}));
    rig.take(
        json!({"@type": "updateChatDraftMessage", "chat_id": GROUP.0,
        "draft_message": null, "positions": []}),
    );
    rig.open(GROUP);
    assert!(editing(&mut rig));
    rig.app
        .update_in(&mut rig.vcx, |app, window, cx| app.clear_edit(window, cx));
    assert_eq!(field(&app, &mut rig.vcx), "");
}
