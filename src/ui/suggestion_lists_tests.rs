//! The `@`, `/`, inline bot and sticker lists over the message field.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::task_rig_tests::*;
use crate::ui::app::QuillApp;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use quill::ids::RequestId;
use quill::telegram::envelope::MessageContent;
use serde_json::json;
use std::time::Duration;

/// "@bob" and Enter before the server answered for "bob".
#[gpui_kit::test]
fn enter_never_mentions_someone_the_typed_name_does_not_match(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, "thanks @");
    let member = |id: i64| {
        json!({"@type": "chatMember",
        "member_id": {"@type": "messageSenderUser", "user_id": id},
        "inviter_user_id": 0, "joined_chat_date": 1,
        "status": {"@type": "chatMemberStatusMember"}})
    };
    rig.answer(
        "searchChatMembers",
        json!({"@type": "chatMembers", "total_count": 2, "members": [member(81), member(82)]}),
    );
    rig.vcx.simulate_input("bob");
    // The answer for "bob" is still on its way.
    rig.vcx.update(|window, cx| window.press("enter", cx));
    let text = field(&app, &mut rig.vcx);
    assert!(
        !text.contains("alice"),
        "Alice is not who was typed: {text:?}"
    );
}

/// `/` with a row chosen, then more typing: the list starts over.
#[gpui_kit::test]
fn a_narrowed_command_list_highlights_its_first_row(cx: &mut TestAppContext) {
    // /start, /help and /ping.
    let (app, mut vcx) = window_with(cx, "ready-bot-chat");
    let vcx = &mut vcx;
    typed(&app, vcx, "/");
    vcx.simulate_keystrokes("down down");
    // Back to "/" with another letter: every row but the filter changed.
    vcx.simulate_input("s");
    vcx.simulate_keystrokes("backspace");
    frames(vcx);
    let selected = app.read_with(vcx, |app, _| app.chat_ui.command_menu.selected());
    assert_eq!(selected, 0, "tdesktop `clearSel` on every filter change");
}

/// Esc over a lone "@" with the recent inline bots.
#[gpui_kit::test]
fn escape_closes_the_recent_bots_of_a_lone_at_sign(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.take(
        json!({"@type": "updateUser", "user": {"@type": "user", "id": 90,
        "first_name": "Gif", "last_name": "", "type": {"@type": "userTypeBot", "is_inline": true},
        "usernames": {"@type": "usernames", "active_usernames": ["gif"],
            "disabled_usernames": [], "editable_username": "gif"}}}),
    );
    rig.open(BOT_CHAT);
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, "@");
    rig.answer(
        "getRecentInlineBots",
        json!({"@type": "users", "total_count": 1, "user_ids": [90]}),
    );
    let rows =
        |vcx: &mut VisualTestContext| app.update(vcx, |app, cx| app.mention_menu_items(cx).len());
    assert_eq!(rows(&mut rig.vcx), 1, "the recent bot is offered");
    rig.vcx.simulate_keystrokes("escape");
    frames(&mut rig.vcx);
    assert_eq!(rows(&mut rig.vcx), 0, "Esc closes the list");
}

/// "@alice_a hello" to a person is no inline query.
#[gpui_kit::test]
fn a_message_that_starts_with_a_persons_name_opens_no_bot_panel(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, "@alice_a hello");
    rig.vcx.executor().advance_clock(Duration::from_secs(1));
    frames(&mut rig.vcx);
    if !rig.sent("searchPublicChat").is_empty() {
        rig.answer(
            "searchPublicChat",
            json!({"@type": "chat", "id": 81, "title": "Alice", "unread_count": 0,
                "type": {"@type": "chatTypePrivate", "user_id": 81}, "positions": []}),
        );
    }
    let shown = app.update(&mut rig.vcx, |app, cx| {
        app.inline_results_dropdown(cx).is_some()
    });
    assert!(!shown, "no \"@alice_a is not a bot\" over the field");
}

/// A message that starts with "@gif …", edited.
#[gpui_kit::test]
fn an_edited_message_runs_no_inline_query(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    edit_last(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        app.composer
            .update(cx, |input, cx| input.set_value("", window, cx));
    });
    typed(&app, vcx, "@gif cats");
    assert!(
        !app.read_with(vcx, |app, _| app.chat_ui.inline.is_open()),
        "tdesktop `parseInlineBotQuery` is empty while editing"
    );
}

/// A message that ends with an emoji, edited.
#[gpui_kit::test]
fn an_edited_message_offers_no_stickers(cx: &mut TestAppContext) {
    let (app, mut vcx) = demo_app(cx);
    let vcx = &mut vcx;
    edit_last(&app, vcx);
    typed(&app, vcx, &format!(" {EMOJI}"));
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().unwrap();
        session.stickers.stickers.suggest_for = quill::state::SuggestFor::Asked {
            emoji: EMOJI.into(),
            request: RequestId(0),
        };
        session.stickers.stickers.suggestions = vec![sticker(1)];
        cx.notify();
    });
    let shown = app.update(vcx, |app, cx| app.sticker_suggestions_row(cx).is_some());
    assert!(
        !shown,
        "a click there would send a sticker and cut the edit"
    );
}

/// Esc closes the command list; Enter then sends what was typed.
#[gpui_kit::test]
fn enter_after_escape_sends_the_typed_command(cx: &mut TestAppContext) {
    let (app, mut vcx) = window_with(cx, "ready-bot-chat");
    let vcx = &mut vcx;
    typed(&app, vcx, "/st");
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.chat_ui.command_menu.is_open()),
        "Esc closed the list"
    );
    vcx.update(|window, cx| window.press("enter", cx));
    frames(vcx);
    let last = app.read_with(vcx, |app, _| {
        let session = app.session()?;
        let history = session.histories.get(&session.open_chat_id()?.0)?;
        match &history.ordered().last()?.content {
            MessageContent::Text(text) => Some(text.text.clone()),
            _ => None,
        }
    });
    assert_eq!(last.as_deref(), Some("/st"), "not the row Esc closed");
}

/// "Send with Ctrl+Enter": plain Enter still takes the highlighted row.
#[gpui_kit::test]
fn enter_picks_a_mention_when_ctrl_enter_sends(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-pickers-audit");
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.set_chat_prefs(cx, |prefs| {
            prefs.send_key_mode = quill::composer::SendKeyMode::CtrlEnter
        });
    });
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, "hi @");
    rig.answer(
        "searchChatMembers",
        json!({"@type": "chatMembers", "total_count": 1, "members": [{"@type": "chatMember",
            "member_id": {"@type": "messageSenderUser", "user_id": 81},
            "inviter_user_id": 0, "joined_chat_date": 1,
            "status": {"@type": "chatMemberStatusMember"}}]}),
    );
    rig.vcx.update(|window, cx| window.press("enter", cx));
    frames(&mut rig.vcx);
    assert_eq!(field(&app, &mut rig.vcx), "hi @alice_a ");
}

/// Esc closes a list for the text it was closed on; typing on opens it again.
#[gpui_kit::test]
fn typing_on_reopens_a_list_that_escape_closed(cx: &mut TestAppContext) {
    let (app, mut vcx) = window_with(cx, "ready-bot-chat");
    let vcx = &mut vcx;
    let open = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| app.chat_ui.command_menu.is_open())
    };
    typed(&app, vcx, "/");
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(!open(&app, vcx));
    typed(&app, vcx, "st");
    assert!(open(&app, vcx), "the list is back for \"/st\"");
}

/// The field loses and gets the focus again, as it does when another app
/// comes to the front and back.
fn away_and_back(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| window.blur(cx));
    frames(vcx);
    focus_field(app, vcx);
    frames(vcx);
}

#[gpui_kit::test]
fn a_blur_does_not_dismiss_the_command_list(cx: &mut TestAppContext) {
    let (app, mut vcx) = window_with(cx, "ready-bot-chat");
    let vcx = &mut vcx;
    typed(&app, vcx, "/st");
    away_and_back(&app, vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_ui.command_menu.is_open()));
}

#[gpui_kit::test]
fn a_blur_does_not_dismiss_the_mention_list(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(GROUP);
    let app = rig.app.clone();
    typed(&app, &mut rig.vcx, "@al");
    let members = json!({"@type": "chatMembers", "total_count": 1,
        "members": [{"@type": "chatMember",
            "member_id": {"@type": "messageSenderUser", "user_id": 81},
            "inviter_user_id": 0, "joined_chat_date": 1,
            "status": {"@type": "chatMemberStatusMember"}}]});
    rig.answer("searchChatMembers", members.clone());
    let asked = rig.sent("searchChatMembers").len();
    away_and_back(&app, &mut rig.vcx);
    if rig.sent("searchChatMembers").len() > asked {
        rig.answer("searchChatMembers", members);
    }
    rig.vcx.update(|window, cx| window.press("enter", cx));
    frames(&mut rig.vcx);
    assert_eq!(field(&app, &mut rig.vcx), "@alice_a ");
}
