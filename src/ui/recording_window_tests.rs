//! The recording question looks at the window that will show a move, holds
//! the whole action, and runs it once after "Discard" and not at all after
//! "Keep".
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::forum_rig_tests::act;
use super::recording_leave_tests::{assert_asks, click};
use super::recording_state::CaptureFor;
use super::task_rig_tests::*;
use super::topic_jump_tests::{FORUM, Forum, OLD_PHOTO, PHOTOS, TALK};
use crate::ui::app::QuillApp;
use crate::ui::chat_window::ChatOpen;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use quill::ids::{ChatId, MessageId};
use quill::notify::NotificationAction;
use serde_json::json;

fn recording(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> (bool, bool) {
    app.read_with(vcx, |app, _| {
        (app.recording_active(), app.recording.question().is_some())
    })
}

/// The window of `chat`, to look and click in.
fn window_of(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    chat: ChatId,
) -> VisualTestContext {
    let handle = app.read_with(vcx, |app, _| {
        app.windows
            .open_windows()
            .find_map(|(shown, handle)| (shown == chat).then_some(handle))
    });
    let handle = handle.expect("the chat has its window");
    VisualTestContext::from_window(handle, vcx)
}

/// Run `f` as the window of `chat`, the way its own events do.
fn in_window<R>(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    chat: ChatId,
    f: impl FnOnce(&mut QuillApp, &mut gpui_kit::Window, &mut gpui_kit::Context<QuillApp>) -> R,
) -> Option<R> {
    let mut window = window_of(app, vcx, chat);
    let out = app.update_in(&mut window, |app, window, cx| {
        app.in_window_scope(Some(chat), cx, |app, cx| f(app, window, cx))
    });
    frames(&mut window);
    out
}

// ------------------------------------------------- 3: the whole landing

/// Files dropped on another topic of a forum whose window records.
#[gpui_kit::test]
fn a_landing_in_a_chat_window_waits_whole(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.update(|app, window, cx| app.open_chat_in_new_window(FORUM, window, cx));
    let app = forum.app.clone();
    in_window(&app, &mut forum.vcx, FORUM, |app, _, cx| {
        app.select_topic_ui(TALK, cx)
    });
    forum.serve();
    in_window(&app, &mut forum.vcx, FORUM, |app, _, _| {
        app.hold_capture(
            crate::ui::recording_state::CaptureMedia::Voice(quill::voice::VoiceCapture::preview(
                std::env::temp_dir().join("quill-landing.ogg"),
                3,
                vec![4],
            )),
            CaptureFor::Message,
        );
    });
    let file = std::env::temp_dir().join("quill-recording-landing.txt");
    let _ = std::fs::write(&file, b"x");
    let shows = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        in_window(app, vcx, FORUM, |app, _, _| {
            (
                app.session().and_then(|s| s.open_forum_topic()),
                app.pending_attachments().len(),
            )
        })
    };
    let drop = |forum: &mut Forum| {
        let open = ChatOpen::new(FORUM)
            .in_topic(PHOTOS)
            .with_files(vec![file.clone()], false);
        forum.update(|app, window, cx| {
            app.select_chat_request(open, window, cx);
        });
    };
    drop(&mut forum);
    assert_asks(&app, &mut forum.vcx);
    assert_eq!(shows(&app, &mut forum.vcx), Some((Some(TALK), 0)));
    click(&mut forum.vcx, "keep-recording");
    forum.serve();
    assert_eq!(shows(&app, &mut forum.vcx), Some((Some(TALK), 0)));
    drop(&mut forum);
    click(&mut forum.vcx, "discard-record-confirm");
    forum.serve();
    assert_eq!(shows(&app, &mut forum.vcx), Some((Some(PHOTOS), 1)));
}

// ------------------------------------------------- 5: the right window

/// A chat with a window of its own takes nothing from the main window.
#[gpui_kit::test]
fn a_chat_with_its_own_window_does_not_ask(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    let app = rig.app.clone();
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_chat_in_new_window(BOT_CHAT, window, cx)
    });
    frames(&mut rig.vcx);
    record(&app, &mut rig.vcx);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.send_profile_bot_command(71, "go", window, cx)
    });
    frames(&mut rig.vcx);
    assert_eq!(recording(&app, &mut rig.vcx), (true, false));
    assert_eq!(rig.sent("sendMessage").len(), 1, "the command went once");
}

/// A click in a chat window that moves the main window asks first, in the
/// window clicked, about the main window's recording.
#[gpui_kit::test]
fn a_click_in_a_chat_window_asks_about_the_main_windows_recording(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    let app = rig.app.clone();
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_chat_in_new_window(CHANNEL, window, cx)
    });
    frames(&mut rig.vcx);
    record(&app, &mut rig.vcx);
    let press = |rig: &mut Live| {
        let app = rig.app.clone();
        in_window(&app, &mut rig.vcx, CHANNEL, |app, window, cx| {
            app.send_profile_bot_command(71, "go", window, cx)
        });
    };
    press(&mut rig);
    let mut side = window_of(&app, &mut rig.vcx, CHANNEL);
    assert_asks(&app, &mut side);
    assert_eq!(rig.sent("sendMessage").len(), 0);
    click(&mut side, "keep-recording");
    frames(&mut rig.vcx);
    assert_eq!(recording(&app, &mut rig.vcx), (true, false));
    assert_eq!(rig.sent("sendMessage").len(), 0);
    press(&mut rig);
    let mut side = window_of(&app, &mut rig.vcx, CHANNEL);
    click(&mut side, "discard-record-confirm");
    frames(&mut rig.vcx);
    assert_eq!(rig.sent("sendMessage").len(), 1, "once");
    let main = rig.app.update(&mut rig.vcx, |app, cx| {
        app.in_window_scope(None, cx, |app, _| app.open_chat_id())
    });
    assert_eq!(main, Some(Some(BOT_CHAT)));
}

// ------------------------------------------------- 1: the automatic return

/// The bot answers with its button while a message records in its chat: the
/// return runs every frame, asks once, and "Keep" ends it.
fn the_automatic_return(cx: &mut TestAppContext, discard: bool) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    let app = rig.app.clone();
    rig.app.update(&mut rig.vcx, |app, _| {
        app.begin_inline_return(71, "orders", "go")
    });
    rig.open(BOT_CHAT);
    rig.app.update(&mut rig.vcx, |app, cx| {
        assert!(app.take_inline_start(BOT_CHAT, cx));
    });
    record(&app, &mut rig.vcx);
    let message = |id: i64, outgoing: bool, markup: serde_json::Value| {
        json!({"@type": "updateNewMessage", "message": {"@type": "message", "id": id,
            "chat_id": BOT_CHAT.0, "is_outgoing": outgoing, "date": 1_790_000_000,
            "sender_id": {"@type": "messageSenderUser", "user_id": 71},
            "reply_markup": markup,
            "content": {"@type": "messageText", "text":
                {"@type": "formattedText", "text": "x", "entities": []}}}})
    };
    rig.take(message(1_048_576, true, serde_json::Value::Null));
    rig.take(message(
        2_097_152,
        false,
        json!({"@type": "replyMarkupInlineKeyboard", "rows": [[{"@type": "inlineKeyboardButton",
            "text": "Back", "icon_custom_emoji_id": 0, "style": {"@type": "buttonStyleDefault"},
            "type": {"@type": "inlineKeyboardButtonTypeSwitchInline", "query": "cat",
                "target_chat": {"@type": "targetChatCurrent"}}}]]}),
    ));
    assert_asks(&app, &mut rig.vcx);
    let waiting = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| app.composer_ui.inline_return.is_some())
    };
    if discard {
        click(&mut rig.vcx, "discard-record-confirm");
        frames(&mut rig.vcx);
        assert_eq!(field(&app, &mut rig.vcx).matches("@orders cat").count(), 1);
        assert_eq!(
            app.read_with(&rig.vcx, |app, _| app.open_chat_id()),
            Some(GROUP)
        );
    } else {
        click(&mut rig.vcx, "keep-recording");
        frames(&mut rig.vcx);
        frames(&mut rig.vcx);
        assert_eq!(
            recording(&app, &mut rig.vcx),
            (true, false),
            "not asked again"
        );
        assert_eq!(
            app.read_with(&rig.vcx, |app, _| app.open_chat_id()),
            Some(BOT_CHAT)
        );
    }
    assert!(!waiting(&app, &mut rig.vcx));
}

#[gpui_kit::test]
fn keep_ends_the_automatic_return(cx: &mut TestAppContext) {
    the_automatic_return(cx, false);
}

#[gpui_kit::test]
fn discard_runs_the_automatic_return_once(cx: &mut TestAppContext) {
    the_automatic_return(cx, true);
}

// ------------------------------------------------- 2: a reaction's click

/// The click keeps the message reacted to until it can go there.
#[gpui_kit::test]
fn a_reactions_click_keeps_its_message_through_the_question(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.update(|app, window, cx| {
        app.open_chat_from_profile(FORUM, window, cx);
    });
    forum.open_topic(TALK);
    let app = forum.app.clone();
    record(&app, &mut forum.vcx);
    forum.update(|app, _, _| {
        if let Some(account) = app.current_account() {
            app.delivery
                .reaction_targets
                .insert((account, FORUM), MessageId(OLD_PHOTO));
        }
    });
    // The click is for the topic list's chat; the recording is in "Talk",
    // and the reacted message is in another topic.
    let click_it = |forum: &mut Forum| {
        forum.update(|app, window, cx| {
            app.run_notification_action(FORUM, NotificationAction::Open, window, cx)
        });
    };
    click_it(&mut forum);
    assert_asks(&app, &mut forum.vcx);
    click(&mut forum.vcx, "discard-record-confirm");
    forum.assert_shows(PHOTOS, OLD_PHOTO);
}

// ------------------------------------------------- 4: a start under way

/// A microphone still coming up does not follow to another topic.
#[gpui_kit::test]
fn a_start_is_cancelled_by_a_topic_change(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(TALK);
    act(&mut forum, |app, _, _| {
        let start = app.recording.next_start_id();
        app.begin_capture_start(start, false, CaptureFor::Message, gpui_kit::Task::ready(()));
    });
    let opening = |forum: &mut Forum| {
        forum
            .app
            .read_with(&forum.vcx, |app, _| app.recording.opening_origin())
    };
    assert_eq!(opening(&mut forum), Some(None));
    forum.open_topic(PHOTOS);
    assert_eq!(opening(&mut forum), None);
}

// ------------------------------------------------- 7: a group's upgrade

/// A basic group turned supergroup keeps its recording, unasked.
#[gpui_kit::test]
fn an_upgraded_group_takes_its_recording_along(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    let app = rig.app.clone();
    record(&app, &mut rig.vcx);
    let new = ChatId(-1_000_020);
    rig.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": new.0,
        "title": "Upgraded", "unread_count": 0,
        "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true},
        "type": {"@type": "chatTypeSupergroup", "supergroup_id": 20, "is_channel": false}}}),
    );
    rig.app.update(&mut rig.vcx, |app, cx| {
        if let Some(live) = app.live.as_mut() {
            live.driver
                .session
                .chats_state
                .chat_upgrades
                .push((GROUP.0, new.0));
        }
        app.pump_chat_upgrades(cx);
    });
    frames(&mut rig.vcx);
    app.read_with(&rig.vcx, |app, _| {
        assert_eq!(app.open_chat_id(), Some(new));
        assert!(app.recording_active() && app.recording.question().is_none());
        let home = app.recording.home().map(|home| home.conversation.chat_id);
        assert_eq!(home, Some(new));
    });
}

// ------------------------------------------------- comments, a thread switch

/// The windows of a channel and of its discussion group, the main window on
/// the bot's chat.
fn channel_and_discussion(cx: &mut TestAppContext) -> Live {
    let mut rig = Live::new(cx);
    rig.open(BOT_CHAT);
    for chat in [CHANNEL, GROUP] {
        rig.app.update_in(&mut rig.vcx, |app, window, cx| {
            app.open_chat_in_new_window(chat, window, cx)
        });
        frames(&mut rig.vcx);
    }
    rig
}

fn press_comments(rig: &mut Live) {
    let app = rig.app.clone();
    in_window(&app, &mut rig.vcx, CHANNEL, |app, window, cx| {
        app.open_thread_view(CHANNEL, MessageId(1_048_576), window, cx)
    });
}

/// TDLib resolves the comments into the discussion group; the channel's
/// window, which asked, takes the answer.
fn resolve_comments(rig: &mut Live) {
    rig.answer(
        "getMessageThread",
        json!({"@type": "messageThreadInfo", "chat_id": GROUP.0, "message_thread_id": 2_097_152,
        "reply_info": {"@type": "messageReplyInfo", "reply_count": 0,
            "recent_replier_ids": [], "last_read_inbox_message_id": 0,
            "last_read_outbox_message_id": 0, "last_message_id": 0},
        "unread_message_count": 0,
        "messages": [{"@type": "message", "id": 2_097_152, "chat_id": GROUP.0,
            "is_outgoing": false, "date": 1_790_000_000,
            "sender_id": {"@type": "messageSenderChat", "chat_id": CHANNEL.0},
            "content": {"@type": "messageText", "text":
                {"@type": "formattedText", "text": "post", "entities": []}}}],
        "draft_message": null}),
    );
    let app = rig.app.clone();
    in_window(&app, &mut rig.vcx, CHANNEL, |_, _, cx| cx.notify());
    frames(&mut rig.vcx);
}

fn main_chat(rig: &mut Live) -> Option<Option<ChatId>> {
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.in_window_scope(None, cx, |app, _| app.open_chat_id())
    })
}

/// The group's own window does not take a thread switch: the main window's
/// recording is the one asked about.
fn comments_resolving_over_the_main_recording(cx: &mut TestAppContext, discard: bool) {
    let mut rig = channel_and_discussion(cx);
    let app = rig.app.clone();
    press_comments(&mut rig);
    record(&app, &mut rig.vcx);
    resolve_comments(&mut rig);
    let mut side = window_of(&app, &mut rig.vcx, CHANNEL);
    assert_asks(&app, &mut side);
    assert_eq!(main_chat(&mut rig), Some(Some(BOT_CHAT)));
    let id = if discard {
        "discard-record-confirm"
    } else {
        "keep-recording"
    };
    click(&mut side, id);
    frames(&mut rig.vcx);
    frames(&mut side);
    let shown = if discard { GROUP } else { BOT_CHAT };
    assert_eq!(main_chat(&mut rig), Some(Some(shown)));
    assert_eq!(recording(&app, &mut rig.vcx), (!discard, false));
}

#[gpui_kit::test]
fn comments_resolving_wait_for_discard(cx: &mut TestAppContext) {
    comments_resolving_over_the_main_recording(cx, true);
}

#[gpui_kit::test]
fn keeping_the_recording_drops_the_resolving_comments(cx: &mut TestAppContext) {
    comments_resolving_over_the_main_recording(cx, false);
}

#[gpui_kit::test]
fn comments_pressed_in_a_channel_window_ask_about_the_main_window(cx: &mut TestAppContext) {
    let mut rig = channel_and_discussion(cx);
    let app = rig.app.clone();
    record(&app, &mut rig.vcx);
    press_comments(&mut rig);
    let mut side = window_of(&app, &mut rig.vcx, CHANNEL);
    assert_asks(&app, &mut side);
    assert_eq!(rig.sent("getMessageThread").len(), 0);
}

#[gpui_kit::test]
fn comments_leave_the_discussion_groups_own_recording_alone(cx: &mut TestAppContext) {
    let mut rig = channel_and_discussion(cx);
    let app = rig.app.clone();
    record_in(&app, &mut rig.vcx, GROUP);
    press_comments(&mut rig);
    resolve_comments(&mut rig);
    assert_eq!(recording(&app, &mut rig.vcx), (true, false));
    assert_eq!(main_chat(&mut rig), Some(Some(GROUP)));
}

fn record_in(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, chat: ChatId) {
    in_window(app, vcx, chat, |app, _, _| {
        app.hold_capture(
            crate::ui::recording_state::CaptureMedia::Voice(quill::voice::VoiceCapture::preview(
                std::env::temp_dir().join("quill-window-recording.ogg"),
                3,
                vec![4],
            )),
            CaptureFor::Message,
        );
    });
}

/// A chat window keeps its recording when its group is replaced by a
/// supergroup, in the window that replaces it.
#[gpui_kit::test]
fn an_upgraded_groups_window_takes_its_recording_along(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(BOT_CHAT);
    let app = rig.app.clone();
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_chat_in_new_window(GROUP, window, cx)
    });
    frames(&mut rig.vcx);
    record_in(&app, &mut rig.vcx, GROUP);
    let new = ChatId(-1_000_020);
    rig.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": new.0,
        "title": "Upgraded", "unread_count": 0,
        "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true},
        "type": {"@type": "chatTypeSupergroup", "supergroup_id": 20, "is_channel": false}}}),
    );
    rig.app.update(&mut rig.vcx, |app, cx| {
        if let Some(live) = app.live.as_mut() {
            live.driver
                .session
                .chats_state
                .chat_upgrades
                .push((GROUP.0, new.0));
        }
        app.pump_chat_upgrades(cx);
    });
    frames(&mut rig.vcx);
    frames(&mut window_of(&app, &mut rig.vcx, new));
    app.read_with(&rig.vcx, |app, _| {
        assert!(app.windows.has_window(new) && !app.windows.has_window(GROUP));
        assert!(app.recording_active() && app.recording.question().is_none());
        assert_eq!(app.recording.origin(), Some(Some(new)));
        let home = app.recording.home().map(|home| home.conversation.chat_id);
        assert_eq!(home, Some(new));
    });
}
