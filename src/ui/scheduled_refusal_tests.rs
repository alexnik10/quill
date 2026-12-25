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
