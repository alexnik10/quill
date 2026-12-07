//! What the passcode lock reaches: a recording stops, a new one is
//! refused, and a link that resolves while locked waits for the unlock.

use std::sync::Arc;

use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use quill::ids::ChatId;
use quill::state::DeepLinkAction;
use quill::voice::VoiceCapture;

use crate::ui::app::QuillApp;
use crate::ui::links_state::PendingOpen;
use crate::ui::recording_state::CaptureFor;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;

const CHAT: ChatId = ChatId(11);
const OTHER: ChatId = ChatId(12);

fn open_chat(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("demo app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(CHAT, window, cx);
        app.recording.open_voice = Arc::new(|| {
            let path = std::env::temp_dir().join("quill-lock-gate-test.ogg");
            Ok(VoiceCapture::preview(path, 1, vec![4]))
        });
    });
    frame(&mut vcx);
    (app, vcx)
}

fn frame(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.run_until_parked();
}

fn lock(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        app.account.passcode.enabled = true;
        app.lock_by_passcode(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn the_tray_toggles_change_nothing_while_locked(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_chat(cx);
    let both = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            (
                app.desktop_notifications_enabled(),
                app.notification_sounds_enabled(),
            )
        })
    };
    let (notifications, sounds) = both(&app, &mut vcx);
    app.update(&mut vcx, |app, cx| {
        app.toggle_notifications_from_tray(cx);
        app.toggle_sounds_from_tray(cx);
    });
    assert_eq!(both(&app, &mut vcx), (!notifications, !sounds), "unlocked");
    lock(&app, &mut vcx);
    app.update(&mut vcx, |app, cx| {
        app.toggle_notifications_from_tray(cx);
        app.toggle_sounds_from_tray(cx);
    });
    assert_eq!(both(&app, &mut vcx), (!notifications, !sounds), "locked");
}

#[gpui_kit::test]
fn locking_stops_a_voice_recording_without_sending_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_chat(cx);
    app.update(&mut vcx, |app, cx| {
        app.start_voice_capture(CaptureFor::Message, cx)
    });
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| assert!(app.recording_active(), "recording"));
    lock(&app, &mut vcx);
    app.read_with(&vcx, |app, _| {
        assert!(app.account.passcode.is_locked());
        assert!(!app.recording_busy(), "the microphone is off");
    });
}

#[gpui_kit::test]
fn no_recording_starts_while_locked(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_chat(cx);
    lock(&app, &mut vcx);
    app.update(&mut vcx, |app, cx| {
        app.start_voice_capture(CaptureFor::Message, cx);
        app.start_video_capture(CaptureFor::Message, false, cx);
    });
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        assert!(!app.recording_busy(), "the start was refused");
    });
}

#[gpui_kit::test]
fn a_link_resolved_while_locked_opens_after_the_unlock(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_chat(cx);
    lock(&app, &mut vcx);
    app.update(&mut vcx, |app, cx| {
        app.links.resolved = Some(crate::ui::links_state::ResolvedLink::open(
            PendingOpen::user(OTHER, DeepLinkAction::OpenUser { user_id: OTHER.0 }),
            None,
        ));
        cx.notify();
    });
    frame(&mut vcx);
    app.read_with(&vcx, |app, _| {
        assert!(app.links.resolved.is_some(), "held");
        assert_eq!(
            app.open_chat_id(),
            Some(CHAT),
            "nothing opened under the lock"
        );
    });
    app.update(&mut vcx, |app, cx| {
        app.account.passcode.force_locked(false);
        cx.notify();
    });
    frame(&mut vcx);
    app.read_with(&vcx, |app, _| {
        assert!(
            app.links.resolved.is_none(),
            "the link ran after the unlock"
        );
    });
}

#[gpui_kit::test]
fn a_mark_as_read_click_waits_for_the_unlock(cx: &mut TestAppContext) {
    use quill::notify::NotificationAction;
    use quill::notify_accounts::ChatClick;
    let (app, mut vcx) = open_chat(cx);
    let click = |app: &QuillApp| {
        ChatClick::new(
            app.session().expect("session").account.clone(),
            OTHER,
            NotificationAction::MarkRead,
        )
    };
    lock(&app, &mut vcx);
    app.update(&mut vcx, |app, cx| {
        let click = click(app);
        app.delivery.notify_clicks.lock().unwrap().push(click);
        app.drain_background_clicks(cx);
        assert_eq!(
            app.delivery.notify_clicks.lock().unwrap().len(),
            1,
            "no read receipt under the lock; the click stays queued"
        );
        app.set_locked(false, cx);
        app.drain_background_clicks(cx);
        assert!(
            app.delivery.notify_clicks.lock().unwrap().is_empty(),
            "unlocked, it runs"
        );
    });
}

/// Sweep r3-11, 21-003: the self-destruct badge tick starts for an open chat
/// with a running countdown, but not behind the lock screen.
#[gpui_kit::test]
fn the_self_destruct_tick_does_not_start_while_locked(cx: &mut TestAppContext) {
    use quill::telegram::envelope::{MessageSelfDestruct, SelfDestructClock, SelfDestructKind};
    let (app, mut vcx) = open_chat(cx);
    app.update(&mut vcx, |app, _| {
        let now = quill::state::unix_ms_now();
        let session = app.demo_session.as_mut().expect("demo session");
        let open = session.open_chat_id().expect("open chat");
        let history = session.histories.get_mut(&open.0).expect("history");
        let message = history.messages.values_mut().next().expect("a message");
        message.self_destruct = Some(MessageSelfDestruct {
            kind: SelfDestructKind::Timer { secs: 600 },
            clock: SelfDestructClock::Counting {
                expires_in_ms: 600_000,
                fetched_at_ms: now,
            },
        });
    });
    lock(&app, &mut vcx);
    app.update(&mut vcx, |app, cx| {
        app.frame.window_active.set(true);
        app.frame.animation_demand.set(0);
        app.ensure_self_destruct_tick(cx);
        assert_eq!(
            app.frame.animation_demand.get(),
            0,
            "locked asks for no tick"
        );
    });
    app.update(&mut vcx, |app, cx| {
        app.set_locked(false, cx);
        app.ensure_self_destruct_tick(cx);
        assert_eq!(
            app.frame.animation_demand.get(),
            1,
            "unlocked: one tick a second"
        );
    });
}

/// Sweep r3-11, 21-003: a hidden or minimized window gets no countdown tick.
#[gpui_kit::test]
fn the_self_destruct_tick_does_not_run_while_the_window_is_hidden(cx: &mut TestAppContext) {
    use quill::telegram::envelope::{MessageSelfDestruct, SelfDestructClock, SelfDestructKind};
    let (app, mut vcx) = open_chat(cx);
    app.update(&mut vcx, |app, cx| {
        let now = quill::state::unix_ms_now();
        let session = app.demo_session.as_mut().expect("demo session");
        let open = session.open_chat_id().expect("open chat");
        let history = session.histories.get_mut(&open.0).expect("history");
        let message = history.messages.values_mut().next().expect("a message");
        message.self_destruct = Some(MessageSelfDestruct {
            kind: SelfDestructKind::Timer { secs: 600 },
            clock: SelfDestructClock::Counting {
                expires_in_ms: 600_000,
                fetched_at_ms: now,
            },
        });
        app.frame.window_active.set(false);
        app.frame.animation_demand.set(0);
        app.ensure_self_destruct_tick(cx);
        assert_eq!(app.frame.animation_demand.get(), 0, "hidden: no tick");
        app.frame.window_active.set(true);
        app.ensure_self_destruct_tick(cx);
        assert_eq!(app.frame.animation_demand.get(), 1, "shown: ticks");
        let targets = app.frame.animation_targets.take();
        assert!(
            !targets.contains(&None),
            "the tick redraws the conversation slice, not the whole app: {targets:?}"
        );
    });
}
