//! The emoji status prompts of a mini app window, driven with `cat` standing in
//! for the web view helper: what the window writes to the helper's stdin comes
//! back on its stdout, where the test reads the popups and bridge replies.

use super::{AccessStage, SetRequest, SetStage, status_reply};
use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::web_app_ui::helper_pipe::HelperWriter;
use crate::ui::web_app_ui::{MiniAppWindow, PopupOwner, theme_params};
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::ids::FileId;
use quill::telegram::envelope::{BotInfo, StickerFormat, StickerItem};
use quill::web_app::bridge::WebAppEvent;
use quill::web_app::{LaunchSource, WebAppLaunch};
use quill_webview_protocol::{HelperEvent, HostCommand, ShellEvent, decode};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc;

const BOT: i64 = 900;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(900.), px(600.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    (app, VisualTestContext::from_window(handle.into(), cx))
}

/// Open a window for the bot and return what the helper would receive.
fn open_window(
    app: &mut QuillApp,
    allowed: bool,
    cx: &mut gpui_kit::App,
) -> mpsc::Receiver<HostCommand> {
    let mut child = Command::new("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("cat");
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (sender, received) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Ok(command) = decode::<HostCommand>(&line)
                && sender.send(command).is_err()
            {
                break;
            }
        }
    });
    app.demo_session.as_mut().unwrap().bots.bot_info.insert(
        BOT,
        Some(BotInfo {
            can_manage_emoji_status: allowed,
            ..BotInfo::default()
        }),
    );
    app.mini_apps.window = Some(MiniAppWindow {
        child: Some(child),
        writer: HelperWriter::spawn(stdin),
        helper: crate::ui::web_app_ui::launch_flow::HelperState::Ready,
        events: mpsc::channel().1,
        launch: WebAppLaunch {
            bot_user_id: BOT,
            bot_name: "Quillbot".into(),
            chat_id: None,
            source: LaunchSource::MenuButton,
            launch_id: 0,
            url: "https://example.com/app".into(),
        },
        theme: theme_params(cx),
        closing_confirmation: false,
        settings_button: false,
        popups: Default::default(),
        popup_seq: 0,
        launch_window: None,
        write_access: crate::ui::web_app_ui::launch_flow::WriteAccess::Idle,
        privacy_policy_url: None,
        in_attachment_menu: false,
        emoji: Default::default(),
        phone: Default::default(),
        invoice: None,
    });
    received
}

fn next(received: &mpsc::Receiver<HostCommand>) -> HostCommand {
    received.recv().expect("the window wrote to the helper")
}

fn reply(received: &mpsc::Receiver<HostCommand>) -> (String, serde_json::Value) {
    match next(received) {
        HostCommand::Emit { event, data } => (event, data),
        other => panic!("expected a bridge reply, got {other:?}"),
    }
}

fn prompt(received: &mpsc::Receiver<HostCommand>) -> quill_webview_protocol::Popup {
    match next(received) {
        HostCommand::ShowPopup { popup } => popup,
        other => panic!("expected a prompt, got {other:?}"),
    }
}

fn answer(app: &mut QuillApp, id: &str, button: &str, cx: &mut gpui_kit::Context<QuillApp>) {
    app.handle_shell_event(
        ShellEvent::PopupClosed {
            id: id.into(),
            button: button.into(),
        },
        cx,
    );
}

fn emoji_sticker(id: i64, alt: &str) -> StickerItem {
    StickerItem {
        custom_emoji_id: Some(id),
        id,
        set_id: 0,
        emoji: alt.into(),
        width: 100,
        height: 100,
        format: StickerFormat::Webp,
        file_id: FileId(0),
        thumb_file_id: None,
        thumb_width: 0,
        thumb_height: 0,
        premium: None,
    }
}

#[gpui_kit::test]
fn access_is_granted_at_once_when_the_bot_already_has_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, true, cx);
        app.handle_web_app_event(WebAppEvent::RequestEmojiStatusAccess, cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "emoji_status_access_requested");
        assert_eq!(data["status"], "allowed");
    });
}

#[gpui_kit::test]
fn access_asks_and_a_cancel_answers_cancelled(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, false, cx);
        app.handle_web_app_event(WebAppEvent::RequestEmojiStatusAccess, cx);
        let popup = prompt(&received);
        assert!(
            popup
                .message
                .contains("Quillbot requests access to set your emoji status")
        );
        assert_eq!(
            popup
                .buttons
                .iter()
                .map(|b| b.id.as_str())
                .collect::<Vec<_>>(),
            ["cancel", "allow"]
        );
        // A second request while the prompt is up is refused.
        app.handle_web_app_event(WebAppEvent::RequestEmojiStatusAccess, cx);
        assert_eq!(reply(&received).1["status"], "cancelled");

        answer(app, &popup.id, "cancel", cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "emoji_status_access_requested");
        assert_eq!(data["status"], "cancelled");
        assert!(!app.bot_has_emoji_status_access(BOT), "nothing was granted");
    });
}

#[gpui_kit::test]
fn allow_without_premium_asks_again_instead_of_granting(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, false, cx);
        app.demo_session.as_mut().unwrap().payments.premium_option = Some(false);
        app.handle_web_app_event(WebAppEvent::RequestEmojiStatusAccess, cx);
        let popup = prompt(&received);
        answer(app, &popup.id, "allow", cx);
        // The prompt comes back (tdesktop's box stays open behind the
        // Premium preview) and nothing was granted.
        let again = prompt(&received);
        assert_ne!(again.id, popup.id);
        assert!(!app.bot_has_emoji_status_access(BOT));
    });
}

#[gpui_kit::test]
fn a_suggested_emoji_is_confirmed_and_a_decline_says_so(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, false, cx);
        app.demo_session
            .as_mut()
            .unwrap()
            .stickers
            .emoji
            .custom_emoji_stickers
            .push(emoji_sticker(777, "\u{1F31F}"));
        app.handle_web_app_event(
            WebAppEvent::SetEmojiStatus {
                custom_emoji_id: 777,
                duration_secs: 3600,
            },
            cx,
        );
        let popup = prompt(&received);
        assert_eq!(popup.title, "Set Emoji Status");
        assert!(popup.message.contains("suggested by Quillbot"));
        assert!(
            popup.message.contains('\u{1F31F}'),
            "the emoji is named in the prompt"
        );
        assert_eq!(
            app.mini_apps
                .window
                .as_ref()
                .unwrap()
                .popup_owner(super::PopupId::from_wire(&popup.id).unwrap()),
            Some(PopupOwner::EmojiStatus)
        );
        answer(app, &popup.id, "cancel", cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "emoji_status_failed");
        assert_eq!(data["error"], "USER_DECLINED");
        assert!(app.mini_apps.window.as_ref().unwrap().emoji.set_is_idle());
    });
}

#[gpui_kit::test]
fn an_emoji_that_cannot_be_found_fails_as_invalid(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, false, cx);
        // No session to look it up in (the demo has no driver): the lookup
        // cannot be sent, so the suggestion is invalid.
        app.handle_web_app_event(
            WebAppEvent::SetEmojiStatus {
                custom_emoji_id: 4242,
                duration_secs: 0,
            },
            cx,
        );
        let (event, data) = reply(&received);
        assert_eq!(event, "emoji_status_failed");
        assert_eq!(data["error"], "SUGGESTED_EMOJI_INVALID");
        // The request was dropped with the failure: a new one is looked at
        // afresh.
        app.handle_web_app_event(
            WebAppEvent::SetEmojiStatus {
                custom_emoji_id: 4242,
                duration_secs: 0,
            },
            cx,
        );
        assert_eq!(reply(&received).0, "emoji_status_failed");
    });
}

/// Sweep 14-035: a grant whose request was dropped unanswered ends with a
/// "no" and does not leave later requests answered as busy.
#[gpui_kit::test]
fn a_grant_whose_request_was_dropped_answers_no_and_frees_the_stage(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, false, cx);
        app.mini_apps.window.as_mut().unwrap().emoji.access =
            AccessStage::Granting(quill::ids::RequestId(7));
        app.poll_emoji_status(cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "emoji_status_access_requested");
        assert_eq!(data["status"], "cancelled");
        assert_eq!(
            app.mini_apps.window.as_ref().unwrap().emoji.access,
            AccessStage::Idle
        );
    });
}

/// Sweep 14-018: the bot permissions switch answers through the same
/// mailbox; only the answer to the grant this window sent answers the app.
#[gpui_kit::test]
fn another_switchs_answer_does_not_answer_the_grant(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, false, cx);
        let grant = quill::ids::RequestId(7);
        app.mini_apps.window.as_mut().unwrap().emoji.access = AccessStage::Granting(grant);
        let granted = |request| quill::state::EmojiAccessAnswer {
            request,
            result: quill::state::EmojiAccessResult::Granted,
        };
        app.answer_emoji_access(vec![granted(quill::ids::RequestId(8))]);
        assert_eq!(
            app.mini_apps.window.as_ref().unwrap().emoji.access,
            AccessStage::Granting(grant),
            "the other answer is not the grant's"
        );
        app.answer_emoji_access(vec![granted(grant)]);
        let (event, data) = reply(&received);
        assert_eq!(event, "emoji_status_access_requested");
        assert_eq!(data["status"], "allowed");
    });
}

/// An answer is matched to the popup the stage opened: another popup's
/// answer leaves the prompt standing.
#[gpui_kit::test]
fn an_access_answer_from_another_popup_leaves_the_stage(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let _received = open_window(app, false, cx);
        app.request_emoji_status_access(cx);
        let access = |app: &QuillApp| app.mini_apps.window.as_ref().unwrap().emoji.access;
        let AccessStage::Asking { popup } = access(app) else {
            panic!("the prompt is up");
        };
        let other = super::PopupId::from_wire("p999").unwrap();
        app.answer_emoji_status_access(other, "cancel", cx);
        assert_eq!(access(app), AccessStage::Asking { popup });
        app.answer_emoji_status_access(popup, "cancel", cx);
        assert_eq!(access(app), AccessStage::Idle);
    });
}

/// `Ok(None)` (Quill's own status change in flight) sent nothing for the
/// app: it hears a failure, not "set".
#[test]
fn a_status_change_that_sent_nothing_is_not_reported_set() {
    use quill::ids::RequestId;
    let reply = |sent: Option<Result<Option<RequestId>, ()>>| {
        let reply = status_reply(sent);
        (
            reply.event,
            reply.data["error"].as_str().map(str::to_string),
        )
    };
    assert_eq!(reply(Some(Ok(Some(RequestId(1))))).0, "emoji_status_set");
    for nothing in [Some(Ok(None)), Some(Err(())), None] {
        let (event, error) = reply(nothing);
        assert_eq!(event, "emoji_status_failed");
        assert_eq!(error.as_deref(), Some("UNKNOWN_ERROR"));
    }
}

/// A `PopupClosed` already queued for the popup the helper shows is its
/// real answer: the poll drains the helper's events before it shows a popup
/// of its own (which replaces the first), so Paste pastes.
#[gpui_kit::test]
fn a_queued_popup_answer_is_applied_before_the_poll_shows_another(cx: &mut TestAppContext) {
    use quill::ids::RequestId;
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, false, cx);
        app.demo_session
            .as_mut()
            .unwrap()
            .stickers
            .emoji
            .custom_emoji_stickers
            .push(emoji_sticker(777, "\u{1F31F}"));
        app.handle_web_app_event(
            WebAppEvent::ReadTextFromClipboard {
                req_id: "paste-1".into(),
            },
            cx,
        );
        let paste = prompt(&received);
        let (events, queue) = mpsc::channel();
        app.with_window(|window| {
            window.events = queue;
            // The suggested emoji is found in the cache this pass: its
            // confirmation replaces the clipboard popup.
            window.emoji.set = Some(SetRequest {
                custom_emoji_id: 777,
                duration_secs: 0,
                since: quill::clock::Instant::now(),
                stage: SetStage::Resolving {
                    request: RequestId(1),
                },
            });
        });
        events
            .send(HelperEvent::Shell {
                event: ShellEvent::PopupClosed {
                    id: paste.id.clone(),
                    button: "allow".into(),
                },
            })
            .unwrap();
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("pasted".into()));
        app.poll_mini_apps(cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "clipboard_text_received");
        assert_eq!(data["data"], "pasted", "answered by its own button");
        assert_eq!(prompt(&received).title, "Set Emoji Status");
    });
}
