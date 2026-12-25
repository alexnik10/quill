//! A group with two messages, and its keys and selection.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::task_rig_tests::*;
use gpui_kit::TestAppContext;
use quill::ids::MessageId;
use serde_json::json;

pub(super) const FIRST: i64 = 1_048_576;

pub(super) const SECOND: i64 = 2_097_152;

/// A group with one message of someone else's and one of ours, on screen.
pub(super) fn group(cx: &mut TestAppContext) -> Live {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    for (id, mine, user, text) in [(FIRST, false, 81, "first one"), (SECOND, true, 1, "mine")] {
        rig.take(
            json!({"@type": "updateNewMessage", "message": {"@type": "message",
            "id": id, "chat_id": GROUP.0, "is_outgoing": mine, "date": 1_790_000_000,
            "sender_id": {"@type": "messageSenderUser", "user_id": user},
            "content": {"@type": "messageText",
                "text": {"@type": "formattedText", "text": text, "entities": []}}}}),
        );
    }
    rig
}

pub(super) fn select(rig: &mut Live, id: i64) {
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.toggle_forward_select(GROUP, MessageId(id), false, cx)
    });
    frames(&mut rig.vcx);
}

pub(super) fn keys(rig: &mut Live, keys: &str) {
    rig.vcx.simulate_keystrokes(keys);
    frames(&mut rig.vcx);
}

pub(super) fn clipboard(rig: &mut Live) -> String {
    rig.vcx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default()
}

pub(super) fn edit_mine(rig: &mut Live) {
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        let edit = app
            .session()
            .and_then(|session| session.last_editable_message(GROUP))
            .expect("an own message");
        app.begin_edit(edit, window, cx);
    });
    frames(&mut rig.vcx);
}

pub(super) fn editing(rig: &mut Live) -> bool {
    rig.app
        .read_with(&rig.vcx, |app, _| app.chat_ui.is_editing())
}
