//! A poll can be sent silently, scheduled or when the person is online, as
//! a message can.

use crate::ui::task_rig_tests::*;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext};
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use serde_json::{Value, json};

/// The poll box over `chat`, filled in.
fn poll_in(rig: &mut Live, chat: ChatId) {
    rig.open(chat);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_poll_dialog(window, cx)
    });
    frames(&mut rig.vcx);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        let dialog = app.chat_ui.poll_dialog.as_ref().expect("the box is open");
        dialog
            .question_input
            .update(cx, |input, cx| input.set_value("Lunch?", window, cx));
        for (row, text) in dialog.options.iter().zip(["Tacos", "Soup"]) {
            row.input
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
    });
    frames(&mut rig.vcx);
}

fn group_rig(cx: &mut TestAppContext) -> Live {
    let mut rig = Live::new(cx);
    rig.take(json!({"@type": "updateChatPermissions", "chat_id": GROUP.0,
        "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true,
            "can_send_polls": true}}));
    rig
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    vcx.update(|window, cx| window.click(id, cx));
    frames(vcx);
}

fn shown(vcx: &mut VisualTestContext, id: &'static str) -> bool {
    vcx.update(|window, _| window.try_find(id).is_some())
}

/// The labels of the open "More" menu.
fn menu_labels(rig: &mut Live) -> Vec<String> {
    click(&mut rig.vcx, "poll-send-options");
    rig.vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        window
            .a11y_tree_snapshot()
            .expect("a tree")
            .nodes
            .iter()
            .filter_map(|node| node.label.as_ref().map(ToString::to_string))
            .collect()
    })
}

fn has(labels: &[String], wanted: &str) -> bool {
    labels.iter().any(|label| label == wanted)
}

/// Pick the `nth` item of the open menu (from 1) with the keyboard.
fn pick(rig: &mut Live, nth: usize) {
    let keys = vec!["down"; nth].join(" ") + " enter";
    rig.vcx.simulate_keystrokes(&keys);
    frames(&mut rig.vcx);
}

fn poll_sent(rig: &mut Live) -> Value {
    let sent = rig.sent("sendMessage").pop().expect("the poll went");
    assert_eq!(sent["input_message_content"]["@type"], "inputMessagePoll");
    sent
}

#[gpui_kit::test]
fn a_poll_goes_silently(cx: &mut TestAppContext) {
    let mut rig = group_rig(cx);
    poll_in(&mut rig, GROUP);
    let labels = menu_labels(&mut rig);
    assert!(has(&labels, tr(keys::SEND_SILENT_MESSAGE)), "{labels:?}");
    assert!(
        !has(&labels, tr(keys::SCHEDULED_SEND_UNTIL_ONLINE)),
        "a group has nobody to wait for: {labels:?}"
    );
    pick(&mut rig, 1);
    let sent = poll_sent(&mut rig);
    assert_eq!(sent["options"]["disable_notification"], true, "{sent}");
    assert_eq!(sent["options"]["scheduling_state"], Value::Null);
}

#[gpui_kit::test]
fn a_poll_is_scheduled_from_the_box(cx: &mut TestAppContext) {
    let mut rig = group_rig(cx);
    poll_in(&mut rig, GROUP);
    let _ = menu_labels(&mut rig);
    pick(&mut rig, 2);
    assert!(shown(&mut rig.vcx, "schedule-confirm"), "a step of the box");
    assert!(!shown(&mut rig.vcx, "poll-create"));
    assert!(rig.sent("sendMessage").is_empty(), "not before the time");
    click(&mut rig.vcx, "schedule-confirm");
    let sent = poll_sent(&mut rig);
    assert_eq!(
        sent["options"]["scheduling_state"]["@type"], "messageSchedulingStateSendAtDate",
        "{sent}"
    );
    assert_eq!(sent["options"]["disable_notification"], false);
}

#[gpui_kit::test]
fn cancelling_the_time_sends_nothing_and_keeps_the_poll(cx: &mut TestAppContext) {
    let mut rig = group_rig(cx);
    poll_in(&mut rig, GROUP);
    let _ = menu_labels(&mut rig);
    pick(&mut rig, 2);
    click(&mut rig.vcx, "schedule-cancel");
    assert!(rig.sent("sendMessage").is_empty());
    assert!(shown(&mut rig.vcx, "poll-create"), "the box is back");
}

#[gpui_kit::test]
fn create_sends_as_before(cx: &mut TestAppContext) {
    let mut rig = group_rig(cx);
    poll_in(&mut rig, GROUP);
    click(&mut rig.vcx, "poll-create");
    assert_eq!(poll_sent(&mut rig)["options"], Value::Null);
}

#[gpui_kit::test]
fn a_bot_takes_no_when_online_poll(cx: &mut TestAppContext) {
    let mut rig = group_rig(cx);
    poll_in(&mut rig, BOT_CHAT);
    let labels = menu_labels(&mut rig);
    assert!(has(&labels, tr(keys::SEND_SILENT_MESSAGE)), "{labels:?}");
    assert!(!has(&labels, tr(keys::SCHEDULED_SEND_UNTIL_ONLINE)));
}
