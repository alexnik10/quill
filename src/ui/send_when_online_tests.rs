//! "Send when online" stands in the Send button's menu where the other
//! person's online time is known (tdesktop `CanScheduleUntilOnline`).
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::composer_sends::SendOnce;
use super::photo_editor::PhotoEditor;
use super::rich_draft::tests::RICH;
use super::task_rig_tests::*;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, point, px};
use quill::agent::ui_driver::guard;
use quill::composer::ComposerScheduling;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use serde_json::{Value, json};

const ALICE: ChatId = ChatId(81);
const OFFLINE: i32 = 1_790_000_000;
/// A time the person chose before.
const CHOSEN: i64 = 1_900_000_000;

/// A private chat with Alice, whose status is `status`.
fn rig(cx: &mut TestAppContext, status: Value) -> Live {
    let mut rig = Live::new(cx);
    rig.take(json!({"@type": "updateUserStatus", "user_id": 81, "status": status}));
    rig.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": 81,
        "title": "Alice", "unread_count": 0,
        "type": {"@type": "chatTypePrivate", "user_id": 81},
        "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
            "order": "99", "is_pinned": false}]}}),
    );
    rig
}

/// Open `chat`, type, right-click Send; the labels the screen then reads.
fn send_menu(rig: &mut Live, chat: ChatId) -> Vec<String> {
    rig.open(chat);
    typed(&rig.app.clone(), &mut rig.vcx, "see you");
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_send_menu(point(px(900.), px(700.)), true, window, cx)
    });
    frames(&mut rig.vcx);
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

fn offered(labels: &[String]) -> bool {
    labels
        .iter()
        .any(|label| label == tr(keys::SCHEDULED_SEND_UNTIL_ONLINE))
}

#[gpui_kit::test]
fn the_menu_entry_sends_when_the_person_is_online(cx: &mut TestAppContext) {
    let mut rig = rig(
        cx,
        json!({"@type": "userStatusOffline", "was_online": 1_790_000_000}),
    );
    let labels = send_menu(&mut rig, ALICE);
    assert!(offered(&labels), "{labels:?}");
    // Silent, Schedule, Send when online.
    rig.vcx.simulate_keystrokes("down down down enter");
    frames(&mut rig.vcx);
    let sent = rig.sent("sendMessage").pop().expect("it went");
    assert_eq!(
        sent["options"]["scheduling_state"]["@type"], "messageSchedulingStateSendWhenOnline",
        "{sent}"
    );
}

#[gpui_kit::test]
fn the_menu_entry_is_absent_when_the_online_time_is_unknown(cx: &mut TestAppContext) {
    let mut rig = rig(
        cx,
        json!({"@type": "userStatusRecently", "by_my_privacy_settings": false}),
    );
    let labels = send_menu(&mut rig, ALICE);
    assert!(
        labels
            .iter()
            .any(|label| label == tr(keys::SEND_SILENT_MESSAGE)),
        "the menu is open: {labels:?}"
    );
    assert!(!offered(&labels), "{labels:?}");
}

#[gpui_kit::test]
fn the_menu_entry_is_absent_in_groups_and_with_bots(cx: &mut TestAppContext) {
    let mut rig = rig(
        cx,
        json!({"@type": "userStatusOnline", "expires": 1_790_000_000}),
    );
    for chat in [GROUP, BOT_CHAT] {
        let labels = send_menu(&mut rig, chat);
        assert!(
            labels
                .iter()
                .any(|label| label == tr(keys::SEND_SILENT_MESSAGE)),
            "the menu is open: {labels:?}"
        );
        assert!(!offered(&labels), "{chat:?}: {labels:?}");
        rig.app
            .update(&mut rig.vcx, |app, cx| app.close_send_menu(cx));
    }
}

fn offline(cx: &mut TestAppContext) -> Live {
    rig(
        cx,
        json!({"@type": "userStatusOffline", "was_online": OFFLINE}),
    )
}

/// The menu entry, on a tray that is refused: a file over every size limit.
fn refused_when_online(rig: &mut Live) {
    let dir = quill::scratch::unique_dir("quill-when-online");
    std::fs::create_dir_all(&dir).expect("a temp dir");
    let huge = dir.join("huge.bin");
    std::fs::File::create(&huge)
        .and_then(|file| file.set_len(5 << 30))
        .expect("a sparse file");
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.attach_dropped_files(std::slice::from_ref(&huge), cx);
        app.send_when_online(window, cx);
        assert_eq!(app.pending_attachments().len(), 1, "refused");
        app.clear_attachment(cx);
    });
    frames(&mut rig.vcx);
    assert!(rig.sent("sendMessage").is_empty(), "nothing went");
    let _ = std::fs::remove_dir_all(&dir);
}

fn ordinary_send(rig: &mut Live) -> Value {
    typed(&rig.app.clone(), &mut rig.vcx, "see you");
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.submit_from_send_button(SendOnce::default(), window, cx)
    });
    frames(&mut rig.vcx);
    rig.sent("sendMessage").pop().expect("it went")
}

#[gpui_kit::test]
fn a_refused_send_when_online_leaves_the_next_send_to_go_at_once(cx: &mut TestAppContext) {
    let mut rig = offline(cx);
    rig.open(ALICE);
    refused_when_online(&mut rig);
    let sent = ordinary_send(&mut rig);
    assert_eq!(sent["options"]["scheduling_state"], Value::Null, "{sent}");
}

#[gpui_kit::test]
fn a_chosen_time_survives_a_refused_send_when_online(cx: &mut TestAppContext) {
    let mut rig = offline(cx);
    rig.open(ALICE);
    rig.app.update(&mut rig.vcx, |app, _| {
        app.update_pending_send(|send| send.scheduling = ComposerScheduling::at(CHOSEN));
    });
    refused_when_online(&mut rig);
    let sent = ordinary_send(&mut rig);
    assert_eq!(
        sent["options"]["scheduling_state"]["send_date"], CHOSEN,
        "{sent}"
    );
}

#[gpui_kit::test]
fn a_send_held_for_a_photo_edit_still_goes_when_online(cx: &mut TestAppContext) {
    let mut rig = offline(cx);
    rig.open(ALICE);
    let dir = quill::scratch::unique_dir("quill-when-online-held");
    std::fs::create_dir_all(&dir).expect("a temp dir");
    let photo = dir.join("edit.png");
    image::RgbImage::from_pixel(40, 30, image::Rgb([9, 9, 9]))
        .save(&photo)
        .expect("a picture");
    let photo = std::fs::canonicalize(photo).expect("there");
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.attach_dropped_files(std::slice::from_ref(&photo), cx);
        app.open_photo_editor_on(&photo, cx);
    });
    frames(&mut rig.vcx);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.photo_editor_mut(PhotoEditor::rotate, cx);
        app.save_photo_editor(window, cx);
        app.send_when_online(window, cx);
        assert_eq!(app.pending_attachments().len(), 1, "held");
    });
    frames(&mut rig.vcx);
    let sent = rig.sent("sendMessage").pop().expect("it went");
    assert_eq!(
        sent["options"]["scheduling_state"]["@type"], "messageSchedulingStateSendWhenOnline",
        "{sent}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without Premium a rich draft goes as plain text once the box is agreed to.
#[gpui_kit::test]
fn a_send_agreed_to_without_formatting_still_goes_when_online(cx: &mut TestAppContext) {
    let mut rig = offline(cx);
    rig.open(ALICE);
    let draft: Value = serde_json::from_str(RICH).expect("json");
    rig.take(
        json!({"@type": "updateChatDraftMessage", "chat_id": ALICE.0,
        "draft_message": draft, "positions": []}),
    );
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.send_when_online(window, cx);
    });
    frames(&mut rig.vcx);
    assert!(rig.sent("sendMessage").is_empty(), "the box asks first");
    rig.vcx
        .update(|window, cx| window.click("rich-choice-plain", cx));
    frames(&mut rig.vcx);
    let sent = rig.sent("sendMessage").pop().expect("it went");
    assert_eq!(
        sent["options"]["scheduling_state"]["@type"], "messageSchedulingStateSendWhenOnline",
        "{sent}"
    );
}

/// The agent driver's send goes at once or not at all, so it is refused.
#[gpui_kit::test]
fn an_agents_send_when_online_sends_nothing(cx: &mut TestAppContext) {
    let mut rig = offline(cx);
    rig.open(ALICE);
    typed(&rig.app.clone(), &mut rig.vcx, "see you");
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        // While the command is open its reply takes the refusals.
        let _command = guard::OpenCommand::begin("test", "ui_click");
        let _ = guard::take_refusals();
        guard::with_injecting(true, || app.send_when_online(window, cx));
        let refused = guard::take_refusals();
        assert!(
            refused.iter().any(|why| why.contains("schedule a message")),
            "{refused:?}"
        );
    });
    frames(&mut rig.vcx);
    assert!(rig.sent("sendMessage").is_empty());
    assert_eq!(field(&rig.app.clone(), &mut rig.vcx), "see you");
}
