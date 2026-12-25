//! Every way of sending keeps the topic, the reply and the silent choice.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::task_rig_tests::*;
use gpui_kit::TestAppContext;
use quill::composer::ComposerReplyTo;
use quill::ids::{FileId, MessageId};
use serde_json::json;
use std::time::Duration;

/// A GIF or picture picked from `@gif cats` in a forum topic, as a reply.
#[gpui_kit::test]
fn an_inline_result_goes_to_the_open_topic_and_the_reply(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(FORUM);
    rig.app
        .update(&mut rig.vcx, |app, cx| app.select_topic_ui(3, cx));
    frames(&mut rig.vcx);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.chat_ui
            .set_reply(Some(ComposerReplyTo::new(FORUM, MessageId(1_001))));
        app.send_inline_pick(5, "result-1".into(), window, cx);
    });
    frames(&mut rig.vcx);
    let sent = rig.sent("sendInlineQueryResultMessage").pop().unwrap();
    assert_eq!(
        sent["topic_id"]["forum_topic_id"], 3,
        "the topic on screen, not General: {sent}"
    );
    assert_eq!(sent["reply_to"]["message_id"], 1_001, "the reply: {sent}");
    let reply = rig
        .app
        .read_with(&rig.vcx, |app, _| app.chat_ui.reply().is_some());
    assert!(!reply, "the reply bar goes with the message it was for");
}

/// A bot in a group reads a keyboard press only as a reply to it.
#[gpui_kit::test]
fn a_keyboard_press_in_a_group_replies_to_the_bots_message(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.press_custom_keyboard_text(GROUP, MessageId(304), "Yes", false, cx)
    });
    frames(&mut rig.vcx);
    let sent = rig.sent("sendMessage").pop().unwrap();
    assert_eq!(sent["reply_to"]["message_id"], 304, "{sent}");
}

/// Text typed in a bot's chat outlives a press on the bot's keyboard.
#[gpui_kit::test]
fn a_bot_keyboard_press_keeps_the_typed_text(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(BOT_CHAT);
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, "a long question");
    // The typing pause ends: the draft is saved and TDLib says so.
    rig.vcx.executor().advance_clock(Duration::from_secs(5));
    frames(&mut rig.vcx);
    rig.answer("setChatDraftMessage", json!({"@type": "ok"}));

    rig.app.update(&mut rig.vcx, |app, cx| {
        app.press_custom_keyboard_text(BOT_CHAT, MessageId(304), "Yes", false, cx)
    });
    frames(&mut rig.vcx);
    let sent = rig.sent("sendMessage").pop().unwrap();
    // TDLib drops the chat's draft when the send asks for it, and says so.
    if sent["input_message_content"]["clear_draft"] == true {
        rig.take(
            json!({"@type": "updateChatDraftMessage", "chat_id": BOT_CHAT.0,
            "draft_message": null, "positions": []}),
        );
    }
    assert_eq!(field(&app, &mut rig.vcx), "a long question");
}

/// "Send silently" of a channel covers its stickers and GIFs too.
#[gpui_kit::test]
fn a_silent_channels_sticker_is_silent(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(CHANNEL);
    let sent = rig.app.update(&mut rig.vcx, |app, cx| {
        assert!(
            app.composer_effective_silent(),
            "the channel posts silently"
        );
        app.send_sticker_pick(FileId(41), EMOJI.into(), 512, 512, None, cx)
    });
    assert!(sent, "the sticker went out");
    let sent = rig.sent("sendMessage").pop().unwrap();
    assert_eq!(sent["options"]["disable_notification"], true, "{sent}");
}

/// The silent choice covers every kind of send, GIFs and voice messages
/// included, and a send toggled to sound stays with sound.
#[gpui_kit::test]
fn a_silent_channels_gif_and_voice_message_are_silent(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(CHANNEL);
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.send_gif_pick(FileId(42), 2, 320, 240, cx)
    });
    let sent = rig.sent("sendMessage").pop().unwrap();
    assert_eq!(sent["options"]["disable_notification"], true, "GIF: {sent}");
    let path = quill::scratch::unique_dir("quill-silent-voice").join("v.ogg");
    std::fs::write(&path, b"ogg").unwrap();
    rig.app.update(&mut rig.vcx, |app, _| {
        let draft = quill::voice::VoiceDraft {
            path,
            duration_secs: 1,
            bars: vec![1, 2],
        };
        let live = app.live.as_mut().unwrap();
        live.driver
            .send_voice_note(&draft, "", None, false)
            .expect("sent");
    });
    let sent = rig.sent("sendMessage").pop().unwrap();
    assert_eq!(
        sent["options"]["disable_notification"], true,
        "voice: {sent}"
    );
    rig.app
        .update(&mut rig.vcx, |app, _| app.toggle_composer_silent());
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.send_sticker_pick(FileId(41), EMOJI.into(), 512, 512, None, cx)
    });
    let sent = rig.sent("sendMessage").pop().unwrap();
    assert_eq!(sent["options"]["disable_notification"], false, "{sent}");
}

/// A forward into a channel whose posts go silently is silent too.
#[gpui_kit::test]
fn a_forward_into_a_silent_channel_makes_no_sound(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    rig.take(
        json!({"@type": "updateNewMessage", "message": {"@type": "message",
        "id": 1_048_576, "chat_id": GROUP.0, "is_outgoing": false, "date": 1_790_000_000,
        "sender_id": {"@type": "messageSenderUser", "user_id": 81},
        "content": {"@type": "messageText", "text":
            {"@type": "formattedText", "text": "post", "entities": []}}}}),
    );
    let draft = quill::composer::ForwardDraft::from_message(
        GROUP,
        quill::ids::TopicId::None,
        quill::ids::MessageId(1_048_576),
        false,
    );
    assert!(draft.is_some());
    rig.app.update(&mut rig.vcx, |app, _| {
        if let (Some(live), Some(draft)) = (app.live.as_mut(), draft) {
            assert!(live.driver.forward_messages(CHANNEL, &draft).is_ok());
        }
    });
    let sent = rig.sent("forwardMessages");
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["options"]["disable_notification"], true,
        "{sent:#?}"
    );
}
