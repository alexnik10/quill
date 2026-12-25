//! A message being recorded is never lost by another action.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::task_rig_tests::*;
use crate::ui::app::QuillApp;
use crate::ui::media_panel::PanelTab;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext};

/// Another chat opened while a voice message records.
#[gpui_kit::test]
fn opening_another_chat_does_not_throw_a_recording_away(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    record(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(OTHER, window, cx)
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.recording_active()),
        "tdesktop asks before it discards a recording"
    );
}

/// The emoji button beside the recording.
#[gpui_kit::test]
fn the_emoji_button_does_not_throw_a_recording_away(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    record(&app, vcx);
    app.update(vcx, |app, cx| app.toggle_media_panel(PanelTab::Emoji, cx));
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.recording_active()));
}

/// Discard carries out the move that was asked for; Keep drops it.
#[gpui_kit::test]
fn the_discard_answer_decides_the_chat_switch(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    let open = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| app.open_chat_id())
    };
    let ask = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        record(app, vcx);
        app.update_in(vcx, |app, window, cx| {
            app.select_listed_chat(OTHER, window, cx)
        });
        frames(vcx);
    };
    ask(&app, vcx);
    assert_eq!(open(&app, vcx), Some(CHAT), "the chat waits for the answer");
    app.update(vcx, |app, cx| app.keep_recording(cx));
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.recording_active()));
    app.update_in(vcx, |app, window, cx| {
        app.confirm_discard_recording(window, cx)
    });
    frames(vcx);
    assert_eq!(open(&app, vcx), Some(CHAT), "keeping dropped the switch");
    ask(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        app.confirm_discard_recording(window, cx)
    });
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.recording_active()));
    assert_eq!(open(&app, vcx), Some(OTHER));
}

/// The round button while recording: tdesktop's is Send then.
#[gpui_kit::test]
fn the_microphone_pressed_again_sends_the_recording(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    record(&app, vcx);
    let before = voice_captions(&app, vcx).len();
    let at = vcx.update(|window, _| window.find("composer-send").bounds().center());
    vcx.simulate_click(at, Modifiers::default());
    frames(vcx);
    assert_eq!(voice_captions(&app, vcx).len(), before + 1);
}

/// A message edited while a voice message records.
#[gpui_kit::test]
fn an_edited_message_does_not_become_the_voice_messages_caption(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    record(&app, vcx);
    let before = voice_captions(&app, vcx).len();
    edit_last(&app, vcx);
    app.update_in(vcx, |app, window, cx| app.send_recording(window, cx));
    frames(vcx);
    let captions = voice_captions(&app, vcx);
    assert_eq!(captions.len(), before + 1, "the voice message went");
    assert_eq!(
        captions.last().map(String::as_str),
        Some(""),
        "without the edited message's text"
    );
}

/// The limit reached while "Discard recording?" waits for its answer.
#[gpui_kit::test]
fn the_time_limit_does_not_send_what_the_user_is_discarding(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    record(&app, vcx);
    let before = voice_captions(&app, vcx).len();
    app.update(vcx, |app, cx| {
        app.request_discard_recording(cx);
        app.send_recording_at_time_limit(cx);
    });
    frames(vcx);
    assert_eq!(voice_captions(&app, vcx).len(), before, "nothing was sent");
}

// ------------------------------------------------------------ the question

use super::forum_rig_tests::act;
use super::topic_jump_tests::{FORUM, Forum, OLD_PHOTO, PHOTOS, TALK};
use gpui_kit::test::TestWindowExt as _;
use quill::ids::{AccountKey, ChatId, MessageId, TopicId};
use serde_json::{Value, json};

/// The recording goes on and the box asks about it, with nothing moved.
pub(super) fn assert_asks(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.recording_active()),
        "the recording goes on"
    );
    assert!(
        vcx.update(|window, _| window.try_find("discard-record-confirm").is_some()),
        "the discard box shows"
    );
}

pub(super) fn click(vcx: &mut VisualTestContext, id: &'static str) {
    vcx.update(|window, cx| window.click(id, cx));
    frames(vcx);
}

fn open_chat(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Option<ChatId> {
    app.read_with(vcx, |app, _| app.open_chat_id())
}

/// A private chat of the demo other than the open one, and its user.
fn another_private_chat(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> (ChatId, i64) {
    app.read_with(vcx, |app, _| {
        let session = app.session().expect("session");
        let mut chats: Vec<_> = session
            .chats
            .values()
            .filter_map(|chat| match chat.kind {
                quill::telegram::envelope::ChatKind::Private { user_id } => {
                    Some((chat.id, user_id.0))
                }
                _ => None,
            })
            .filter(|(id, user)| *id != CHAT && app.listed_private_chat(*user) == Some(*id))
            .collect();
        chats.sort_by_key(|(id, _)| id.0);
        *chats.first().expect("another private chat")
    })
}

/// The pinned messages view has no record bar; the question still shows.
#[gpui_kit::test]
fn the_question_shows_where_there_is_no_record_bar(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    record(&app, vcx);
    app.update(vcx, |app, cx| app.open_pinned_messages_view(CHAT, cx));
    frames(vcx);
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(OTHER, window, cx)
    });
    assert_asks(&app, vcx);
    click(vcx, "keep-recording");
    assert!(app.read_with(vcx, |app, _| app.recording_active()));
    assert_eq!(open_chat(&app, vcx), Some(CHAT));
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(OTHER, window, cx)
    });
    assert_asks(&app, vcx);
    click(vcx, "discard-record-confirm");
    assert!(!app.read_with(vcx, |app, _| app.recording_active()));
    assert_eq!(open_chat(&app, vcx), Some(OTHER));
}

// ------------------------------------------------------------ another place

/// The forum open in "Talk" with a voice message recording.
fn recording_in_a_topic(cx: &mut TestAppContext) -> Forum {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(TALK);
    record(&forum.app.clone(), &mut forum.vcx);
    forum
}

/// `go` asks before it leaves "Talk".
fn leaving_talk_asks(
    cx: &mut TestAppContext,
    go: impl FnOnce(&mut QuillApp, &mut gpui_kit::Window, &mut gpui_kit::Context<QuillApp>),
) -> Forum {
    let mut forum = recording_in_a_topic(cx);
    act(&mut forum, go);
    let app = forum.app.clone();
    assert_asks(&app, &mut forum.vcx);
    assert_eq!(topic(&mut forum), Some(TALK), "nothing moved");
    forum
}

fn topic(forum: &mut Forum) -> Option<i32> {
    forum.app.read_with(&forum.vcx, |app, _| {
        app.session().and_then(|session| session.open_forum_topic())
    })
}

#[gpui_kit::test]
fn selecting_another_topic_asks(cx: &mut TestAppContext) {
    let mut forum = leaving_talk_asks(cx, |app, _, cx| app.select_topic_ui(PHOTOS, cx));
    click(&mut forum.vcx, "discard-record-confirm");
    assert_eq!(topic(&mut forum), Some(PHOTOS));
}

#[gpui_kit::test]
fn selecting_the_open_topic_again_does_not_ask(cx: &mut TestAppContext) {
    let mut forum = recording_in_a_topic(cx);
    act(&mut forum, |app, _, cx| app.select_topic_ui(TALK, cx));
    forum.app.read_with(&forum.vcx, |app, _| {
        assert!(app.recording.question().is_none());
    });
}

#[gpui_kit::test]
fn going_back_to_the_topic_list_asks(cx: &mut TestAppContext) {
    leaving_talk_asks(cx, |app, _, cx| app.deselect_topic_ui(cx));
}

#[gpui_kit::test]
fn selecting_a_direct_messages_topic_asks(cx: &mut TestAppContext) {
    leaving_talk_asks(cx, |app, _, cx| {
        app.select_direct_topic_ui(FORUM, Some(5), cx)
    });
}

#[gpui_kit::test]
fn opening_comments_asks(cx: &mut TestAppContext) {
    let mut forum = leaving_talk_asks(cx, |app, window, cx| {
        app.open_thread_view(FORUM, MessageId(2_001), window, cx)
    });
    assert!(
        !forum
            .sent()
            .iter()
            .any(|ask| ask["@type"] == "getMessageThread")
    );
}

#[gpui_kit::test]
fn leaving_comments_asks(cx: &mut TestAppContext) {
    leaving_talk_asks(cx, |app, window, cx| app.leave_thread_view(window, cx));
}

#[gpui_kit::test]
fn view_in_chat_asks(cx: &mut TestAppContext) {
    leaving_talk_asks(cx, |app, _, cx| app.view_thread_in_chat(cx));
}

#[gpui_kit::test]
fn opening_a_saved_messages_sublist_asks(cx: &mut TestAppContext) {
    leaving_talk_asks(cx, |app, _, cx| app.open_saved_sublist_ui(5, cx));
}

#[gpui_kit::test]
fn leaving_a_saved_messages_sublist_asks(cx: &mut TestAppContext) {
    leaving_talk_asks(cx, |app, _, cx| app.saved_back(cx));
}

#[gpui_kit::test]
fn switching_the_chat_to_view_as_messages_asks(cx: &mut TestAppContext) {
    leaving_talk_asks(cx, |app, _, cx| {
        app.set_chat_view_as_topics_ui(FORUM, false, cx)
    });
}

#[gpui_kit::test]
fn the_topic_info_item_of_another_topic_asks(cx: &mut TestAppContext) {
    leaving_talk_asks(cx, |app, _, cx| {
        app.subsection_topic_action(
            FORUM,
            PHOTOS,
            crate::ui::subsection_tabs::TopicMenuAction::Info,
            cx,
        )
    });
}

/// "Go To Message" into another topic waits; "Keep" drops the jump.
#[gpui_kit::test]
fn a_jump_into_another_topic_asks(cx: &mut TestAppContext) {
    let mut forum = recording_in_a_topic(cx);
    forum.update(|app, _, cx| app.jump_to_message_from_outside(MessageId(OLD_PHOTO), cx));
    let app = forum.app.clone();
    assert_asks(&app, &mut forum.vcx);
    assert_eq!(topic(&mut forum), Some(TALK));
    click(&mut forum.vcx, "keep-recording");
    forum.serve();
    assert_eq!(topic(&mut forum), Some(TALK), "the jump was dropped");
    assert!(app.read_with(&forum.vcx, |app, _| app.recording_active()));
}

/// Comments that resolve after the recording started do not move it.
#[gpui_kit::test]
fn comments_resolving_during_a_recording_ask(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(TALK);
    act(&mut forum, |app, window, cx| {
        app.open_thread_view(FORUM, MessageId(2_001), window, cx)
    });
    let ask = forum
        .sent()
        .into_iter()
        .rfind(|ask| ask["@type"] == "getMessageThread")
        .expect("the thread is asked for");
    record(&forum.app.clone(), &mut forum.vcx);
    forum.take(
        json!({"@type": "messageThreadInfo", "@extra": ask["@extra"].clone(),
        "chat_id": FORUM.0, "message_thread_id": 2_001,
        "reply_info": {"@type": "messageReplyInfo", "reply_count": 0,
            "recent_replier_ids": [], "last_read_inbox_message_id": 0,
            "last_read_outbox_message_id": 0, "last_message_id": 0},
        "unread_message_count": 0,
        "messages": [{"@type": "message", "id": 2_001, "chat_id": FORUM.0,
            "is_outgoing": false, "date": 1_790_000_000,
            "sender_id": {"@type": "messageSenderUser", "user_id": 81},
            "content": {"@type": "messageText", "text":
                {"@type": "formattedText", "text": "root", "entities": []}}}],
        "draft_message": null}),
    );
    let app = forum.app.clone();
    assert_asks(&app, &mut forum.vcx);
    click(&mut forum.vcx, "keep-recording");
    app.read_with(&forum.vcx, |app, _| {
        assert!(!app.thread_active() && !app.thread_pending());
        assert!(app.recording_active());
    });
}

/// Whatever the view shows by then, the message goes where it was begun.
fn the_recording_goes_to_its_own_topic(cx: &mut TestAppContext, at_limit: bool) {
    let mut forum = recording_in_a_topic(cx);
    let _ = std::fs::write(std::env::temp_dir().join("quill-pickers-audit.ogg"), b"x");
    // A move nothing asked about (the driver's own).
    act(&mut forum, |app, _, _| {
        if let Some(live) = app.live.as_mut() {
            let _ = live.driver.select_topic(PHOTOS);
        }
    });
    act(&mut forum, |app, window, cx| {
        if at_limit {
            app.send_recording_at_time_limit(cx);
        } else {
            app.send_recording(window, cx);
        }
    });
    let sent: Vec<Value> = forum
        .sent()
        .into_iter()
        .filter(|ask| ask["@type"] == "sendMessage")
        .collect();
    assert_eq!(sent.len(), 1, "{sent:#?}");
    assert_eq!(sent[0]["topic_id"]["forum_topic_id"], TALK);
}

#[gpui_kit::test]
fn send_goes_to_the_topic_the_recording_began_in(cx: &mut TestAppContext) {
    the_recording_goes_to_its_own_topic(cx, false);
}

#[gpui_kit::test]
fn the_time_limit_sends_to_the_topic_the_recording_began_in(cx: &mut TestAppContext) {
    the_recording_goes_to_its_own_topic(cx, true);
}

// ------------------------------------------------------------ other ways out

/// The demo with a recording in CHAT, `go` asked about and nothing done;
/// then "Discard".
fn asked_then_discarded(
    cx: &mut TestAppContext,
    go: impl FnOnce(&mut QuillApp, &mut gpui_kit::Window, &mut gpui_kit::Context<QuillApp>),
    before: impl Fn(&QuillApp, &gpui_kit::App),
    after: impl Fn(&QuillApp, &gpui_kit::App),
) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    record(&app, vcx);
    app.update_in(vcx, go);
    assert_asks(&app, vcx);
    assert_eq!(open_chat(&app, vcx), Some(CHAT), "nothing moved");
    app.read_with(vcx, |app, cx| before(app, cx));
    click(vcx, "discard-record-confirm");
    assert!(!app.read_with(vcx, |app, _| app.recording_active()));
    app.read_with(vcx, |app, cx| after(app, cx));
}

#[gpui_kit::test]
fn an_account_switch_asks(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    record(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        if let Some(key) = AccountKey::new("account-2") {
            app.switch_account(&key, "Work", window, cx)
        }
    });
    assert_asks(&app, vcx);
}

#[gpui_kit::test]
fn adding_an_account_asks(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    record(&app, vcx);
    app.update_in(vcx, |app, window, cx| app.add_account_named(window, cx));
    assert_asks(&app, vcx);
}

#[gpui_kit::test]
fn a_story_areas_message_asks(cx: &mut TestAppContext) {
    asked_then_discarded(
        cx,
        |app, _, cx| app.story_area_open_message(OTHER, MessageId(1), cx),
        |_, _| {},
        |app, _| assert_eq!(app.open_chat_id(), Some(OTHER)),
    );
}

/// The command is sent only once the chat is open, not into this one.
#[gpui_kit::test]
fn a_bot_command_from_a_profile_waits_with_its_chat(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    let (chat, user) = another_private_chat(&app, vcx);
    let commands = |app: &QuillApp, chat: ChatId| {
        app.session()
            .and_then(|session| session.histories.get(&chat.0))
            .map_or(0, |history| {
                history
                    .ordered()
                    .into_iter()
                    .filter(|m| m.content.preview().contains("/qqq"))
                    .count()
            })
    };
    record(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        app.send_profile_bot_command(user, "qqq", window, cx)
    });
    assert_asks(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!((commands(app, CHAT), commands(app, chat)), (0, 0));
    });
    click(vcx, "discard-record-confirm");
    app.read_with(vcx, |app, _| {
        assert_eq!(app.open_chat_id(), Some(chat));
        assert_eq!((commands(app, CHAT), commands(app, chat)), (0, 1));
    });
}

/// "Restart bot" unblocks nothing until "Discard".
#[gpui_kit::test]
fn restarting_a_bot_waits_with_its_chat(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    let (chat, user) = another_private_chat(&app, vcx);
    app.update(vcx, |app, _| {
        if let Some(chat) = app
            .demo_session
            .as_mut()
            .and_then(|session| session.chats.get_mut(&chat.0))
        {
            chat.blocked = true;
        }
    });
    let blocked = move |app: &QuillApp| {
        app.session()
            .and_then(|session| session.chats.get(&chat.0))
            .is_some_and(|chat| chat.blocked)
    };
    record(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        app.toggle_bot_block(user, true, window, cx)
    });
    assert_asks(&app, vcx);
    assert!(app.read_with(vcx, |app, _| blocked(app)), "still blocked");
    click(vcx, "discard-record-confirm");
    app.read_with(vcx, |app, _| {
        assert_eq!(app.open_chat_id(), Some(chat));
        assert!(!blocked(app));
    });
}

/// The reply stays on its composer until it can go with the chat.
#[gpui_kit::test]
fn a_reply_taken_to_another_chat_waits_with_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        let message = app
            .session()
            .and_then(|session| session.histories.get(&CHAT.0))
            .and_then(|history| history.ordered().last().map(|m| m.id))
            .expect("a message");
        app.begin_reply_from_message(CHAT, message, window, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_ui.reply().is_some()));
    record(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        app.choose_reply_chat(OTHER, window, cx)
    });
    assert_asks(&app, vcx);
    app.read_with(vcx, |app, _| assert!(app.chat_ui.reply().is_some()));
    click(vcx, "discard-record-confirm");
    app.read_with(vcx, |app, _| {
        assert_eq!(app.open_chat_id(), Some(OTHER));
        assert!(app.chat_ui.reply().is_some(), "the reply came along");
    });
}

#[gpui_kit::test]
fn a_mini_apps_inline_query_waits_with_its_chat(cx: &mut TestAppContext) {
    asked_then_discarded(
        cx,
        |app, window, cx| app.switch_inline_into(Some(OTHER), "@gifs cat".into(), window, cx),
        |app, cx| assert_eq!(app.composer.read(cx).value().as_ref(), ""),
        |app, cx| {
            assert_eq!(app.open_chat_id(), Some(OTHER));
            assert!(app.composer.read(cx).value().contains("@gifs cat"));
        },
    );
}

#[gpui_kit::test]
fn a_chat_picked_for_files_from_outside_asks(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    record(&app, vcx);
    let file = std::env::temp_dir().join("quill-recording-leave.txt");
    let _ = std::fs::write(&file, b"x");
    app.update_in(vcx, |app, window, cx| {
        app.begin_start_files(vec![file.clone()], cx);
        app.choose_start_files_chat(OTHER, window, cx);
    });
    assert_asks(&app, vcx);
    assert!(app.read_with(vcx, |app, _| app.start_files.choosing.is_choosing()));
    click(vcx, "discard-record-confirm");
    assert_eq!(open_chat(&app, vcx), Some(OTHER));
    assert!(app.read_with(vcx, |app, _| !app.start_files.choosing.is_choosing()));
}

#[gpui_kit::test]
fn a_profile_boxs_chat_row_asks(cx: &mut TestAppContext) {
    asked_then_discarded(
        cx,
        |app, window, cx| app.open_chat_from_profile(OTHER, window, cx),
        |_, _| {},
        |app, _| assert_eq!(app.open_chat_id(), Some(OTHER)),
    );
}

#[gpui_kit::test]
fn a_newsfeed_post_asks(cx: &mut TestAppContext) {
    asked_then_discarded(
        cx,
        |app, window, cx| {
            app.open_newsfeed(cx);
            app.newsfeed_open_message(OTHER, MessageId(1), None, window, cx)
        },
        |_, _| {},
        |app, _| assert_eq!(app.open_chat_id(), Some(OTHER)),
    );
}

#[gpui_kit::test]
fn a_notification_click_asks(cx: &mut TestAppContext) {
    asked_then_discarded(
        cx,
        |app, window, cx| {
            app.run_notification_action(OTHER, quill::notify::NotificationAction::Open, window, cx)
        },
        |_, _| {},
        |app, _| assert_eq!(app.open_chat_id(), Some(OTHER)),
    );
}

/// A created private chat opens by its answer (Saved Messages here).
#[gpui_kit::test]
fn a_chat_named_by_an_answer_asks_before_it_opens(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.take(json!({"@type": "updateOption", "name": "my_id",
        "value": {"@type": "optionValueInteger", "value": "81"}}));
    rig.open(GROUP);
    record(&rig.app.clone(), &mut rig.vcx);
    let app = rig.app.clone();
    app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_saved_messages(window, cx)
    });
    rig.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": 81,
        "title": "Saved", "unread_count": 0,
        "type": {"@type": "chatTypePrivate", "user_id": 81}}}),
    );
    rig.answer(
        "createPrivateChat",
        json!({"@type": "chat", "id": 81, "title": "Saved", "unread_count": 0,
            "type": {"@type": "chatTypePrivate", "user_id": 81}}),
    );
    assert_asks(&app, &mut rig.vcx);
    assert_eq!(open_chat(&app, &mut rig.vcx), Some(GROUP));
    click(&mut rig.vcx, "discard-record-confirm");
    assert_eq!(open_chat(&app, &mut rig.vcx), Some(ChatId(81)));
}

#[gpui_kit::test]
fn the_share_boxs_continue_in_chat_asks(cx: &mut TestAppContext) {
    asked_then_discarded(
        cx,
        |app, window, cx| {
            let draft = quill::composer::ForwardDraft::from_message(
                CHAT,
                TopicId::None,
                MessageId(1),
                false,
            );
            if let Some(draft) = draft {
                app.share.forward = crate::ui::forward_stage::ForwardStage::Selecting(draft);
            }
            app.open_forward_picker(window, cx);
            app.share.toggle_tick(OTHER);
            app.share_continue_in_chat(window, cx)
        },
        |app, _| assert!(app.share.forward.draft().is_some(), "still in the box"),
        |app, _| assert_eq!(app.open_chat_id(), Some(OTHER)),
    );
}

#[gpui_kit::test]
fn going_back_to_an_inline_query_asks(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(OTHER, window, cx);
        app.begin_inline_return(900_001, "gifs", "");
        app.select_listed_chat(CHAT, window, cx);
    });
    frames(vcx);
    record(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        app.return_to_inline_query("cat", window, cx)
    });
    assert_asks(&app, vcx);
    assert!(app.read_with(vcx, |app, _| app.composer_ui.inline_return.is_some()));
    click(vcx, "discard-record-confirm");
    assert_eq!(open_chat(&app, vcx), Some(OTHER));
    app.read_with(vcx, |app, cx| {
        assert!(app.composer.read(cx).value().contains("@gifs cat"));
    });
}
