//! The attach menu's sends go only where they can, to the place they were
//! asked from, and a refused poll is not lost.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::forum_rig_tests::{act, sent, slow_club};
use super::task_rig_tests::*;
use crate::ui::app::QuillApp;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use quill::ids::ChatId;
use serde_json::json;

const PERSON: ChatId = ChatId(81);

fn poll_box(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> bool {
    app.read_with(vcx, |app, _| app.chat_ui.poll_dialog.is_some())
}

fn open_poll(rig: &mut Live, chat: ChatId) -> bool {
    rig.open(chat);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.close_poll_dialog(cx);
        app.open_poll_dialog(window, cx);
    });
    frames(&mut rig.vcx);
    poll_box(&rig.app.clone(), &mut rig.vcx)
}

/// tdesktop `canCreatePolls`: not to a person; yes to a bot.
#[gpui_kit::test]
fn a_poll_is_not_offered_to_a_person(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": PERSON.0,
        "title": "Alice", "unread_count": 0,
        "type": {"@type": "chatTypePrivate", "user_id": PERSON.0}}}),
    );
    assert!(!open_poll(&mut rig, PERSON), "a person takes no poll");
    assert!(open_poll(&mut rig, BOT_CHAT), "a bot does");
}

/// A group's default rights bind members, not its owner.
#[gpui_kit::test]
fn an_owner_sends_polls_where_members_may_not(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    let no_polls = json!({"@type": "updateChatPermissions", "chat_id": GROUP.0,
        "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true}});
    rig.take(no_polls);
    assert!(!open_poll(&mut rig, GROUP), "a member may not");
    rig.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": 17, "is_forum": false, "is_channel": false,
        "status": {"@type": "chatMemberStatusCreator", "is_member": true}}}),
    );
    assert!(open_poll(&mut rig, GROUP), "the owner may");
}

/// Refused by the server, the box stays with what was typed; it closes on
/// the answer, and one Create is one poll.
#[gpui_kit::test]
fn a_refused_poll_stays_in_its_box(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.take(json!({"@type": "updateChatPermissions", "chat_id": GROUP.0,
        "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true,
            "can_send_polls": true}}));
    assert!(open_poll(&mut rig, GROUP));
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        if let Some(dialog) = app.chat_ui.poll_dialog.as_ref() {
            dialog
                .question_input
                .update(cx, |input, cx| input.set_value("Lunch?", window, cx));
            for (row, text) in dialog.options.iter().zip(["Tacos", "Soup"]) {
                row.input
                    .update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
        app.submit_poll_dialog(window, cx);
        app.submit_poll_dialog(window, cx);
    });
    frames(&mut rig.vcx);
    assert_eq!(rig.sent("sendMessage").len(), 1, "one poll");
    let app = rig.app.clone();
    assert!(poll_box(&app, &mut rig.vcx), "waits for the answer");
    rig.answer(
        "sendMessage",
        json!({"@type": "error", "code": 400, "message": "POLL_OPTION_INVALID"}),
    );
    let typed = app.read_with(&rig.vcx, |app, cx| {
        app.chat_ui
            .poll_dialog
            .as_ref()
            .map(|dialog| dialog.question_input.read(cx).value().to_string())
    });
    assert_eq!(typed.as_deref(), Some("Lunch?"));
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.submit_poll_dialog(window, cx)
    });
    rig.answer(
        "sendMessage",
        json!({"@type": "message", "id": 5, "chat_id": GROUP.0, "is_outgoing": true,
            "date": 1_790_000_000,
            "sender_id": {"@type": "messageSenderUser", "user_id": 1},
            "content": {"@type": "messageText", "text":
                {"@type": "formattedText", "text": "poll", "entities": []}}}),
    );
    assert!(!poll_box(&app, &mut rig.vcx));
}

/// What a mini app sends from the attach menu lands in the open topic.
#[gpui_kit::test]
fn an_attach_bot_opens_for_the_open_topic(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(FORUM);
    rig.app
        .update(&mut rig.vcx, |app, cx| app.select_topic_ui(3, cx));
    frames(&mut rig.vcx);
    rig.app.update(&mut rig.vcx, |app, _| {
        if let Some(live) = app.live.as_mut() {
            let theme = quill::web_app::theme::ThemeParams::light_default();
            assert!(
                live.driver
                    .open_web_app(
                        FORUM,
                        71,
                        "",
                        quill::web_app::LaunchSource::AttachmentMenu,
                        &theme,
                        None,
                    )
                    .is_ok()
            );
        }
    });
    let asked = rig.sent("openWebApp");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["topic_id"]["forum_topic_id"], 3, "{asked:#?}");
}

/// Dice go under the same right as stickers.
#[gpui_kit::test]
fn a_member_without_stickers_rolls_no_dice(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.take(json!({"@type": "updateChatPermissions", "chat_id": GROUP.0,
        "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true}}));
    rig.open(GROUP);
    rig.app
        .update(&mut rig.vcx, |app, cx| app.roll_dice("\u{1f3b2}", cx));
    frames(&mut rig.vcx);
    assert_eq!(rig.sent("sendMessage").len(), 0);
}

/// tdesktop refuses the recording itself during the wait, not only its send.
#[gpui_kit::test]
fn slow_mode_refuses_a_recording_before_it_starts(cx: &mut TestAppContext) {
    let mut forum = slow_club(cx, 60);
    act(&mut forum, |app, _, cx| {
        app.start_video_note_recording(false, cx)
    });
    let note = forum.app.read_with(&forum.vcx, |app, _| {
        app.connection.status_note().to_string()
    });
    assert!(note.contains("Slow mode"), "{note}");
    assert_eq!(sent(&mut forum, "sendMessage").len(), 0);
}

/// Enter goes on to the next field, not a new line in the question.
#[gpui_kit::test]
fn enter_in_the_poll_box_goes_to_the_next_field(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    assert!(open_poll(&mut rig, BOT_CHAT));
    let app = rig.app.clone();
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        if let Some(dialog) = app.chat_ui.poll_dialog.as_ref() {
            dialog
                .question_input
                .clone()
                .update(cx, |input, cx| input.focus(window, cx));
        }
    });
    frames(&mut rig.vcx);
    rig.vcx.simulate_input("Lunch?");
    rig.vcx.update(|window, cx| window.press("enter", cx));
    frames(&mut rig.vcx);
    rig.vcx.simulate_input("team");
    frames(&mut rig.vcx);
    let (question, description) = app.read_with(&rig.vcx, |app, cx| {
        app.chat_ui
            .poll_dialog
            .as_ref()
            .map_or_else(Default::default, |dialog| {
                (
                    dialog.question_input.read(cx).value().to_string(),
                    dialog.description_input.read(cx).value().to_string(),
                )
            })
    });
    assert_eq!(
        (question.as_str(), description.as_str()),
        ("Lunch?", "team")
    );
}

/// The group charges 5 Stars a message and the viewer is a member with
/// Premium.
fn paid_group(rig: &mut Live) {
    rig.take(json!({"@type": "updateOption", "name": "is_premium",
        "value": {"@type": "optionValueBoolean", "value": true}}));
    rig.take(json!({"@type": "updateChatPermissions", "chat_id": GROUP.0,
        "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true,
            "can_send_polls": true}}));
    rig.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": 17, "is_forum": false, "is_channel": false, "paid_message_star_count": 5,
        "status": {"@type": "chatMemberStatusMember"}}}),
    );
    rig.take(
        json!({"@type": "updateSupergroupFullInfo", "supergroup_id": 17,
        "supergroup_full_info": {"@type": "supergroupFullInfo", "description": "",
            "outgoing_paid_message_star_count": 5}}),
    );
    rig.open(GROUP);
}

fn cancel_payment(rig: &mut Live) {
    rig.app.update(&mut rig.vcx, |app, cx| {
        if let Some(live) = app.live.as_mut() {
            live.driver.discard_paid_send();
        }
        cx.notify();
    });
    frames(&mut rig.vcx);
}

/// Stars not agreed to: the poll is back in its box, ready to send again.
#[gpui_kit::test]
fn a_cancelled_payment_gives_the_poll_box_back(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    paid_group(&mut rig);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_poll_dialog(window, cx);
        if let Some(dialog) = app.chat_ui.poll_dialog.as_ref() {
            dialog
                .question_input
                .update(cx, |input, cx| input.set_value("Lunch?", window, cx));
            for (row, text) in dialog.options.iter().zip(["Tacos", "Soup"]) {
                row.input
                    .update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
        app.submit_poll_dialog(window, cx);
    });
    frames(&mut rig.vcx);
    let state = |rig: &mut Live| {
        rig.app.read_with(&rig.vcx, |app, cx| {
            app.chat_ui.poll_dialog.as_ref().map(|dialog| {
                (
                    dialog.send.request().is_some(),
                    dialog.question_input.read(cx).value().to_string(),
                )
            })
        })
    };
    assert_eq!(rig.sent("sendMessage").len(), 0, "held for the Stars");
    assert_eq!(state(&mut rig), Some((true, "Lunch?".into())));
    cancel_payment(&mut rig);
    assert_eq!(state(&mut rig), Some((false, "Lunch?".into())));
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.submit_poll_dialog(window, cx)
    });
    frames(&mut rig.vcx);
    assert_eq!(
        state(&mut rig),
        Some((true, "Lunch?".into())),
        "Create works"
    );
}

#[gpui_kit::test]
fn a_cancelled_payment_gives_the_checklist_box_back(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    paid_group(&mut rig);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_checklist_dialog(window, cx);
        if let Some(dialog) = app.chat_ui.checklist_dialog.as_ref() {
            dialog
                .title_input
                .update(cx, |input, cx| input.set_value("Trip", window, cx));
            if let Some((_, task)) = dialog.task_rows.first() {
                task.update(cx, |input, cx| input.set_value("Pack", window, cx));
            }
        }
        app.submit_checklist_dialog(cx);
    });
    frames(&mut rig.vcx);
    let state = |rig: &mut Live| {
        rig.app.read_with(&rig.vcx, |app, cx| {
            app.chat_ui.checklist_dialog.as_ref().map(|dialog| {
                (
                    dialog.send.request().is_some(),
                    dialog.title_input.read(cx).value().to_string(),
                )
            })
        })
    };
    assert_eq!(state(&mut rig), Some((true, "Trip".into())));
    cancel_payment(&mut rig);
    assert_eq!(state(&mut rig), Some((false, "Trip".into())));
    rig.app
        .update(&mut rig.vcx, |app, cx| app.submit_checklist_dialog(cx));
    frames(&mut rig.vcx);
    assert_eq!(state(&mut rig), Some((true, "Trip".into())), "Create works");
}

/// Where a message costs Stars it cannot wait: no schedule, no "when
/// online" (tdesktop `SendMenu::Type::SilentOnly`).
#[gpui_kit::test]
fn a_paid_chat_schedules_nothing(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.take(
        json!({"@type": "updateUser", "user": {"@type": "user", "id": 84,
        "first_name": "Dora", "last_name": "", "status": {"@type": "userStatusOnline"},
        "type": {"@type": "userTypeRegular"}}}),
    );
    let person = ChatId(84);
    rig.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": person.0,
        "title": "Dora", "unread_count": 0,
        "type": {"@type": "chatTypePrivate", "user_id": 84}}}),
    );
    let takes = |rig: &mut Live, chat: ChatId| {
        rig.app.read_with(&rig.vcx, |app, _| {
            let session = app.session().expect("a session");
            let chat = session.chats.get(&chat.0).expect("the chat");
            (
                session.chat_takes_scheduled(chat),
                session.chat_takes_send_when_online(chat),
            )
        })
    };
    rig.open(person);
    assert_eq!(takes(&mut rig, person), (true, true));
    rig.answer(
        "canSendMessageToUser",
        json!({"@type": "canSendMessageToUserResultUserHasPaidMessages",
            "outgoing_paid_message_star_count": 5}),
    );
    assert_eq!(takes(&mut rig, person), (false, false));
    paid_group(&mut rig);
    assert!(!takes(&mut rig, GROUP).0);
}

/// Telegram's service accounts are bots that take no poll (tdesktop
/// `canCreatePolls`).
#[gpui_kit::test]
fn a_service_account_takes_no_poll(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    for (id, support) in [(85, true), (489_000, false), (708_513, false), (86, false)] {
        rig.take(
            json!({"@type": "updateUser", "user": {"@type": "user", "id": id,
            "first_name": "Bot", "last_name": "", "is_support": support,
            "type": {"@type": "userTypeBot"}}}),
        );
        rig.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": id,
            "title": "Bot", "unread_count": 0,
            "type": {"@type": "chatTypePrivate", "user_id": id}}}),
        );
    }
    rig.take(
        json!({"@type": "updateOption", "name": "replies_bot_chat_id",
        "value": {"@type": "optionValueInteger", "value": "708513"}}),
    );
    let takes = |rig: &mut Live, id: i64| {
        rig.app.read_with(&rig.vcx, |app, _| {
            let session = app.session().expect("a session");
            let chat = session.chats.get(&id).expect("the chat");
            session.chat_takes_polls(chat)
        })
    };
    assert!(!takes(&mut rig, 85), "support");
    assert!(!takes(&mut rig, 489_000), "verification codes");
    assert!(!takes(&mut rig, 708_513), "Replies");
    assert!(takes(&mut rig, 86), "any other bot");
}

/// Press the attach menu's bot and hand back what `openWebApp` was asked.
fn press_attach_bot(rig: &mut Live, chat: ChatId) -> serde_json::Value {
    rig.app.update(&mut rig.vcx, |app, cx| {
        let launch = app.attach_launch(chat, 71, cx);
        app.request_web_app(launch, false, cx);
    });
    frames(&mut rig.vcx);
    rig.sent("openWebApp").pop().expect("openWebApp")
}

fn text_message(id: i64) -> serde_json::Value {
    json!({"@type": "message", "id": id, "chat_id": GROUP.0, "is_outgoing": false,
        "date": 1_790_000_000,
        "sender_id": {"@type": "messageSenderUser", "user_id": 81},
        "content": {"@type": "messageText", "text":
            {"@type": "formattedText", "text": "root", "entities": []}}})
}

#[gpui_kit::test]
fn an_attach_bot_takes_the_reply_bar_along(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    rig.answer(
        "getChatHistory",
        json!({"@type": "messages", "total_count": 1, "messages": [text_message(1_048_576)]}),
    );
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.begin_reply_from_message(GROUP, quill::ids::MessageId(1_048_576), window, cx)
    });
    frames(&mut rig.vcx);
    let asked = press_attach_bot(&mut rig, GROUP);
    assert_eq!(asked["reply_to"]["message_id"], 1_048_576, "{asked}");
}

#[gpui_kit::test]
fn an_attach_bot_in_comments_stays_in_the_thread(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_thread_view(GROUP, quill::ids::MessageId(2_097_152), window, cx)
    });
    frames(&mut rig.vcx);
    rig.answer(
        "getMessageThread",
        json!({"@type": "messageThreadInfo", "chat_id": GROUP.0,
            "message_thread_id": 2_097_152,
            "reply_info": {"@type": "messageReplyInfo", "reply_count": 0,
                "recent_replier_ids": [], "last_read_inbox_message_id": 0,
                "last_read_outbox_message_id": 0, "last_message_id": 0},
            "unread_message_count": 0, "messages": [text_message(2_097_152)],
            "draft_message": null}),
    );
    let asked = press_attach_bot(&mut rig, GROUP);
    assert_eq!(asked["topic_id"]["message_thread_id"], 2_097_152, "{asked}");
    assert_eq!(asked["reply_to"]["message_id"], 2_097_152, "{asked}");
}
