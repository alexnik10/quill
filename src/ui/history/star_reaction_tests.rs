//! The Star reaction shows Quill's Star picture, and sending Stars bursts
//! around its chip (Telegram Desktop `animateReaction` on a paid add).

use super::reaction_chip_tests::{bounds, open, play_for, settle};
use crate::ui::app::QuillApp;
use crate::ui::menu_states::MessageMenuState;
use crate::ui::topic_jump_tests::{FORUM, Forum};
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use quill::ids::{ChatId, MessageId};
use quill::state::{MessageReactionOptions, MessageReactionsState, ReactionChoice};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const CHAT: ChatId = ChatId(11);
const COUNTS: i64 = 9_603;
const STAR: &str = "paid-reaction-star-9603";
const BURST: &str = "paid-reaction-9603-around";

/// TDLib's update: the message now has five Star reactions beside 👍.
fn with_stars(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let json = r#"{"@type":"updateMessageInteractionInfo","chat_id":11,"message_id":9603,"interaction_info":{"@type":"messageInteractionInfo","view_count":0,"forward_count":0,"reply_info":null,"reactions":{"@type":"messageReactions","reactions":[{"@type":"messageReaction","type":{"@type":"reactionTypePaid"},"total_count":5,"is_chosen":false,"used_sender_id":null,"recent_sender_ids":[]}],"are_tags":false,"paid_reactors":[],"can_get_added_reactions":false}}}"#;
        let sink: Arc<dyn quill::diagnostics::DiagnosticSink> =
            Arc::new(quill::diagnostics::MemorySink::new());
        let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
        let parsed = quill::telegram::client::copy_and_parse(json, &seq, &sink);
        session.apply(parsed.expect("an update"));
        cx.notify();
    });
    settle(app, vcx);
}

fn send_a_star(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        app.tap_paid_reaction(CHAT, MessageId(COUNTS), cx);
    });
    settle(app, vcx);
}

#[gpui_kit::test]
fn the_star_chip_shows_the_star_picture_and_bursts_when_stars_are_sent(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    with_stars(&app, &mut vcx);
    assert!(bounds(&mut vcx, STAR).is_some(), "the Star's picture");
    assert!(bounds(&mut vcx, BURST).is_none(), "at rest");
    send_a_star(&app, &mut vcx);
    assert!(bounds(&mut vcx, BURST).is_some(), "the effect");
    play_for(&app, &mut vcx, Duration::from_millis(1500));
    assert!(bounds(&mut vcx, BURST).is_none(), "once");
    // Every send plays it (tdesktop restarts the chip's animation).
    send_a_star(&app, &mut vcx);
    assert!(bounds(&mut vcx, BURST).is_some(), "again");
}

#[gpui_kit::test]
fn with_effects_off_sending_stars_stays_still(cx: &mut TestAppContext) {
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = open(cx);
    with_stars(&app, &mut vcx);
    quill::power_saving::set(quill::power_saving::Flag::ChatEffects.bit());
    send_a_star(&app, &mut vcx);
    assert!(bounds(&mut vcx, STAR).is_some());
    assert!(bounds(&mut vcx, BURST).is_none());
}

#[gpui_kit::test]
fn an_unfocused_window_ends_the_star_burst(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    with_stars(&app, &mut vcx);
    send_a_star(&app, &mut vcx);
    let showing = || super::reaction_chip_art::EFFECT_SHOWING.get();
    assert!(showing(), "bursting");
    vcx.deactivate_window();
    app.update(&mut vcx, |_, cx| cx.notify());
    settle(&app, &mut vcx);
    assert!(!showing(), "not stopped in mid-air");
}

/// The options TDLib answers for a chat that takes Star reactions.
fn offer_stars(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        for message in 9_601..9_605 {
            let message_id = MessageId(message);
            session.stickers.message_reaction_options.set(
                CHAT,
                message_id,
                MessageReactionsState::Ready(MessageReactionOptions {
                    chat_id: CHAT,
                    message_id,
                    top: vec![ReactionChoice::Emoji("👍".into())],
                    recent: Vec::new(),
                    popular: Vec::new(),
                    allow_custom_emoji: false,
                    premium_locked: Vec::new(),
                    paid_offered: true,
                }),
            );
        }
        cx.notify();
    });
    settle(app, vcx);
}

#[gpui_kit::test]
fn the_hover_button_shows_the_star_picture(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|window, _| window.activate_window());
    offer_stars(&app, &mut vcx);
    let chip = bounds(&mut vcx, "reaction-chip-9603-0").expect("the chip");
    let at = point(chip.center().x, chip.top() - px(12.));
    // Rest on the message until the button shows: with Stars offered and
    // no quick reaction set, the Star leads it.
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    for _ in 0..3 {
        vcx.executor().advance_clock(Duration::from_millis(200));
        play_for(&app, &mut vcx, Duration::from_millis(200));
    }
    assert!(bounds(&mut vcx, "hover-reaction-star").is_some());
}

#[gpui_kit::test]
fn the_menu_strip_shows_the_star_picture(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|window, _| window.activate_window());
    offer_stars(&app, &mut vcx);
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_message_menu(
                MessageMenuState {
                    chat_id: CHAT,
                    message_id: MessageId(COUNTS),
                    position: point(px(500.), px(300.)),
                },
                window,
                cx,
            );
        });
    });
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-strip-paid-star").is_some());
}

/// Only a message with a Star play looks for the bursts' files: a row
/// without a Star chip asks for none of them.
#[gpui_kit::test]
fn a_row_without_a_star_asks_for_no_burst_file(cx: &mut TestAppContext) {
    let mut forum = Forum::viewed(cx, false);
    forum.open_forum();
    forum.take(
        json!({"@type": "updateNewMessage", "message": {"@type": "message",
        "id": 7_000, "chat_id": FORUM.0, "is_outgoing": false, "date": 1,
        "content": {"@type": "messageText",
            "text": {"@type": "formattedText", "text": "hi", "entities": []}},
        "interaction_info": {"@type": "messageInteractionInfo",
            "reactions": {"@type": "messageReactions", "are_tags": false,
                "paid_reactors": [], "can_get_added_reactions": false,
                "reactions": [{"@type": "messageReaction", "total_count": 1,
                    "type": {"@type": "reactionTypeCustomEmoji", "custom_emoji_id": "55"},
                    "is_chosen": false, "recent_sender_ids": []}]}}}}),
    );
    forum.serve();
    let ask = forum
        .sent()
        .into_iter()
        .find(|ask| ask["@type"] == "getCustomEmojiReactionAnimations")
        .expect("the generic list is asked for");
    let burst = |file: i32| {
        json!({"@type": "sticker", "id": file.to_string(), "set_id": "0",
            "width": 512, "height": 512, "emoji": "x",
            "format": {"@type": "stickerFormatTgs"},
            "full_type": {"@type": "stickerFullTypeRegular"},
            "sticker": {"@type": "file", "id": file, "size": 1,
                "local": {"@type": "localFile", "path": "", "can_be_downloaded": true},
                "remote": {"@type": "remoteFile", "id": format!("r{file}")}}})
    };
    forum.take(json!({"@type": "stickers", "@extra": ask["@extra"],
        "stickers": [burst(90), burst(91)]}));
    forum.update(|_, _, cx| cx.notify());
    // The first is fetched ahead for the custom emoji chip; a row's own
    // drawing would ask for the others too.
    let asked: Vec<Value> = forum
        .sent()
        .into_iter()
        .filter(|ask| ask["@type"] == "downloadFile" && ask["file_id"] == 91)
        .collect();
    assert!(asked.is_empty(), "{asked:?}");
}
