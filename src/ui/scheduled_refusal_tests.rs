//! A scheduled message Telegram refused.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::forum_rig_tests::*;
use crate::ui::topic_jump_tests::Forum;
use gpui_kit::TestAppContext;
use quill::ids::ChatId;
use serde_json::{Value, json};

/// A scheduled message Telegram refused does not read as one that
/// will go out.
#[gpui_kit::test]
fn a_refused_scheduled_message_does_not_look_scheduled(cx: &mut TestAppContext) {
    use crate::ui::scheduled::scheduled_message_label;
    use quill::schedule::ScheduleKind;
    let mut forum = Forum::new(cx);
    chat(&mut forum, CLUB, false, "Club");
    status(&mut forum, CLUB, false, member());
    open(&mut forum, CLUB);
    let message = |id: i64, state: Value| {
        json!({"@type": "message", "id": id, "chat_id": CLUB, "is_outgoing": true,
            "date": 1_790_000_000, "sending_state": state,
            "sender_id": {"@type": "messageSenderUser", "user_id": 1},
            "scheduling_state": {"@type": "messageSchedulingStateSendAtDate",
                "send_date": 1_800_000_000, "repeat_period": 0},
            "content": text("happy birthday")})
    };
    let label = |forum: &mut Forum| {
        forum.app.read_with(&forum.vcx, |app, _| {
            let session = app.session().expect("a session");
            let row = session.scheduled_in(ChatId(CLUB)).next().expect("the row");
            scheduled_message_label(row, ScheduleKind::Schedule)
        })
    };
    forum.take(json!({"@type": "updateNewMessage", "message":
        message(5, json!({"@type": "messageSendingStatePending", "sending_id": 0}))}));
    let waiting = label(&mut forum);
    let error = json!({"@type": "error", "code": 400, "message": "SCHEDULE_TOO_MUCH"});
    forum.take(
        json!({"@type": "updateMessageSendFailed", "old_message_id": 5,
        "error": error, "message": message(6, json!({
            "@type": "messageSendingStateFailed", "error": error,
            "can_retry": false, "need_another_sender": false,
            "need_another_reply_quote": false, "need_drop_reply": false,
            "required_paid_message_star_count": 0, "retry_after": 0}))}),
    );
    assert_ne!(
        label(&mut forum),
        waiting,
        "the refused row reads as scheduled"
    );
}

/// tdesktop `CanScheduleUntilOnline`: not for a person whose last seen is
/// hidden, who would never be seen coming online.
#[gpui_kit::test]
fn send_when_online_needs_a_visible_last_seen(cx: &mut gpui_kit::TestAppContext) {
    let mut rig = super::task_rig_tests::Live::new(cx);
    let person = quill::ids::ChatId(83);
    let status = |rig: &mut super::task_rig_tests::Live, status: &str| {
        rig.take(
            serde_json::json!({"@type": "updateUser", "user": {"@type": "user",
            "id": 83, "first_name": "Carol", "last_name": "",
            "status": {"@type": status},
            "type": {"@type": "userTypeRegular"}}}),
        );
    };
    status(&mut rig, "userStatusOnline");
    rig.take(
        serde_json::json!({"@type": "updateNewChat", "chat": {"@type": "chat",
        "id": person.0, "title": "Carol", "unread_count": 0,
        "type": {"@type": "chatTypePrivate", "user_id": 83}}}),
    );
    rig.open(person);
    let offered = |rig: &mut super::task_rig_tests::Live| {
        rig.app
            .read_with(&rig.vcx, |app, _| app.can_send_when_online())
    };
    assert!(offered(&mut rig));
    status(&mut rig, "userStatusRecently");
    assert!(!offered(&mut rig));
}
