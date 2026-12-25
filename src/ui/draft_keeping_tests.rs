//! What stays as a chat's draft, and what does not.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::forum_rig_tests::*;
use crate::ui::topic_jump_tests::{FORUM, Forum};
use gpui_kit::TestAppContext;
use serde_json::json;
use std::time::Duration;

/// A caption typed for a file is saved as the chat's draft after a
/// quiet second. Once the file is sent, that draft must go from Telegram
/// too: `inputMessageDocument`, `...Photo` and `...Video` have no
/// `clear_draft`, so `setChatDraftMessage` with null has to follow.
#[gpui_kit::test]
fn a_sent_caption_is_not_left_as_a_draft(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    chat(&mut forum, CLUB, false, "Club");
    status(&mut forum, CLUB, false, member());
    open(&mut forum, CLUB);

    typed(&mut forum, "the report");
    forum.vcx.executor().advance_clock(Duration::from_secs(1));
    forum.vcx.run_until_parked();
    let saves = sent(&mut forum, "setChatDraftMessage");
    let save = saves.last().expect("the caption was saved as a draft");
    assert_eq!(
        save["draft_message"]["content"]["text"]["text"],
        "the report"
    );
    let extra = save["@extra"].clone();
    forum.take(json!({"@type": "ok", "@extra": extra}));

    let dir = quill::scratch::unique_dir("quill-send-caption");
    let file = dir.join("report.txt");
    std::fs::write(&file, b"report").expect("a fixture");
    act(&mut forum, move |app, window, cx| {
        app.attach_dropped_files(&[file], cx);
        app.submit_from_send_button(Default::default(), window, cx);
    });
    assert_eq!(field(&mut forum), "", "the caption went");
    let caption = json!({"@type": "messageText",
        "text": {"@type": "formattedText", "text": "the report", "entities": []}});
    accept_send(&mut forum, CLUB, 5, caption.clone());
    forum.take(
        json!({"@type": "updateMessageSendSucceeded", "old_message_id": 5,
        "message": {"@type": "message", "id": POST, "chat_id": CLUB, "is_outgoing": true,
            "date": 1_790_000_000,
            "sender_id": {"@type": "messageSenderUser", "user_id": 1},
            "content": caption}}),
    );
    act(&mut forum, |_, _, _| {});

    let last = sent(&mut forum, "setChatDraftMessage")
        .pop()
        .expect("a draft request");
    assert!(
        last["draft_message"].is_null(),
        "the sent caption is still this chat's draft on the server: {last}"
    );
}

/// Text typed in a forum shown as one list ("View as Messages", the
/// "All" tab) is still there after a look at another chat.
#[gpui_kit::test]
fn text_typed_in_a_forums_all_view_survives_a_chat_switch(cx: &mut TestAppContext) {
    let mut forum = Forum::viewed(cx, false);
    chat(&mut forum, CLUB, false, "Club");
    status(&mut forum, CLUB, false, member());
    open(&mut forum, FORUM.0);
    assert!(can_write(&mut forum), "the All view has a field");
    typed(&mut forum, "half a thought");
    open(&mut forum, CLUB);
    assert_eq!(
        field(&mut forum),
        "",
        "it does not follow to the other chat"
    );
    open(&mut forum, FORUM.0);
    assert_eq!(field(&mut forum), "half a thought", "the text is lost");
}
