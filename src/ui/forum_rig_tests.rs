//! Chats, a forum and a recording `tdjson` for tests of who may send what.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use crate::ui::app::{PaneMode, QuillApp};
use crate::ui::topic_jump_tests::{FORUM, Forum};
use gpui_kit::{Focusable, TestAppContext};
use quill::ids::ChatId;
use serde_json::{Value, json};

pub(super) const CLUB: i64 = 7_701;

pub(super) const CHANNEL: i64 = 13;

pub(super) const DISCUSSION: i64 = 14;

pub(super) const POST: i64 = 1_048_576;

pub(super) fn text(text: &str) -> Value {
    json!({"@type": "messageText",
        "text": {"@type": "formattedText", "text": text, "entities": []}})
}

pub(super) fn chat(forum: &mut Forum, id: i64, channel: bool, title: &str) {
    forum.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": id,
        "title": title, "unread_count": 0,
        "type": {"@type": "chatTypeSupergroup", "supergroup_id": id, "is_channel": channel},
        "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
            "order": id.to_string(), "is_pinned": false}]}}),
    );
}

pub(super) fn status(forum: &mut Forum, id: i64, channel: bool, status: Value) {
    forum.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": id, "is_channel": channel, "is_forum": id == 16, "member_count": 3,
        "has_linked_chat": id == CHANNEL || id == DISCUSSION,
        "join_to_send_messages": false, "status": status}}),
    );
}

pub(super) fn member() -> Value {
    json!({"@type": "chatMemberStatusMember"})
}

/// A group with 30 s slow mode; `left` seconds of a wait are running.
pub(super) fn slow_club(cx: &mut TestAppContext, left: i64) -> Forum {
    let mut forum = Forum::new(cx);
    chat(&mut forum, CLUB, false, "Slow Club");
    status(&mut forum, CLUB, false, member());
    forum.take(
        json!({"@type": "updateSupergroupFullInfo", "supergroup_id": CLUB,
        "supergroup_full_info": {"@type": "supergroupFullInfo", "description": "",
            "member_count": 3, "slow_mode_delay": 30,
            "slow_mode_delay_expires_in": left, "linked_chat_id": 0}}),
    );
    open(&mut forum, CLUB);
    forum
}

pub(super) fn act(
    forum: &mut Forum,
    f: impl FnOnce(&mut QuillApp, &mut gpui_kit::Window, &mut gpui_kit::Context<QuillApp>),
) {
    forum.app.update_in(&mut forum.vcx, |app, window, cx| {
        f(app, window, cx);
        cx.notify();
    });
    forum.vcx.run_until_parked();
}

pub(super) fn open(forum: &mut Forum, id: i64) {
    act(forum, |app, window, cx| {
        app.select_listed_chat(ChatId(id), window, cx);
        let focus = app.composer.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
}

pub(super) fn typed(forum: &mut Forum, text: &str) {
    forum.vcx.simulate_input(text);
    forum.vcx.run_until_parked();
}

pub(super) fn keys(forum: &mut Forum, keys: &str) {
    forum.vcx.simulate_keystrokes(keys);
    forum.vcx.run_until_parked();
}

pub(super) fn field(forum: &mut Forum) -> String {
    forum.app.read_with(&forum.vcx, |app, cx| {
        app.composer.read(cx).value().to_string()
    })
}

pub(super) fn sent(forum: &mut Forum, kind: &str) -> Vec<Value> {
    let mut sent = forum.sent();
    sent.retain(|request| request["@type"] == kind);
    sent
}

/// TDLib takes the last `sendMessage`: its temporary message comes back.
pub(super) fn accept_send(forum: &mut Forum, chat: i64, temporary: i64, content: Value) {
    let request = sent(forum, "sendMessage").pop().expect("a send went out");
    forum.take(
        json!({"@type": "message", "@extra": request["@extra"].clone(),
        "id": temporary, "chat_id": chat, "is_outgoing": true, "date": 1_790_000_000,
        "sender_id": {"@type": "messageSenderUser", "user_id": 1},
        "sending_state": {"@type": "messageSendingStatePending", "sending_id": 0},
        "content": content}),
    );
}

pub(super) fn can_write(forum: &mut Forum) -> bool {
    forum
        .app
        .read_with(&forum.vcx, |app, _| app.composer_available(PaneMode::Ready))
}

pub(super) fn no_texts(forum: &mut Forum) {
    forum.take(json!({"@type": "updateChatPermissions", "chat_id": FORUM.0,
        "permissions": {"@type": "chatPermissions", "can_send_basic_messages": false}}));
}

pub(super) fn creator() -> Value {
    json!({"@type": "chatMemberStatusCreator", "is_anonymous": false, "is_member": true})
}
