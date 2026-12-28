//! Saving an edit with the text deleted opens the delete box for the
//! message (issue 1689; tdesktop `HistoryWidget::saveEditMessage`), over a
//! live driver whose `tdjson` only records. Needs the `demo-capture`
//! feature.

use super::edit_format_tests::{ALICE, Chat, formatted};
use crate::ui::topic_jump_tests::{FORUM, TALK};
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt as _;
use quill::composer::{ComposerEdit, SendKeyMode};
use quill::ids::{ChatId, MessageId};
use serde_json::{Value, json};

const MESSAGE: i64 = 1_048_576;

fn text(value: &str) -> Value {
    json!({"@type": "messageText", "text": formatted(value, &[])})
}

fn photo(caption: &str) -> Value {
    json!({"@type": "messagePhoto", "caption": formatted(caption, &[]),
        "photo": {"@type": "photo", "sizes": []}})
}

/// An edit of `hello`, over a draft the user was typing, with the text
/// deleted again.
fn emptied(cx: &mut gpui_kit::TestAppContext) -> Chat {
    let mut chat = Chat::with(cx, text("hello"));
    type_in(&mut chat, "the draft");
    chat.edit();
    type_in(&mut chat, " \n ");
    chat
}

fn type_in(chat: &mut Chat, value: &str) {
    let value = value.to_string();
    chat.act(move |app, window, cx| {
        app.composer
            .update(cx, |input, cx| input.set_value(value, window, cx));
    });
}

fn box_open(chat: &mut Chat) -> bool {
    chat.0.vcx.update(|window, cx| window.has_active_dialog(cx))
}

fn click(chat: &mut Chat, id: &'static str) {
    chat.0.vcx.update(|window, cx| window.click(id, cx));
    chat.0.vcx.run_until_parked();
}

fn save_button(chat: &mut Chat) {
    chat.act(|app, window, cx| {
        app.submit_from_send_button(crate::ui::composer_sends::SendOnce::default(), window, cx)
    });
}

fn editing(chat: &mut Chat) -> bool {
    chat.0
        .app
        .read_with(&chat.0.vcx, |app, _| app.chat_ui.is_editing())
}

fn note(chat: &mut Chat) -> String {
    chat.0.app.read_with(&chat.0.vcx, |app, _| {
        app.connection.note().text().to_string()
    })
}

fn sent(chat: &mut Chat, kind: &str) -> Vec<Value> {
    let mut all = chat.0.sent();
    all.retain(|request| request["@type"] == kind);
    all
}

fn answer(chat: &mut Chat, request: &Value, mut answer: Value) {
    answer["@extra"] = request["@extra"].clone();
    chat.0.take(answer);
}

#[gpui_kit::test]
fn every_way_to_save_an_emptied_text_asks_to_delete(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = emptied(cx);
    for way in ["enter", "secondary-enter", "button"] {
        // Ctrl/Cmd+Enter saves where that is the send key.
        let mode = if way == "secondary-enter" {
            SendKeyMode::CtrlEnter
        } else {
            SendKeyMode::Enter
        };
        chat.act(move |app, _, _| app.chat_prefs.send_key_mode = mode);
        match way {
            "button" => save_button(&mut chat),
            keys => chat.keys(keys),
        }
        assert!(box_open(&mut chat), "{way} opens the delete box");
        click(&mut chat, "cancel");
        assert!(!box_open(&mut chat));
        assert!(editing(&mut chat), "{way}: the edit stays open");
    }
    assert!(sent(&mut chat, "editMessageText").is_empty());
    assert!(sent(&mut chat, "deleteMessages").is_empty());
}

#[gpui_kit::test]
fn a_second_save_while_the_box_is_open_opens_no_second_box(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = emptied(cx);
    save_button(&mut chat);
    save_button(&mut chat);
    click(&mut chat, "cancel");
    assert!(!box_open(&mut chat), "one box, now closed");
}

#[gpui_kit::test]
fn confirming_deletes_and_brings_the_draft_back(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = emptied(cx);
    chat.keys("enter");
    click(&mut chat, "ok");
    let deletes = sent(&mut chat, "deleteMessages");
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0]["message_ids"], json!([MESSAGE]));
    assert_eq!(deletes[0]["revoke"], true, "also delete for Alice, ticked");
    assert!(editing(&mut chat), "until TDLib answers");
    chat.keys("enter");
    assert!(!box_open(&mut chat), "no second delete while one is out");
    answer(&mut chat, &deletes[0], json!({"@type": "ok"}));
    assert!(!editing(&mut chat));
    assert_eq!(chat.field(), "the draft");
}

#[gpui_kit::test]
fn the_message_leaving_before_the_answer_ends_the_edit(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = emptied(cx);
    chat.keys("enter");
    click(&mut chat, "ok");
    chat.0
        .take(json!({"@type": "updateDeleteMessages", "chat_id": ALICE,
        "message_ids": [MESSAGE], "is_permanent": true, "from_cache": false}));
    assert!(!editing(&mut chat));
    assert_eq!(chat.field(), "the draft");
    assert_ne!(note(&mut chat), "Edit cancelled");
}

#[gpui_kit::test]
fn a_failed_delete_keeps_the_message_and_the_edit_and_says_why(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = emptied(cx);
    chat.keys("enter");
    click(&mut chat, "ok");
    let deletes = sent(&mut chat, "deleteMessages");
    answer(
        &mut chat,
        &deletes[0],
        json!({"@type": "error", "code": 400, "message": "MESSAGE_DELETE_FORBIDDEN"}),
    );
    assert!(editing(&mut chat));
    let failed = quill::lang::tr(quill::lang::keys::Q_CHAT_COULD_NOT_DELETE_MESSAGE);
    assert!(
        note(&mut chat).starts_with(&format!("{failed}: ")),
        "with the reason"
    );
    chat.keys("enter");
    assert!(box_open(&mut chat), "it can be tried again");
}

#[gpui_kit::test]
fn a_message_that_cannot_be_deleted_says_so(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = emptied(cx);
    let asks = sent(&mut chat, "getMessageProperties");
    let ask = asks.last().expect("the edit asks what the message allows");
    answer(
        &mut chat,
        ask,
        json!({"@type": "messageProperties", "can_be_edited": true,
            "can_be_deleted_only_for_self": false, "can_be_deleted_for_all_users": false}),
    );
    chat.keys("enter");
    assert!(!box_open(&mut chat));
    assert!(editing(&mut chat));
    assert_eq!(
        note(&mut chat),
        quill::lang::tr(quill::lang::keys::Q_CHAT_COULD_NOT_DELETE_MESSAGE)
    );
}

#[gpui_kit::test]
fn a_caption_still_saves_empty(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, photo("a caption"));
    chat.edit();
    type_in(&mut chat, "");
    chat.keys("enter");
    assert!(!box_open(&mut chat));
    assert_eq!(sent(&mut chat, "editMessageCaption").len(), 1);
}

#[gpui_kit::test]
fn a_picked_replacement_picture_saves_with_no_text(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, photo("a caption"));
    chat.edit();
    type_in(&mut chat, "");
    let dir = quill::scratch::unique_dir("quill-empty-edit");
    std::fs::create_dir_all(&dir).expect("folder");
    let picture = dir.join("new.png");
    image::RgbaImage::new(40, 30)
        .save(&picture)
        .expect("a picture");
    chat.act(move |app, _, cx| app.set_edit_replacement(&picture, cx));
    chat.keys("enter");
    assert!(!box_open(&mut chat));
    assert_eq!(sent(&mut chat, "editMessageMedia").len(), 1);
}

#[gpui_kit::test]
fn a_link_preview_set_by_hand_is_saved_not_deleted(cx: &mut gpui_kit::TestAppContext) {
    let content = json!({"@type": "messageText",
        "text": formatted("hello", &[]),
        "link_preview_options": {"@type": "linkPreviewOptions", "is_disabled": false,
            "url": "https://example.com", "force_small_media": false,
            "force_large_media": false, "show_above_text": false}});
    let mut chat = Chat::with(cx, content);
    chat.edit();
    type_in(&mut chat, "");
    chat.keys("enter");
    assert!(!box_open(&mut chat));
    let edits = sent(&mut chat, "editMessageText");
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0]["input_message_content"]["link_preview_options"]["url"],
        "https://example.com"
    );
}

#[gpui_kit::test]
fn a_waiting_suggested_post_does_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = emptied(cx);
    let mut message = chat.message_json(MESSAGE, text("hello"));
    message["suggested_post_info"] = json!({"@type": "suggestedPostInfo", "price": null,
        "send_date": 0, "state": {"@type": "suggestedPostStatePending"},
        "can_be_approved": false, "can_be_declined": true});
    chat.0
        .take(json!({"@type": "updateNewMessage", "message": message}));
    chat.keys("enter");
    assert!(!box_open(&mut chat));
    assert!(editing(&mut chat));
    assert!(sent(&mut chat, "editMessageText").is_empty());
}

#[gpui_kit::test]
fn a_message_still_being_sent_saves_its_caption_empty(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, photo("a caption"));
    let mut message = chat.message_json(MESSAGE + 1, photo("a caption"));
    message["sending_state"] = json!({"@type": "messageSendingStatePending"});
    chat.0
        .take(json!({"@type": "updateNewMessage", "message": message}));
    chat.edit();
    type_in(&mut chat, "");
    chat.keys("enter");
    assert!(!box_open(&mut chat));
    assert!(!editing(&mut chat));
}

#[gpui_kit::test]
fn an_emptied_scheduled_message_is_deleted_after_the_box(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, text("other"));
    let mut message = chat.message_json(MESSAGE + 7, text("later"));
    message["scheduling_state"] =
        json!({"@type": "messageSchedulingStateSendAtDate", "send_date": 1_900_000_000});
    chat.act(|app, _, _| {
        let live = app.live.as_mut().expect("live");
        let _ = live.driver.get_chat_scheduled_messages(ChatId(ALICE));
    });
    let asks = sent(&mut chat, "getChatScheduledMessages");
    answer(
        &mut chat,
        asks.last().expect("the list is asked for"),
        json!({"@type": "messages", "total_count": 1, "messages": [message]}),
    );
    chat.act(|app, window, cx| {
        let row = app
            .session()
            .and_then(|s| s.messages.scheduled_messages.rows.first().cloned())
            .expect("a scheduled row");
        let mut edit =
            ComposerEdit::from_own_content(row.chat_id, row.id, true, false, &row.content)
                .expect("editable");
        edit.scheduled = true;
        app.begin_edit(edit, window, cx);
    });
    type_in(&mut chat, "");
    chat.keys("enter");
    click(&mut chat, "ok");
    let deletes = sent(&mut chat, "deleteMessages");
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0]["message_ids"], json!([MESSAGE + 7]));
    assert_eq!(deletes[0]["revoke"], false);
    answer(&mut chat, &deletes[0], json!({"@type": "ok"}));
    assert!(!editing(&mut chat));
    chat.0.app.read_with(&chat.0.vcx, |app, _| {
        let rows = &app
            .session()
            .expect("session")
            .messages
            .scheduled_messages
            .rows;
        assert!(rows.is_empty(), "the row left the list");
    });
}

#[gpui_kit::test]
fn an_emptied_forum_topic_message_asks_to_delete(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, text("other"));
    chat.0.open_forum();
    chat.0.open_topic(TALK);
    chat.0.take(
        json!({"@type": "updateNewMessage", "message": {"@type": "message", "id": 9_000,
            "chat_id": FORUM.0, "is_outgoing": true, "date": 1_790_100_000,
            "sender_id": {"@type": "messageSenderUser", "user_id": 1},
            "topic_id": {"@type": "messageTopicForum", "forum_topic_id": TALK},
            "content": text("in the topic")}}),
    );
    chat.act(|app, window, cx| {
        let edit = app
            .session()
            .and_then(|s| {
                let row = s.loaded_message(FORUM, MessageId(9_000))?;
                ComposerEdit::from_own_content(FORUM, row.id, true, false, &row.content)
            })
            .expect("editable");
        app.begin_edit(edit, window, cx);
    });
    type_in(&mut chat, "");
    chat.keys("enter");
    assert!(box_open(&mut chat));
    click(&mut chat, "ok");
    assert_eq!(sent(&mut chat, "deleteMessages")[0]["chat_id"], FORUM.0);
}

#[gpui_kit::test]
fn an_emptied_channel_post_asks_to_delete(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, text("other"));
    let channel = -1_000_900_i64;
    chat.0.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup", "id": 900,
            "is_channel": true, "status": {"@type": "chatMemberStatusCreator"}}}),
    );
    chat.0.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": channel,
            "title": "News", "unread_count": 0,
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": 900, "is_channel": true},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "50", "is_pinned": false}]}}),
    );
    chat.act(move |app, window, cx| app.select_listed_chat(ChatId(channel), window, cx));
    chat.0.take(
        json!({"@type": "updateNewMessage", "message": {"@type": "message", "id": 9_100,
            "chat_id": channel, "is_outgoing": false, "date": 1_790_100_000,
            "sender_id": {"@type": "messageSenderChat", "chat_id": channel},
            "content": text("a post")}}),
    );
    chat.act(move |app, window, cx| {
        let edit = app
            .session()
            .and_then(|s| {
                let row = s.loaded_message(ChatId(channel), MessageId(9_100))?;
                ComposerEdit::from_own_content(ChatId(channel), row.id, true, false, &row.content)
            })
            .expect("editable");
        app.begin_edit(edit, window, cx);
    });
    type_in(&mut chat, "");
    chat.keys("enter");
    assert!(box_open(&mut chat));
    click(&mut chat, "ok");
    let deletes = sent(&mut chat, "deleteMessages");
    assert_eq!(deletes[0]["chat_id"], channel);
}

#[gpui_kit::test]
fn a_chat_window_asks_in_its_own_window(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, text("hello"));
    let main = chat.0.vcx.update(|window, _| window.window_handle());
    chat.act(|app, window, cx| app.open_chat_in_new_window(ChatId(ALICE), window, cx));
    let own = chat
        .0
        .vcx
        .windows()
        .into_iter()
        .find(|window| window.window_id() != main.window_id())
        .expect("the chat window");
    let app = chat.0.app.clone();
    let mut vcx = gpui_kit::VisualTestContext::from_window(own, &chat.0.vcx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, window, cx| {
                let edit = app
                    .session()
                    .and_then(|s| s.last_editable_message(ChatId(ALICE)))
                    .expect("an own message to edit");
                app.begin_edit(edit, window, cx);
                app.composer
                    .update(cx, |input, cx| input.set_value("", window, cx));
                cx.notify();
            });
        });
    });
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "its window"
    );
    assert!(!box_open(&mut chat), "not the main one");
    vcx.update(|window, cx| window.click("ok", cx));
    vcx.run_until_parked();
    let deletes = sent(&mut chat, "deleteMessages");
    assert_eq!(deletes.len(), 1);
    answer(&mut chat, &deletes[0], json!({"@type": "ok"}));
    vcx.run_until_parked();
    let still = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, _, _| app.chat_ui.is_editing())
        })
    });
    assert_eq!(still, Some(false), "the window's edit is over");
}

#[gpui_kit::test]
fn delete_after_the_chat_was_switched_says_nothing_was_deleted(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = emptied(cx);
    chat.0.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": 6002,
            "title": "Bob", "unread_count": 0,
            "type": {"@type": "chatTypePrivate", "user_id": 6002},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "98", "is_pinned": false}]}}),
    );
    chat.keys("enter");
    assert!(box_open(&mut chat));
    chat.act(|app, window, cx| app.select_listed_chat(ChatId(6002), window, cx));
    click(&mut chat, "ok");
    assert!(!box_open(&mut chat));
    assert!(sent(&mut chat, "deleteMessages").is_empty());
    assert_eq!(
        note(&mut chat),
        quill::lang::tr(quill::lang::keys::Q_CHAT_COULD_NOT_DELETE_MESSAGE)
    );
}

#[gpui_kit::test]
fn typing_is_not_taken_while_the_delete_is_out(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = emptied(cx);
    chat.keys("enter");
    click(&mut chat, "ok");
    let deletes = sent(&mut chat, "deleteMessages");
    let before = chat.field();
    chat.act(|app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    chat.keys("x y z");
    assert_eq!(chat.field(), before, "nothing typed that would be lost");
    answer(&mut chat, &deletes[0], json!({"@type": "ok"}));
    assert_eq!(chat.field(), "the draft");
    chat.keys("x");
    assert_eq!(
        chat.field().len(),
        "the draft".len() + 1,
        "and typing is back"
    );
}

/// The history window moved off the edited message (a jump far away).
#[gpui_kit::test]
fn an_emptied_edit_of_a_message_no_longer_loaded_asks_to_delete(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = emptied(cx);
    chat.act(|app, _, _| {
        let live = app.live.as_mut().expect("live");
        live.driver.session.histories.remove(&ALICE);
    });
    chat.keys("enter");
    assert!(box_open(&mut chat));
    click(&mut chat, "ok");
    let deletes = sent(&mut chat, "deleteMessages");
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0]["message_ids"], json!([MESSAGE]));
    answer(&mut chat, &deletes[0], json!({"@type": "ok"}));
    assert!(!editing(&mut chat));
    assert_eq!(chat.field(), "the draft");
}
