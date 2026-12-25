//! The phone and invoice requests of a mini app window, driven with `cat`
//! standing in for the web view helper: what the window writes to the
//! helper's stdin comes back on its stdout, where the test reads the popups
//! and bridge replies.

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::web_app_ui::helper_pipe::HelperWriter;
use crate::ui::web_app_ui::invoice::InvoiceWatch;
use crate::ui::web_app_ui::{
    Awaited, MiniAppWindow, PendingOpen, PopupOwner, RenderAction, theme_params,
};
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::web_app::bridge::WebAppEvent;
use quill::web_app::{LaunchSource, WebAppLaunch};
use quill_webview_protocol::{HostCommand, ShellEvent, decode};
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

fn open_window(app: &mut QuillApp, cx: &mut gpui_kit::App) -> mpsc::Receiver<HostCommand> {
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

#[gpui_kit::test]
fn the_phone_prompt_asks_and_cancel_answers_cancelled(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, cx);
        app.handle_web_app_event(WebAppEvent::RequestPhone, cx);
        let popup = prompt(&received);
        assert_eq!(popup.title, "Phone number");
        assert_eq!(
            popup.message,
            "Do you want to share your phone number with this bot?"
        );
        assert_eq!(
            popup
                .buttons
                .iter()
                .map(|b| (b.id.as_str(), b.text.as_str()))
                .collect::<Vec<_>>(),
            [("cancel", "Cancel"), ("share", "Share")]
        );
        assert_eq!(
            app.mini_apps
                .window
                .as_ref()
                .unwrap()
                .popup_owner(super::PopupId::from_wire(&popup.id).unwrap()),
            Some(PopupOwner::Phone)
        );
        // A second request while the prompt is up is refused.
        app.handle_web_app_event(WebAppEvent::RequestPhone, cx);
        assert_eq!(reply(&received).1["status"], "cancelled");

        answer(app, &popup.id, "cancel", cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "phone_requested");
        assert_eq!(data["status"], "cancelled");
    });
}

#[gpui_kit::test]
fn sharing_without_a_connection_answers_cancelled(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, cx);
        app.handle_web_app_event(WebAppEvent::RequestPhone, cx);
        let popup = prompt(&received);
        answer(app, &popup.id, "share", cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "phone_requested");
        assert_eq!(data["status"], "cancelled");
        // The request is over: a new one asks again.
        app.handle_web_app_event(WebAppEvent::RequestPhone, cx);
        prompt(&received);
    });
}

/// Round 17: the checkout waits for the main window's frame, so a request
/// from a mini app brings that window back (minimized or hidden draws no
/// frame, and activating the app alone does not restore it).
#[gpui_kit::test]
fn an_invoice_request_brings_the_main_window_forward(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let (app, mut vcx) = new_app(cx);
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.deactivate_window();
    vcx.run_until_parked();
    assert!(!vcx.update(|window, _| window.is_window_active()));
    app.update_in(&mut vcx, |app, _, cx| {
        let _received = open_window(app, cx);
        app.handle_web_app_event(WebAppEvent::OpenInvoice { slug: "abc".into() }, cx);
    });
    vcx.run_until_parked();
    assert!(vcx.update(|window, _| window.is_window_active()));
}

#[gpui_kit::test]
fn an_invoice_request_opens_the_checkout_at_render_time(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let _received = open_window(app, cx);
        app.handle_web_app_event(WebAppEvent::OpenInvoice { slug: "abc".into() }, cx);
        assert_eq!(
            app.mini_apps.render_actions,
            [RenderAction::OpenInvoice { slug: "abc".into() }]
        );
        // A second action before the render does not drop the first.
        app.mini_apps
            .render_actions
            .push(RenderAction::OpenBotChat { bot_id: 9 });
        assert_eq!(app.mini_apps.render_actions.len(), 2);
    });
}

#[gpui_kit::test]
fn an_invoice_that_cannot_start_reports_failed(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let received = open_window(app, cx);
        // The demo has no connection, so the form cannot be requested.
        app.open_mini_app_invoice("abc".into(), window, cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "invoice_closed");
        assert_eq!(data["slug"], "abc");
        assert_eq!(data["status"], "failed");
        assert!(app.mini_apps.window.as_ref().unwrap().invoice.is_none());
    });
}

#[gpui_kit::test]
fn closing_the_checkout_reports_cancelled(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let received = open_window(app, cx);
        app.open_payment_dialog(window, cx);
        app.mini_apps.window.as_mut().unwrap().invoice = Some(InvoiceWatch::new("abc"));
        app.poll_invoice(cx);
        assert!(app.mini_apps.window.as_ref().unwrap().invoice.is_some());
        app.close_payment_dialog(cx);
        app.poll_invoice(cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "invoice_closed");
        assert_eq!(data["slug"], "abc");
        assert_eq!(data["status"], "cancelled");
        assert!(app.mini_apps.window.as_ref().unwrap().invoice.is_none());
    });
}

#[gpui_kit::test]
fn a_paid_checkout_reports_paid_and_closes(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let received = open_window(app, cx);
        app.open_payment_dialog(window, cx);
        app.mini_apps.window.as_mut().unwrap().invoice = Some(InvoiceWatch::new("abc"));
        // The checkout shows the watched invoice: a payment of another
        // invoice would not be reported here.
        let payments = &mut app.demo_session.as_mut().unwrap().payments;
        let checkout = quill::state::Checkout::new(
            quill::telegram::envelope::PaymentFormData {
                id: 1,
                form_type: quill::telegram::envelope::PaymentFormTypeData::Stars { star_count: 50 },
                seller_bot_user_id: 900,
                product_title: "Pack".into(),
                product_description: String::new(),
            },
            quill::state::PaymentRequest {
                invoice: quill::payment_invoice::InputInvoice::Name("abc".into()),
            },
        );
        payments.checkout = quill::state::CheckoutForm::Paid(checkout);
        // The verdict is what the payments state recorded when the answer
        // was applied.
        payments.record_outcome(
            &quill::payment_invoice::InputInvoice::Name("abc".into()),
            quill::state::PaymentVerdict::Paid,
        );
        app.poll_invoice(cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "invoice_closed");
        assert_eq!(data["status"], "paid");
        assert!(app.payments.dialog.is_none(), "the checkout closes");
    });
}

/// Sweep 14-016: a payment refused between two polls is recorded by the
/// payments state, so closing the checkout afterwards reports `failed`, not
/// `cancelled`.
#[gpui_kit::test]
fn a_payment_refused_between_polls_reports_failed(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let received = open_window(app, cx);
        app.open_payment_dialog(window, cx);
        app.mini_apps.window.as_mut().unwrap().invoice = Some(InvoiceWatch::new("abc"));
        app.demo_session.as_mut().unwrap().payments.record_outcome(
            &quill::payment_invoice::InputInvoice::Name("abc".into()),
            quill::state::PaymentVerdict::Refused,
        );
        app.close_payment_dialog(cx);
        app.poll_invoice(cx);
        let (event, data) = reply(&received);
        assert_eq!(event, "invoice_closed");
        assert_eq!(data["status"], "failed");
    });
}

/// The window and the launches waiting for TDLib belong to the account on
/// screen: a switch closes the window and drops what waits, so nothing acts
/// as the account switched to and nothing keeps the 30 ms poll running.
#[gpui_kit::test]
fn an_account_switch_closes_the_mini_app_and_what_waits(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let received = open_window(app, cx);
        let waiting = PendingOpen::Attach {
            chat_id: quill::ids::ChatId(11),
            bot_id: BOT,
            place: Default::default(),
            reply: None,
        };
        let awaited = Awaited {
            request: quill::ids::RequestId(3),
            then: waiting,
            window: None,
        };
        app.mini_apps.flow.add(awaited);
        app.ensure_mini_app_poll(cx);

        app.switch_account(&quill::ids::AccountKey("other".into()), "", window, cx);

        assert!(app.mini_apps.window.is_none(), "the window closed");
        assert!(matches!(next(&received), HostCommand::Close));
        assert!(!app.mini_apps.flow.is_waiting(), "the launch's wait went");
        assert!(app.mini_apps.poll.is_none(), "the poll stopped");
        assert!(!app.poll_mini_apps(cx), "nothing is left to wait for");
    });
}

/// The close confirm replaces the phone prompt in the helper, which then
/// reports only the confirm's closing: the phone request is answered as
/// cancelled at once, and the next one asks again instead of "busy".
#[gpui_kit::test]
fn a_popup_replaced_by_another_is_answered(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, cx);
        app.handle_web_app_event(WebAppEvent::RequestPhone, cx);
        prompt(&received);
        app.with_window(|window| window.closing_confirmation = true);
        let close = quill_webview_protocol::HelperEvent::Shell {
            event: ShellEvent::Close { force: false },
        };
        app.handle_helper_event(close, cx);
        let confirm = prompt(&received);
        let (event, data) = reply(&received);
        assert_eq!(event, "phone_requested");
        assert_eq!(data["status"], "cancelled");
        let open: Vec<String> = app
            .mini_apps
            .window
            .as_ref()
            .map(|window| window.open_popups().iter().map(|id| id.wire()).collect())
            .unwrap_or_default();
        assert_eq!(open, std::slice::from_ref(&confirm.id));
        answer(app, &confirm.id, "cancel", cx);
        app.handle_web_app_event(WebAppEvent::RequestPhone, cx);
        prompt(&received);
    });
}

/// Area C's startattach finding, per window: the window an open app's flow
/// started in is kept by that app's window, so a later flow started in
/// another window does not take its notes and boxes.
#[gpui_kit::test]
fn the_open_app_keeps_the_window_its_flow_started_in(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let window = Some(quill::ids::ChatId(12));
    app.update_in(&mut vcx, |app, main, cx| {
        app.open_chat_in_new_window(quill::ids::ChatId(12), main, cx)
    });
    vcx.run_until_parked();
    app.update(&mut vcx, |app, cx| {
        let _received = open_window(app, cx);
        assert_eq!(app.mini_app_window(), None);
        app.with_window(|window| window.launch_window = Some(quill::ids::ChatId(12)));
        assert_eq!(app.mini_app_window(), window);
        // A mini-app link started from another window does not move it.
        app.as_asked_by(Some(quill::ids::ChatId(13)), |app| {
            app.ensure_mini_app_poll(cx)
        });
        assert_eq!(app.mini_app_window(), window, "the app's own window");
        app.mini_app_window_closed(quill::ids::ChatId(12));
        assert_eq!(app.mini_app_window(), None, "its window closed");
    });
}

/// Sweep r4-12 round 4: a launch pressed in a chat window takes that window
/// (it rides with the open request into `WebAppPending`, see the connect
/// test), not the main window's.
#[gpui_kit::test]
fn a_launch_takes_the_window_it_was_pressed_in(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, main, cx| {
        app.open_chat_in_new_window(quill::ids::ChatId(12), main, cx)
    });
    vcx.run_until_parked();
    app.update(&mut vcx, |app, _| {
        assert_eq!(app.launch_window(), None, "the main window");
        let pressed = app.as_asked_by(Some(quill::ids::ChatId(12)), |app| app.launch_window());
        assert_eq!(pressed, Some(quill::ids::ChatId(12)));
    });
}

/// A write-access answer moves the window only when it is the answer to the
/// request the window waits on; the consent popup then leads to a second
/// request with its own answer.
#[gpui_kit::test]
fn a_write_access_answer_must_be_for_the_request_the_window_waits_on(cx: &mut TestAppContext) {
    use crate::ui::web_app_ui::launch_flow::WriteAccess;
    use quill::ids::RequestId;
    use quill::state::{WriteAccessResult, WriteAnswer};
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, cx);
        let state = |app: &QuillApp| app.mini_apps.window.as_ref().map(|w| w.write_access);
        app.with_window(|w| w.write_access = WriteAccess::Checking(RequestId(5)));
        // Another request's answer, and another bot's: dropped.
        let other = WriteAnswer::new(RequestId(6), BOT, WriteAccessResult::Denied);
        app.finish_write_access(other, cx);
        let bot = WriteAnswer::new(RequestId(5), BOT + 1, WriteAccessResult::Denied);
        app.finish_write_access(bot, cx);
        assert_eq!(state(app), Some(WriteAccess::Checking(RequestId(5))));
        // Its own answer asks the person.
        let consent = WriteAnswer::new(RequestId(5), BOT, WriteAccessResult::NeedsConsent);
        app.finish_write_access(consent, cx);
        assert!(matches!(state(app), Some(WriteAccess::Asking { .. })));
        let asking = state(app);
        prompt(&received);
        // A late answer does nothing while the person decides.
        app.finish_write_access(consent, cx);
        assert_eq!(state(app), asking);
        // The grant being asked for answers only to its own request.
        app.with_window(|w| w.write_access = WriteAccess::Allowing(RequestId(7)));
        let late = WriteAnswer::new(RequestId(5), BOT, WriteAccessResult::Granted);
        app.finish_write_access(late, cx);
        assert_eq!(state(app), Some(WriteAccess::Allowing(RequestId(7))));
        let granted = WriteAnswer::new(RequestId(7), BOT, WriteAccessResult::Granted);
        app.finish_write_access(granted, cx);
        assert_eq!(state(app), Some(WriteAccess::Idle));
        let (event, data) = reply(&received);
        assert_eq!(event, "write_access_requested");
        assert_eq!(data["status"], "allowed");
    });
}

/// Sweep r5 (24-001): a write-access check or grant whose request left
/// flight with no answer ends: the app hears "no", and the window takes the
/// next request. One still in flight waits.
#[gpui_kit::test]
fn a_lost_write_access_request_answers_no(cx: &mut TestAppContext) {
    use crate::ui::web_app_ui::launch_flow::WriteAccess;
    use quill::ids::RequestId;
    use quill::state::{BotsPurpose, RequestPurpose};
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let received = open_window(app, cx);
        let state = |app: &QuillApp| app.mini_apps.window.as_ref().map(|w| w.write_access);
        let out = app
            .demo_session
            .as_mut()
            .map(|session| {
                session.request(
                    RequestPurpose::Bots(BotsPurpose::CanBotSendMessages { bot_user_id: BOT }),
                    None,
                )
            })
            .expect("the demo session");
        app.with_window(|w| w.write_access = WriteAccess::Checking(out));
        app.poll_mini_apps(cx);
        assert_eq!(state(app), Some(WriteAccess::Checking(out)), "still out");
        for lost in [
            WriteAccess::Checking(RequestId(987_654)),
            WriteAccess::Allowing(RequestId(987_655)),
        ] {
            app.with_window(|w| w.write_access = lost);
            app.poll_mini_apps(cx);
            assert_eq!(state(app), Some(WriteAccess::Idle));
            let (event, data) = reply(&received);
            assert_eq!(event, "write_access_requested");
            assert_eq!(data["status"], "cancelled");
        }
    });
}

/// A `sendWebAppData` whose request left flight with no answer ends with an
/// error note, and does not stay in the list for the life of the screen.
#[gpui_kit::test]
fn a_lost_data_send_ends_with_an_error(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update(&mut vcx, |app, cx| {
        // A request nothing has in flight: dropped, as the stale sweep or
        // a reconnect leaves it.
        app.mini_apps
            .data_sends
            .push(quill::ids::RequestId(987_654));
        assert!(
            !app.poll_mini_apps(cx),
            "the poll has nothing left to wait for"
        );
        assert!(app.mini_apps.data_sends.is_empty());
        assert_eq!(
            app.connection.note().text(),
            quill::lang::tr(quill::lang::keys::Q_MEDIA_COULDNT_SEND_THE_APPS_DATA)
        );
    });
}
