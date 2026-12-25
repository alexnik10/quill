//! Background accounts in the window: the account list badge, and what a
//! click on another account's notification does once it reaches the
//! render (needs the `demo-capture` feature for gpui-kit's test support).
use super::calls::{BackgroundRing, RingNotice, RingPrompt};
use super::{AccountUnread, BackgroundClient, ClientStage, Down, PendingOpen};
use crate::ui::app::QuillApp;
use crate::ui::call_sounds::CallSound;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::DialogKind;
use crate::ui::shell::QuillShell;
use gpui_kit::AppContext;
use gpui_kit::component::Root;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use quill::clock::Instant;
use quill::ids::{AccountKey, ChatId};
use quill::notify::NotificationAction;
use quill::notify_accounts::ChatClick;
use quill::notify_call::{CallNotificationAction, CallPick};
use std::time::Duration;

pub(super) fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, _, vcx) = new_app_shell(cx);
    (app, vcx)
}

fn new_app_shell(
    cx: &mut TestAppContext,
) -> (Entity<QuillApp>, Entity<QuillShell>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some((view, shell.clone()));
        Root::new(shell, window, cx)
    });
    let (app, shell) = slot.borrow().clone().unwrap();
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, shell, vcx)
}

fn ring() -> BackgroundRing {
    BackgroundRing {
        account: other_account(),
        call_id: 77,
        caller: "Alice".into(),
        is_video: false,
        account_name: "Work".into(),
        prompt: RingPrompt::Shown,
        // No OS notification in tests.
        notice: RingNotice::Posted { tag: String::new() },
    }
}

#[gpui_kit::test]
fn a_call_ringing_on_another_account_shows_its_prompt(cx: &mut TestAppContext) {
    let (app, shell, mut vcx) = new_app_shell(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        assert!(!app.background_ring_audible());
        app.background.ringing = Some(ring());
        assert!(app.background_ring_audible());
        assert_eq!(app.background_ring_account(), Some(&other_account()));
        cx.notify();
    });
    vcx.run_until_parked();
    shell.read_with(&vcx, |shell, _| {
        assert_eq!(shell.open_dialog, Some(DialogKind::BackgroundCall));
    });
    // Declining with no running client only stops the ring here.
    app.update_in(&mut vcx, |app, _, cx| {
        app.decline_background_call(cx);
        assert!(app.background_ring_account().is_none());
    });
    vcx.run_until_parked();
    shell.read_with(&vcx, |shell, _| {
        assert_ne!(shell.open_dialog, Some(DialogKind::BackgroundCall));
    });
}

#[gpui_kit::test]
fn a_dismissed_prompt_stops_ringing_in_the_app(cx: &mut TestAppContext) {
    let (app, shell, mut vcx) = new_app_shell(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let mut dismissed = ring();
        dismissed.prompt = RingPrompt::Dismissed;
        app.background.ringing = Some(dismissed);
        cx.notify();
    });
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| assert!(!app.background_ring_audible()));
    shell.read_with(&vcx, |shell, _| {
        assert_ne!(shell.open_dialog, Some(DialogKind::BackgroundCall));
    });
}

#[gpui_kit::test]
fn a_ring_ends_when_the_screen_loses_its_session(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, _| {
        app.calls.sounds.keep_looping(Some(CallSound::Incoming));
        assert_eq!(app.calls.sounds.looping(), Some(CallSound::Incoming));
        // The account logs out: no session, and no ring of another account.
        app.demo_session = None;
        app.live = None;
        app.sync_call_sounds();
        assert_eq!(
            app.calls.sounds.looping(),
            None,
            "the ring and its hold end"
        );
    });
}

#[gpui_kit::test]
fn a_session_less_screen_keeps_another_accounts_ring(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, _| {
        app.demo_session = None;
        app.live = None;
        app.background.ringing = Some(ring());
        app.sync_call_sounds();
        assert_eq!(app.calls.sounds.looping(), Some(CallSound::Incoming));
    });
}

#[gpui_kit::test]
fn the_tick_loops_another_accounts_ringtone_with_no_poll(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        app.background.ringing = Some(ring());
        app.ensure_call_tick(cx);
        assert_eq!(app.calls.sounds.looping(), None);
    });
    vcx.executor().advance_clock(Duration::from_secs(1));
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        assert_eq!(app.calls.sounds.looping(), Some(CallSound::Incoming));
        assert!(app.calls.tick.is_running());
    });
    app.update_in(&mut vcx, |app, _, _| {
        app.background.ringing = None;
    });
    vcx.executor().advance_clock(Duration::from_secs(1));
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        assert!(!app.calls.tick.is_running(), "no ring, no tick");
    });
}

#[gpui_kit::test]
fn an_older_call_summary_does_not_silence_another_accounts_ring(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, _| {
        let Some(session) = app.demo_session.as_deref_mut() else {
            panic!("the demo has a session");
        };
        session.calls.active_call = None;
        // A 1:1 call ended on this account; its window closed with the
        // summary still there.
        session.calls.summary = Some(quill::state::CallSummary {
            call_id: 5,
            user_id: 12,
            is_outgoing: true,
            is_video: false,
            duration_secs: 30,
            had_audio: true,
            end_line: String::new(),
            end: quill::state::CallEnd::Ended,
            rating: quill::state::CallRating::NotNeeded,
            debug_information: quill::state::CallUpload::NotNeeded,
            log: quill::state::CallUpload::NotNeeded,
            final_transport: None,
            reconnect_attempts: 0,
            muted: false,
        });
        app.sync_call_sounds();
        assert_eq!(app.calls.sounds.looping(), None);
        app.background.ringing = Some(ring());
        app.sync_call_sounds();
        assert_eq!(
            app.calls.sounds.looping(),
            Some(CallSound::Incoming),
            "the background call rings"
        );
    });
}

#[gpui_kit::test]
fn the_end_chime_of_a_call_does_not_cut_another_accounts_ring(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, _| {
        app.screen.call_screen.sound_marks = crate::ui::call_sounds::SoundMarks::connected_call(5);
        let Some(session) = app.demo_session.as_deref_mut() else {
            panic!("the demo has a session");
        };
        session.calls.active_call = None;
        session.calls.summary = Some(quill::state::CallSummary {
            call_id: 5,
            user_id: 12,
            is_outgoing: true,
            is_video: false,
            duration_secs: 30,
            had_audio: true,
            end_line: String::new(),
            end: quill::state::CallEnd::Ended,
            rating: quill::state::CallRating::NotNeeded,
            debug_information: quill::state::CallUpload::NotNeeded,
            log: quill::state::CallUpload::NotNeeded,
            final_transport: None,
            reconnect_attempts: 0,
            muted: false,
        });
        app.background.ringing = Some(ring());
        // The call ends while the background ring sounds: the hang-up chime
        // plays over it, and the ring is still what loops afterwards.
        app.sync_call_sounds();
        assert_eq!(app.calls.sounds.looping(), Some(CallSound::Incoming));
        app.sync_call_sounds();
        assert_eq!(app.calls.sounds.looping(), Some(CallSound::Incoming));
    });
}

#[gpui_kit::test]
fn the_main_menu_counts_the_other_accounts(cx: &mut TestAppContext) {
    quill::lang::isolate_thread();
    let (app, mut vcx) = new_app(cx);
    let draw_main_menu = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            window.set_a11y_forced(true);
            window.draw(cx).clear(cx);
            let tree = window.a11y_tree_snapshot().expect("a11y tree");
            tree.nodes
                .into_iter()
                .find(|n| {
                    n.role == gpui_kit::accesskit::Role::Button
                        && n.label
                            .as_deref()
                            .is_some_and(|l| l.starts_with("Main menu"))
                })
                .expect("main-menu button")
        })
    };
    let idle = draw_main_menu(&mut vcx);
    assert_eq!(idle.label.as_deref(), Some("Main menu"));
    assert_eq!(idle.description, None);
    app.update_in(&mut vcx, |app, _, cx| {
        assert!(app.other_accounts_unread().is_none());
        app.background.clients.push(client(Down::SignedOut, 4));
        assert_eq!(app.other_accounts_unread().map(|u| u.count), Some(4));
        // Not signed in on screen (demo): no account name in the title.
        assert!(app.title_account_name().is_none());
        app.notify_sidebar(cx);
        cx.notify();
    });
    vcx.run_until_parked();
    let unread = draw_main_menu(&mut vcx);
    assert_eq!(unread.label.as_deref(), Some("Main menu"));
    assert_eq!(
        unread.description.as_deref(),
        Some("Unread messages in other accounts")
    );
}

/// A demo chat that is not the open one.
fn closed_chat(session: &quill::state::Session) -> ChatId {
    *session
        .main_order
        .iter()
        .find(|chat| Some(**chat) != session.open_chat_id())
        .expect("demo chats")
}

fn other_account() -> AccountKey {
    AccountKey::new("account-1").unwrap()
}

fn client(down: Down, count: u32) -> BackgroundClient {
    BackgroundClient {
        key: other_account(),
        stage: ClientStage::Down(down),
        unread: AccountUnread {
            count,
            muted: false,
        },
    }
}

#[gpui_kit::test]
fn a_pending_open_opens_the_chat_once_its_account_is_on_screen(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let (account, chat_id) = app.read_with(&vcx, |app, _| {
        let session = app.session().expect("demo session");
        (session.account.clone(), closed_chat(session))
    });
    app.update_in(&mut vcx, |app, _, cx| {
        app.background.pending_open = Some(PendingOpen {
            account: account.clone(),
            chat_id,
            action: NotificationAction::Open,
            until: Instant::now() + Duration::from_secs(30),
        });
        cx.notify();
    });
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        assert!(app.background.pending_open.is_none());
        assert_eq!(app.session().and_then(|s| s.open_chat_id()), Some(chat_id));
    });
}

#[gpui_kit::test]
fn a_pending_open_for_another_account_or_too_late_is_dropped(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let chat_id = app.read_with(&vcx, |app, _| closed_chat(app.session().unwrap()));
    for (account, until) in [
        (other_account(), Instant::now() + Duration::from_secs(30)),
        (
            app.read_with(&vcx, |app, _| app.session().unwrap().account.clone()),
            Instant::now()
                .checked_sub(Duration::from_secs(1))
                .unwrap_or_else(Instant::now),
        ),
    ] {
        app.update_in(&mut vcx, |app, _, cx| {
            app.background.pending_open = Some(PendingOpen {
                account,
                chat_id,
                action: NotificationAction::Open,
                until,
            });
            cx.notify();
        });
        vcx.run_until_parked();
        app.read_with(&vcx, |app, _| {
            assert!(app.background.pending_open.is_none());
            assert_ne!(app.session().and_then(|s| s.open_chat_id()), Some(chat_id));
        });
    }
}

#[gpui_kit::test]
fn mark_as_read_on_another_account_never_switches(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let before = app.read_with(&vcx, |app, _| app.session().unwrap().account.clone());
    app.update_in(&mut vcx, |app, _, cx| {
        app.background.clients.push(client(Down::SignedOut, 1));
        app.background.clicks.lock().unwrap().push(ChatClick::new(
            other_account(),
            ChatId(7),
            NotificationAction::MarkRead,
        ));
        app.drain_account_clicks(cx);
        assert!(app.background.clicks.lock().unwrap().is_empty());
        assert!(app.background.pending_open.is_none());
    });
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        assert_eq!(app.session().unwrap().account, before);
    });
}

#[gpui_kit::test]
fn a_click_on_the_account_on_screen_takes_the_usual_path(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let (account, chat_id) = app.read_with(&vcx, |app, _| {
        let session = app.session().unwrap();
        (session.account.clone(), closed_chat(session))
    });
    app.update_in(&mut vcx, |app, _, cx| {
        app.background.clicks.lock().unwrap().push(ChatClick::new(
            account,
            chat_id,
            NotificationAction::Open,
        ));
        app.drain_account_clicks(cx);
        assert!(app.background.clicks.lock().unwrap().is_empty());
        cx.notify();
    });
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        assert_eq!(app.session().and_then(|s| s.open_chat_id()), Some(chat_id));
    });
}

/// Issue #1557: a Linux D-Bus click arrives on `background.clicks` while the
/// main window is inactive/hidden. `drain_account_clicks` must raise the
/// window and schedule a render itself so the chat opens without waiting for
/// manual focus.
#[gpui_kit::test]
fn a_linux_notification_click_while_inactive_raises_the_window_and_opens_the_chat(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app(cx);
    let (account, chat_id) = app.read_with(&vcx, |app, _| {
        let session = app.session().unwrap();
        (session.account.clone(), closed_chat(session))
    });
    vcx.update(|window, cx| crate::ui::link_inbox::note_main_window(window, cx));
    vcx.deactivate_window();
    assert!(!vcx.update(|window, _| window.is_window_active()));
    app.update(&mut vcx, |app, cx| {
        app.background.clicks.lock().unwrap().push(
            ChatClick::new(account, chat_id, NotificationAction::Open)
                .with_activation_token(Some("dbus-tok-1".into())),
        );
        app.drain_account_clicks(cx);
        assert!(app.background.clicks.lock().unwrap().is_empty());
        assert!(app.delivery.notify_clicks.lock().unwrap().is_empty());
    });
    vcx.run_until_parked();
    assert!(
        vcx.update(|window, _| window.is_window_active()),
        "the click raised the inactive main window"
    );
    app.read_with(&vcx, |app, _| {
        assert_eq!(app.session().and_then(|s| s.open_chat_id()), Some(chat_id));
        assert!(app.delivery.pending_open_clicks.is_empty());
    });
}

/// A toast shown for one account, clicked after switching to another: the
/// chat never opens on the account now on screen; the click goes back to
/// the account it was shown for (which switches to it, or, for an account
/// no longer running, does nothing).
#[gpui_kit::test]
fn a_click_after_an_account_switch_runs_on_the_account_it_was_shown_for(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let (shown_for, chat_id) = app.read_with(&vcx, |app, _| {
        let session = app.session().unwrap();
        (session.account.clone(), closed_chat(session))
    });
    app.update_in(&mut vcx, |app, _, cx| {
        // The click arrived while `shown_for` was on screen (a Linux
        // listener thread or a Quill notification window queued it).
        app.delivery
            .notify_clicks
            .lock()
            .unwrap()
            .push(ChatClick::new(
                shown_for.clone(),
                chat_id,
                NotificationAction::Reply,
            ));
        // Then another account came on screen.
        app.session_mut().unwrap().account = other_account();
        app.drain_background_clicks(cx);
        assert!(app.delivery.notify_clicks.lock().unwrap().is_empty());
        assert_eq!(
            app.background.clicks.lock().unwrap().clone(),
            vec![ChatClick::new(
                shown_for.clone(),
                chat_id,
                NotificationAction::Reply,
            )],
            "back to its own account"
        );
        cx.notify();
    });
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        let session = app.session().unwrap();
        assert_eq!(session.account, other_account());
        assert_ne!(
            session.open_chat_id(),
            Some(chat_id),
            "never opened on the account switched to"
        );
        assert!(app.delivery.notify_clicks.lock().unwrap().is_empty());
    });
}

/// TDLib numbers calls per client, so the account on screen and a
/// background account can ring with the same id: a pick on the screen
/// account's toast never answers the background call.
#[gpui_kit::test]
fn a_pick_on_one_accounts_call_leaves_the_same_id_on_another(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let on_screen = app.read_with(&vcx, |app, _| app.session().unwrap().account.clone());
    app.update_in(&mut vcx, |app, window, cx| {
        let ringing = ring();
        let call_id = ringing.call_id;
        app.background.ringing = Some(ringing);
        app.calls.notify_clicks.lock().unwrap().push(CallPick {
            account: on_screen.clone(),
            call_id,
            action: CallNotificationAction::Decline,
        });
        app.flush_background_call_picks(window, cx);
        assert!(
            app.background_ring_account() == Some(&other_account()),
            "the background call still rings"
        );
        assert_eq!(
            app.calls.notify_clicks.lock().unwrap().clone(),
            vec![CallPick {
                account: on_screen.clone(),
                call_id,
                action: CallNotificationAction::Decline,
            }],
            "left for the account on screen"
        );
        // The background account's own pick does reach it.
        app.calls.notify_clicks.lock().unwrap().push(CallPick {
            account: other_account(),
            call_id,
            action: CallNotificationAction::Decline,
        });
        app.flush_background_call_picks(window, cx);
        assert!(app.background_ring_account().is_none());
        assert_eq!(app.calls.notify_clicks.lock().unwrap().len(), 1);
    });
}

/// The on-screen pass of the call picks answers only its own call. A pick
/// for the call ringing on a background account stays queued for that
/// account's pass, and a stale one is dropped.
#[gpui_kit::test]
fn the_on_screen_call_pass_keeps_a_background_accounts_pick(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let on_screen = app.read_with(&vcx, |app, _| app.session().unwrap().account.clone());
    app.update_in(&mut vcx, |app, window, cx| {
        let ringing = ring();
        let call_id = ringing.call_id;
        app.background.ringing = Some(ringing);
        let background_pick = CallPick {
            account: other_account(),
            call_id,
            action: CallNotificationAction::Decline,
        };
        app.calls.notify_clicks.lock().unwrap().extend([
            background_pick.clone(),
            CallPick {
                account: on_screen.clone(),
                call_id,
                action: CallNotificationAction::Accept,
            },
        ]);
        app.answer_call_picks(window, cx);
        assert_eq!(
            app.calls.notify_clicks.lock().unwrap().clone(),
            vec![background_pick],
            "the background pick waits; the stale on-screen one is gone"
        );
        app.flush_background_call_picks(window, cx);
        assert!(app.background_ring_account().is_none(), "declined");
        assert!(app.calls.notify_clicks.lock().unwrap().is_empty());
    });
}

/// Round 13 C finding 4: a call on another account rings under the lock,
/// and the lock screen shows it with Answer and Decline, as tdesktop's call
/// panel stays usable for any account under the lock.
#[gpui_kit::test]
fn a_call_on_another_account_can_be_answered_from_the_lock_screen(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    let (app, mut vcx) = new_app(cx);
    app.update(&mut vcx, |app, cx| {
        app.account.passcode.enabled = true;
        app.lock_by_passcode(cx);
        app.background.ringing = Some(ring());
        cx.notify();
    });
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.run_until_parked();
    let drawn = |vcx: &mut VisualTestContext, id: &'static str| {
        vcx.update(|window, _| window.try_find(id).is_some())
    };
    assert!(drawn(&mut vcx, "lock-background-call-answer"));
    assert!(drawn(&mut vcx, "lock-background-call-decline"));
    vcx.update(|window, cx| window.click("lock-background-call-decline", cx));
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        assert!(app.background_ring_account().is_none(), "declined");
        assert!(app.account.passcode.is_locked(), "still locked");
    });
    vcx.update(|window, cx| window.render_frame(cx));
    assert!(!drawn(&mut vcx, "lock-background-call-answer"));
}

/// A client that is down says why, in the one value that holds no client:
/// only a failed one is started again, and each reads as its status.
#[test]
fn a_down_client_reads_as_its_status_and_only_a_failed_one_retries() {
    use quill::notify_accounts::BackgroundStatus;
    let failed = client(Down::Failed("x".into()), 0);
    assert!(failed.retryable());
    assert_eq!(failed.stage.status(), BackgroundStatus::Failed("x".into()));
    for (down, status) in [
        (Down::NeedsSignIn, BackgroundStatus::NeedsSignIn),
        (Down::SignedOut, BackgroundStatus::SignedOut),
    ] {
        let one = client(down, 0);
        assert!(!one.retryable());
        assert_eq!(one.stage.status(), status);
        assert!(one.live().is_none(), "no client");
    }
}

/// Another account's new message asks for the taskbar flash / Dock bounce
/// when the poll hands it over, not on a render a hidden or minimized
/// window never makes.
#[gpui_kit::test]
fn another_accounts_message_asks_for_attention_without_a_render(cx: &mut TestAppContext) {
    use crate::ui::notifications::attention_asks;
    let (app, mut vcx) = new_app(cx);
    vcx.run_until_parked();
    attention_asks::take();
    app.update(&mut vcx, |app, cx| {
        let drain = quill::notify_accounts::NotifyDrain {
            attention: true,
            ..Default::default()
        };
        app.deliver_background(&other_account(), drain, cx);
    });
    assert_eq!(attention_asks::take(), 1);
    app.update(&mut vcx, |app, cx| {
        let quiet = quill::notify_accounts::NotifyDrain::default();
        app.deliver_background(&other_account(), quiet, cx);
    });
    assert_eq!(
        attention_asks::take(),
        0,
        "a drain with no new message asks nothing"
    );
}

/// Both ways a background account takes the screen ask first; the call
/// keeps ringing and the click waits.
#[gpui_kit::test]
fn answering_another_accounts_call_during_a_recording_asks(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    crate::ui::task_rig_tests::record(&app, &mut vcx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.background.ringing = Some(ring());
        app.answer_background_call(window, cx);
        assert!(app.recording.question().is_some());
        assert!(app.background.ringing.is_some(), "still ringing");
        assert!(app.recording_active());
    });
}

#[gpui_kit::test]
fn a_notification_of_another_account_during_a_recording_asks(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    crate::ui::task_rig_tests::record(&app, &mut vcx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.switch_and_open(
            ChatClick::new(other_account(), ChatId(12), NotificationAction::Open),
            window,
            cx,
        );
        assert!(app.recording.question().is_some());
        assert!(app.background.pending_open.is_none(), "nothing pending yet");
        assert!(app.recording_active());
    });
}
