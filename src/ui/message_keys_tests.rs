//! Keys on the messages and the reply bar.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::message_rig_tests::*;
use super::task_rig_tests::*;
use gpui_kit::TestAppContext;
use quill::ids::MessageId;

/// tdesktop `HistoryInner::keyPressEvent`: Delete or Backspace asks to
/// delete the selected messages.
#[gpui_kit::test]
fn the_delete_key_deletes_the_selection(cx: &mut TestAppContext) {
    let mut rig = group(cx);
    select(&mut rig, SECOND);
    keys(&mut rig, "delete");
    let dialog = rig.vcx.update(|window, cx| {
        use gpui_kit::component::WindowExt as _;
        window.has_active_dialog(cx)
    });
    assert!(dialog, "no delete box");
}

/// Ctrl/Cmd+C copies the selected messages.
#[gpui_kit::test]
fn the_copy_key_copies_the_selection(cx: &mut TestAppContext) {
    let mut rig = group(cx);
    select(&mut rig, FIRST);
    keys(&mut rig, "secondary-c");
    assert!(
        clipboard(&mut rig).contains("first one"),
        "clipboard: {:?}",
        clipboard(&mut rig)
    );
}

/// Up in an empty field edits the last own message; with a reply set it
/// does not.
#[gpui_kit::test]
fn up_edits_the_last_message(cx: &mut TestAppContext) {
    let mut rig = group(cx);
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, "");
    keys(&mut rig, "up");
    assert_eq!(field(&app, &mut rig.vcx), "mine");
}

/// Ctrl/Cmd+Up replies to the last message.
#[gpui_kit::test]
fn ctrl_up_replies_to_the_last_message(cx: &mut TestAppContext) {
    let mut rig = group(cx);
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, "");
    keys(&mut rig, "secondary-up");
    assert!(app.read_with(&rig.vcx, |app, _| app.chat_ui.has_reply()));
}

/// A reply set in a group is still there after a look at another chat.
#[gpui_kit::test]
fn a_reply_survives_a_chat_switch(cx: &mut TestAppContext) {
    let mut rig = group(cx);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.begin_reply_from_message(GROUP, MessageId(FIRST), window, cx)
    });
    frames(&mut rig.vcx);
    rig.open(CHANNEL);
    rig.open(GROUP);
    assert!(
        rig.app
            .read_with(&rig.vcx, |app, _| app.chat_ui.has_reply())
    );
}
