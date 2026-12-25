//! What slow mode holds back.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::forum_rig_tests::*;
use crate::ui::scheduled::ScheduleTarget;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use quill::composer::ComposerScheduling;

/// Slow mode: while one message is still being sent, a second is
/// refused and its text stays (tdesktop `showSlowmodeError`,
/// `latestSendingMessage`).
#[gpui_kit::test]
fn slow_mode_holds_a_second_message_while_the_first_is_sent(cx: &mut TestAppContext) {
    let mut forum = slow_club(cx, 0);
    typed(&mut forum, "one");
    keys(&mut forum, "enter");
    accept_send(&mut forum, CLUB, 5, text("one"));
    typed(&mut forum, "two");
    // `press`, not `keys`: a simulated keystroke that no send consumes
    // also types its newline, which no platform does for Enter.
    forum.vcx.update(|window, cx| window.press("enter", cx));
    forum.vcx.run_until_parked();
    assert_eq!(
        sent(&mut forum, "sendMessage").len(),
        1,
        "the second message went out and the server refuses it"
    );
    assert_eq!(field(&mut forum), "two", "its text stays in the field");
}

/// A slow-mode wait does not hold a scheduled message (tdesktop
/// `HistoryWidget::send`: `if (!options.scheduled)` around the check).
#[gpui_kit::test]
fn a_message_is_scheduled_during_the_slow_mode_wait(cx: &mut TestAppContext) {
    let mut forum = slow_club(cx, 25);
    typed(&mut forum, "for tomorrow");
    act(&mut forum, |app, window, cx| {
        let at = quill::local_time::now_unix() + 24 * 3600;
        app.apply_schedule(
            ScheduleTarget::ComposerThenSend { effect: 0 },
            ComposerScheduling::at(at),
            window,
            cx,
        );
    });
    let out = sent(&mut forum, "sendMessage");
    assert_eq!(out.len(), 1, "the scheduled message was refused");
    assert_eq!(
        out[0]["options"]["scheduling_state"]["@type"],
        "messageSchedulingStateSendAtDate"
    );
}

/// A forward scheduled for later is not held by the wait.
#[gpui_kit::test]
fn a_scheduled_forward_is_not_held_by_the_wait(cx: &mut TestAppContext) {
    let mut forum = slow_club(cx, 60);
    forum.take(serde_json::json!({"@type": "updateNewMessage", "message": {
        "@type": "message", "id": 5, "chat_id": CLUB, "is_outgoing": false,
        "date": 1_790_000_000,
        "sender_id": {"@type": "messageSenderUser", "user_id": 81},
        "content": text("one")}}));
    act(&mut forum, |app, window, cx| {
        let draft = quill::composer::ForwardDraft::from_message(
            quill::ids::ChatId(CLUB),
            quill::ids::TopicId::None,
            quill::ids::MessageId(5),
            false,
        );
        if let Some(draft) = draft {
            app.share.forward = crate::ui::forward_stage::ForwardStage::Selecting(draft);
        }
        app.open_forward_picker(window, cx);
        app.share.toggle_tick(quill::ids::ChatId(CLUB));
        app.submit_share(
            quill::share_box::ShareSend::Scheduled(ComposerScheduling::at(2_000_000_000)),
            window,
            cx,
        );
    });
    assert_eq!(sent(&mut forum, "forwardMessages").len(), 1);
}
