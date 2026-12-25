//! The notification windows in the UI (needs the `demo-capture` feature for
//! gpui-kit's test support): the stack, the queue behind the count, "Hide
//! all", and clicks. Nothing leaves the app: no connection, and the app
//! data root is a temp directory.
use super::ViewEvent;
use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::ids::ChatId;
use quill::notify::custom::NotifyPlatform;
use quill::notify::{NotificationAction, OsNotification};

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let root = quill::scratch::process_dir("quill-notify-windows");
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("ready-privacy")),
            )
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone();
    let Some(app) = app else {
        panic!("the window builder did not run");
    };
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn message(chat: i64) -> OsNotification {
    OsNotification {
        chat_id: ChatId(chat),
        message_id: None,
        reacted_message: None,
        topic_id: None,
        title: format!("Chat {chat}"),
        body: "Hello".into(),
    }
}

#[gpui_kit::test]
fn the_count_limits_the_stack_and_the_rest_wait(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        for chat in 1..=4 {
            app.show_custom_notification(&me, message(chat), None, None, false, false, cx);
        }
    });
    vcx.run_until_parked();
    app.read_with(vcx, |app, _| {
        let windows = &app.delivery.windows;
        assert_eq!(windows.live(), 3, "three by default");
        assert_eq!(windows.queue.len(), 1);
        assert!(windows.hide_all.is_some(), "Hide all shows with a queue");
        let shifts: Vec<f32> = windows.shown.iter().map(|s| s.popup.shift.to).collect();
        assert!(
            shifts.windows(2).all(|pair| pair[0] > pair[1]),
            "newest nearest the corner"
        );
    });

    // Reading a shown chat makes room for the queued one.
    app.update(vcx, |app, cx| {
        app.clear_custom_notifications(&me, ChatId(1), cx)
    });
    app.read_with(vcx, |app, _| {
        let windows = &app.delivery.windows;
        assert_eq!(windows.live(), 3);
        assert!(windows.queue.is_empty());
        assert!(
            windows
                .shown
                .iter()
                .any(|s| s.key == (me.clone(), ChatId(4)) && !s.unlinked())
        );
    });

    // A newer message of a shown chat replaces its window.
    app.update(vcx, |app, cx| {
        app.show_custom_notification(&me, message(2), None, None, false, false, cx)
    });
    app.read_with(vcx, |app, _| {
        let live: Vec<_> = app
            .delivery
            .windows
            .shown
            .iter()
            .filter(|s| !s.unlinked() && s.key == (me.clone(), ChatId(2)))
            .collect();
        assert_eq!(live.len(), 1);
    });
}

#[gpui_kit::test]
fn a_click_opens_the_chat_and_hide_all_clears(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        app.show_custom_notification(&me, message(7), None, None, false, true, cx);
        app.show_custom_notification(&me, message(8), None, None, false, true, cx);
    });
    app.update(vcx, |app, cx| {
        let id = app
            .delivery
            .windows
            .shown
            .first()
            .map(|s| s.id)
            .unwrap_or(0);
        app.notify_window_event(id, ViewEvent::Activate, cx);
        // Read before the next frame hands the click on.
        let clicks = app.delivery.pending_open_clicks.clone();
        assert_eq!(
            clicks,
            vec![quill::notify_accounts::ChatClick::new(
                me.clone(),
                ChatId(7),
                NotificationAction::Open,
            )]
        );
        assert_eq!(app.delivery.windows.live(), 1);
    });
    app.update(vcx, |app, cx| {
        app.notify_window_event(0, ViewEvent::HideAll, cx);
    });
    app.read_with(vcx, |app, _| {
        assert_eq!(app.delivery.windows.live(), 0);
        assert!(app.delivery.windows.queue.is_empty());
    });
    app.update(vcx, |app, cx| app.close_all_notify_windows(cx));
    app.read_with(vcx, |app, _| {
        assert!(app.delivery.windows.shown.is_empty());
        assert!(app.delivery.windows.hide_all.is_none());
    });
}

fn shown_id(app: &QuillApp, chat: i64) -> u64 {
    app.delivery
        .windows
        .shown
        .iter()
        .find(|s| s.key.1 == ChatId(chat) && !s.unlinked())
        .map(|s| s.id)
        .unwrap_or(0)
}

fn fading(app: &QuillApp, id: u64) -> bool {
    app.delivery
        .windows
        .shown
        .iter()
        .any(|s| s.id == id && s.popup.hiding())
}

/// A new message of the chat whose window has a reply being typed does
/// not take that window away: the reply and its text stay.
#[gpui_kit::test]
fn a_new_message_keeps_the_window_being_replied_in(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        app.show_custom_notification(&me, message(7), None, None, false, true, cx);
        let id = shown_id(app, 7);
        app.notify_window_event(id, ViewEvent::ReplyOpened, cx);
        app.show_custom_notification(&me, message(7), None, None, false, true, cx);
        let replying = app.delivery.windows.shown.iter().find(|s| s.id == id);
        assert!(
            replying.is_some_and(|s| s.replying() && !s.unlinked() && !s.popup.hiding()),
            "the window being replied in stays up"
        );
        let live = app
            .delivery
            .windows
            .shown
            .iter()
            .filter(|s| s.key.1 == ChatId(7) && !s.unlinked())
            .count();
        assert_eq!(live, 2, "the new message shows beside it");
    });
}

/// Clicking one window while the pointer rests on it: that window goes
/// without a leave event, so the others start hiding as if the pointer
/// had left (tdesktop #28813). Before, the hover had cleared their timers
/// and they stayed up until hovered and left.
#[gpui_kit::test]
fn a_window_clicked_under_the_pointer_lets_the_others_fade(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        app.show_custom_notification(&me, message(7), None, None, false, false, cx);
        app.show_custom_notification(&me, message(8), None, None, false, false, cx);
        let now = cx.background_executor().now();
        let later = now + std::time::Duration::from_secs(600);
        // The user was back at the computer: both are due later.
        for shown in app.delivery.windows.shown.iter_mut() {
            shown.hold = super::hold::Hold::Lingering { hide_at: later };
        }
        let (x, y) = (shown_id(app, 7), shown_id(app, 8));
        app.notify_window_event(x, ViewEvent::Hover(true), cx);
        app.notify_settle_hiding(later);
        assert!(!fading(app, y), "nothing fades under the pointer");
        app.notify_window_event(x, ViewEvent::Activate, cx);
        assert_eq!(app.delivery.windows.hovered, None, "the hold went with it");
        app.notify_settle_hiding(later);
        assert!(fading(app, y), "the other window fades");
        // Hovering it again stops the fade; leaving starts it again.
        app.notify_window_event(y, ViewEvent::Hover(true), cx);
        assert!(!fading(app, y));
        app.notify_window_event(y, ViewEvent::Hover(false), cx);
        assert!(fading(app, y));
    });
}

/// A poll hands out what it queued itself: a hidden or minimized main
/// window does not draw, so nothing may wait for its render.
#[gpui_kit::test]
fn a_queued_notification_shows_before_any_window_draws(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        let drain = quill::notify_accounts::NotifyDrain {
            notifications: vec![quill::notify::QueuedNotification {
                chat_id: ChatId(5),
                message_id: None,
                reacted_message: None,
                topic_id: None,
                title: "Chat 5".into(),
                body: "Hello".into(),
                count: 1,
                sound: None,
                photo: None,
            }],
            attention: true,
            ..Default::default()
        };
        app.hand_out_notifications(drain, None, cx);
        // Still inside one update: no window has drawn since.
        assert_eq!(app.delivery.windows.live(), 1);
        assert!(
            app.delivery
                .windows
                .shown
                .iter()
                .any(|s| s.key == (me.clone(), ChatId(5)))
        );
    });
}

/// A real click on a notification window (issue #1401). It brings the
/// main window forward, never the notification window itself; and a key
/// that still lands in one (on Windows, GPUI's activation sends Alt to the
/// window it activates) finds the kit's window state there, as app-wide
/// key handlers ask every window about its dialogs.
#[gpui_kit::test]
fn clicking_a_notification_window_opens_the_chat(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        app.show_custom_notification(&me, message(7), None, None, false, true, cx);
    });
    vcx.run_until_parked();
    let handle = app.read_with(vcx, |app, _| {
        app.delivery
            .windows
            .shown
            .first()
            .and_then(|s| s.popup.handle())
    });
    let Some(handle) = handle else {
        panic!("no notification window opened");
    };
    let mut popup = VisualTestContext::from_window(handle.into(), cx);
    popup.run_until_parked();
    popup.simulate_click(
        gpui_kit::point(px(120.), px(40.)),
        gpui_kit::Modifiers::none(),
    );
    popup.run_until_parked();
    vcx.run_until_parked();
    app.read_with(vcx, |app, _| {
        assert_eq!(app.delivery.windows.live(), 0, "the clicked window closes");
    });
    assert!(
        !popup.update(|window, _| window.is_window_active()),
        "the click never activates the notification window"
    );

    popup.simulate_modifiers_change(gpui_kit::Modifiers::alt());
    popup.simulate_modifiers_change(gpui_kit::Modifiers::none());
    popup.simulate_keystrokes("a escape up");
    popup.run_until_parked();
}

#[gpui_kit::test]
fn the_corner_preview_ends_with_the_page_that_showed_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.notify_corner_preview(Some(quill::notify::custom::ScreenCorner::TopLeft), cx);
    });
    app.read_with(vcx, |app, _| {
        assert!(
            app.delivery.windows.demo.to.abs() < f32::EPSILON,
            "the real notifications dim while a corner is previewed"
        );
    });
    // Leaving the Notifications page ends it; no hover-out is needed.
    app.update(vcx, |app, _| app.leave_notification_settings());
    app.read_with(vcx, |app, _| {
        assert!((app.delivery.windows.demo.to - 1.0).abs() < f32::EPSILON);
        assert!(
            app.delivery
                .windows
                .samples
                .iter()
                .all(|(_, popup)| popup.hiding()),
            "the sample windows are going"
        );
    });
}

/// A window that was read or closed while a reply was being typed in it is
/// fading out: it no longer holds the others' fade.
#[gpui_kit::test]
fn a_cleared_window_does_not_count_as_replying(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        app.show_custom_notification(&me, message(7), None, None, false, true, cx);
        let id = shown_id(app, 7);
        app.notify_window_event(id, ViewEvent::ReplyOpened, cx);
        assert!(app.delivery.windows.any_replying());
        // The chat is read elsewhere.
        app.clear_custom_notifications(&me, ChatId(7), cx);
        assert!(!app.delivery.windows.any_replying());
        assert!(!app.delivery.windows.held());
        // Replying again in a window that is leaving does not hold either.
        app.notify_window_event(id, ViewEvent::ReplyOpened, cx);
        assert!(!app.delivery.windows.any_replying());
    });
}

/// tdesktop `checkLastInput`: a notification that waits for the user looks
/// at the OS idle clock every `INPUT_CHECK_MS` with nothing else to wake it,
/// so input after it appeared starts the hide within one check, however long
/// the wait has been.
#[gpui_kit::test]
fn a_waiting_notification_sees_the_next_input_within_one_check(cx: &mut TestAppContext) {
    use quill::notify::custom::INPUT_CHECK_MS;
    use std::time::Duration;
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        // Nobody has touched the computer for ages.
        app.delivery.windows.idle_ms = || Some(u64::MAX >> 20);
        app.show_custom_notification(&me, message(7), None, None, false, false, cx);
    });
    let waiting = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            app.delivery.windows.shown.first().map(|s| s.hold.waiting())
        })
    };
    // A long wait with no input: it keeps waiting, and the clock goes on.
    let frame = Duration::from_millis(16);
    for _ in 0..(120_000 / 16) {
        vcx.executor().advance_clock(frame);
        vcx.run_until_parked();
    }
    assert_eq!(waiting(&app, vcx), Some(true), "no cap ends the wait");
    // The user types in another app; nothing else wakes the clock.
    app.update(vcx, |app, _| app.delivery.windows.idle_ms = || Some(0));
    let mut spent = Duration::ZERO;
    while waiting(&app, vcx) == Some(true) && spent < Duration::from_secs(5) {
        vcx.executor().advance_clock(frame);
        vcx.run_until_parked();
        spent += frame;
    }
    assert_eq!(waiting(&app, vcx), Some(false), "the input was seen");
    assert!(
        spent <= Duration::from_millis(INPUT_CHECK_MS) + frame,
        "within one check period: {spent:?}"
    );
}

/// tdesktop's `_inputCheckTimer` runs only while a notification waits for
/// input. A popup the pointer holds, with no deadline due, wakes nothing.
#[gpui_kit::test]
fn a_hovered_popup_that_is_not_waiting_leaves_the_clock_stopped(cx: &mut TestAppContext) {
    use super::Hold;
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        app.show_custom_notification(&me, message(7), None, None, false, false, cx);
        let id = shown_id(app, 7);
        let now = cx.background_executor().now();
        let windows = &mut app.delivery.windows;
        assert!(matches!(windows.clock, super::Clock::Running { .. }));
        for shown in windows.shown.iter_mut() {
            shown.hold = Hold::Lingering { hide_at: now };
        }
        windows.hovered = Some(id);
        assert_eq!(windows.next_step(now), None);
        assert!(matches!(windows.clock, super::Clock::Stopped));
    });
}

/// A corner sample alone does not need the clock's input poll either.
#[gpui_kit::test]
fn a_corner_sample_alone_leaves_the_clock_stopped(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.notify_corner_preview(Some(quill::notify::custom::ScreenCorner::TopLeft), cx);
        let now = cx.background_executor().now();
        let windows = &mut app.delivery.windows;
        assert_eq!(windows.next_step(now), None);
        assert!(matches!(windows.clock, super::Clock::Stopped));
    });
}

/// The same state with the popup waiting for input keeps the poll.
#[gpui_kit::test]
fn a_waiting_popup_keeps_the_input_poll(cx: &mut TestAppContext) {
    use quill::notify::custom::INPUT_CHECK_MS;
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        app.show_custom_notification(&me, message(7), None, None, false, false, cx);
        let id = shown_id(app, 7);
        let windows = &mut app.delivery.windows;
        windows.hovered = Some(id);
        assert_eq!(
            windows.next_step(cx.background_executor().now()),
            Some(std::time::Duration::from_millis(INPUT_CHECK_MS))
        );
        assert!(matches!(windows.clock, super::Clock::Running { .. }));
    });
}

impl super::NotifyWindows {
    /// The (account, chat) of every notification shown and not unlinked.
    pub(in crate::ui) fn shown_keys(&self) -> Vec<(quill::ids::AccountKey, ChatId)> {
        self.shown
            .iter()
            .filter(|s| !s.unlinked())
            .map(|s| s.key.clone())
            .collect()
    }
}

/// Two popups that close in one step leave the "Hide all" window fading:
/// the clock keeps running until that fade ends, then stops.
#[gpui_kit::test]
fn the_step_that_closes_the_last_popups_keeps_the_clock_for_hide_all(cx: &mut TestAppContext) {
    use super::Hold;
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    app.update(vcx, |app, cx| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
        app.show_custom_notification(&me, message(7), None, None, false, false, cx);
        app.show_custom_notification(&me, message(8), None, None, false, false, cx);
        // Both waited for the user and share one deadline; their slow
        // fades began long enough ago to be done.
        let start = cx.background_executor().now();
        let began = start
            .checked_sub(std::time::Duration::from_secs(60))
            .unwrap_or(start);
        let windows = &mut app.delivery.windows;
        assert!(windows.hide_all.is_some(), "two popups show Hide all");
        // The entrance slides and fades are over.
        for popup in app.all_popups_mut() {
            popup.shift.start = began;
            popup.opacity.start = began;
        }
        let windows = &mut app.delivery.windows;
        for shown in windows.shown.iter_mut() {
            shown.hold = Hold::Lingering { hide_at: start };
            shown.popup.hide(true, began);
        }
        assert!(app.notify_windows_tick(cx).is_some());
        let windows = &mut app.delivery.windows;
        assert!(windows.shown.is_empty());
        assert!(windows.hide_all.as_ref().is_some_and(|p| p.hiding()));
        assert!(
            matches!(windows.clock, super::Clock::Running { .. }),
            "Hide all is still fading"
        );
        if let Some(hide_all) = windows.hide_all.as_mut() {
            hide_all.hide(false, began);
        }
        assert!(app.notify_windows_tick(cx).is_some());
        assert!(app.delivery.windows.hide_all.is_none());
        assert_eq!(app.notify_windows_tick(cx), None);
        assert!(matches!(app.delivery.windows.clock, super::Clock::Stopped));
    });
}

/// Issue #1734, the interface scale changed while windows are up: a corner
/// sample alone leaves the clock stopped, and it still moves and resizes.
#[gpui_kit::test]
fn a_new_interface_scale_places_the_windows_at_once(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let frame = Duration::from_millis(16);
    let settle = |vcx: &mut VisualTestContext| {
        for _ in 0..60 {
            vcx.executor().advance_clock(frame);
            vcx.run_until_parked();
        }
    };
    app.update(vcx, |app, cx| {
        app.notify_corner_preview(Some(quill::notify::custom::ScreenCorner::BottomRight), cx);
    });
    settle(vcx);
    let screen = vcx.update(|_, cx| cx.primary_display().map(|d| d.visible_bounds()));
    let Some(screen) = screen else {
        panic!("the test platform has a display");
    };
    let placed = |vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            assert!(matches!(app.delivery.windows.clock, super::Clock::Stopped));
            let samples = app.delivery.windows.samples.iter();
            samples.map(|(_, p)| p.placed).collect::<Vec<_>>()
        })
    };
    // The newest window of the stack, 6 and 7 points from the corner.
    let expected = |zoom: f32| {
        Some(placed_at(
            (screen.right().as_f32() - 326. * zoom).round(),
            (screen.bottom().as_f32() - 87. * zoom).round(),
            320. * zoom,
            80. * zoom,
            screen,
        ))
    };
    assert_eq!(placed(vcx).first(), Some(&expected(1.)));

    for pct in [150, 75] {
        app.update(vcx, |app, cx| {
            app.appearance.interface_scale_pct = pct;
            app.apply_appearance(cx);
        });
        settle(vcx);
        let zoom = f32::from(pct) / 100.;
        assert_eq!(placed(vcx).first(), Some(&expected(zoom)), "at {pct}%");
    }
    crate::ui::interface_zoom::set_initial_zoom(1.);
}

/// A window placed at `x, y` with that size: the display's logical pixels
/// on macOS and X11.
#[cfg(not(target_os = "windows"))]
fn placed_at(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    _screen: gpui_kit::Bounds<gpui_kit::Pixels>,
) -> super::position::Target {
    gpui_kit::Bounds {
        origin: gpui_kit::point(px(x), px(y)),
        size: size(px(width), px(height)),
    }
}

/// On Windows: device pixels with the usable area. The test display is at
/// 100%, so a device pixel is a logical one.
#[cfg(target_os = "windows")]
fn placed_at(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    screen: gpui_kit::Bounds<gpui_kit::Pixels>,
) -> super::position::Target {
    super::position::Target {
        content: quill::notify::custom::DeviceRect {
            x: x as i32,
            y: y as i32,
            width: width as i32,
            height: height as i32,
        },
        work: quill::notify::custom::Rect {
            x: screen.origin.x.as_f32(),
            y: screen.origin.y.as_f32(),
            width: screen.size.width.as_f32(),
            height: screen.size.height.as_f32(),
        },
    }
}
