//! Issue #1746: the connection state floats over the window, moves
//! nothing, and says nothing about a short interruption.

use super::{BADGE_CLEAR, DELAY, START_QUIET};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, point,
    px, size,
};
use quill::density::Density;
use quill::ids::AccountKey;
use quill::layout_style::LayoutStyle;
use quill::telegram::envelope::ConnectionState;
use std::time::Duration;

fn open(
    cx: &mut TestAppContext,
    demo: &'static str,
    width: f32,
    height: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    quill::power_saving::isolate_for_tests();
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(width), px(height)), move |window, cx| {
        window.set_test_snapshots_supported(true);
        let view = cx
            .new(|cx| QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(demo))));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("the window built the app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    app.update(&mut vcx, |app, _| app.frame.window_active.set(true));
    frames(&mut vcx);
    (app, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn wait(vcx: &mut VisualTestContext, time: Duration) {
    vcx.executor().advance_clock(time);
    frames(vcx);
}

fn connect(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, state: ConnectionState) {
    app.update(vcx, |app, cx| {
        app.demo_session.as_mut().expect("demo session").connection = state;
        cx.notify();
    });
    frames(vcx);
}

fn pill(vcx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    vcx.update(|window, _| window.try_find("connection-pill").map(|pill| pill.bounds()))
}

/// The composer: Floating's card, or Classic's row.
fn composer_bounds(vcx: &mut VisualTestContext) -> Bounds<Pixels> {
    vcx.debug_bounds("conversation-composer")
        .or_else(|| vcx.debug_bounds("conversation-composer-row"))
        .expect("composer")
}

/// The chat list, the conversation's header and its composer.
fn layout(vcx: &mut VisualTestContext) -> [Bounds<Pixels>; 3] {
    let list = vcx.debug_bounds("chat-list-rows").expect("chat list");
    let header = vcx.debug_bounds("conversation-identity").expect("chat");
    let composer = composer_bounds(vcx);
    [list, header, composer]
}

/// A signed-in window past its quiet start.
fn running(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = open(cx, "ready-chats", 1180., 800.);
    wait(&mut vcx, START_QUIET);
    (app, vcx)
}

#[gpui_kit::test]
fn a_drop_shorter_than_the_delay_draws_nothing(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-short");
    let (app, mut vcx) = running(cx);
    let before = layout(&mut vcx);

    connect(&app, &mut vcx, ConnectionState::Connecting);
    assert_eq!(pill(&mut vcx), None);
    assert_eq!(layout(&mut vcx), before);
    wait(&mut vcx, Duration::from_millis(990));
    assert_eq!(pill(&mut vcx), None);
    connect(&app, &mut vcx, ConnectionState::Ready);
    wait(&mut vcx, DELAY);
    assert_eq!(pill(&mut vcx), None);
    assert_eq!(layout(&mut vcx), before);

    // The next drop waits its own full delay.
    connect(&app, &mut vcx, ConnectionState::Connecting);
    wait(&mut vcx, Duration::from_millis(990));
    assert_eq!(pill(&mut vcx), None);
}

#[gpui_kit::test]
fn a_longer_drop_shows_a_pill_that_moves_nothing_and_goes(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-long");
    let (app, mut vcx) = running(cx);
    let before = layout(&mut vcx);

    connect(&app, &mut vcx, ConnectionState::Connecting);
    wait(&mut vcx, DELAY);
    let shown = pill(&mut vcx).expect("the connection pill");
    assert_eq!(layout(&mut vcx), before);
    let [list, _, composer] = before;
    // Lower left, over the chat list, clear of the unread badges and of
    // the composer.
    assert!(
        shown.bottom() <= px(800.) && shown.bottom() > px(760.),
        "{shown:?}"
    );
    assert!(shown.left() < list.left() + px(20.), "{shown:?} {list:?}");
    assert!(
        shown.right() <= list.right() - px(BADGE_CLEAR),
        "{shown:?} {list:?}"
    );
    assert!(shown.right() < composer.left());

    // Another lost state keeps it up, without a second wait.
    connect(&app, &mut vcx, ConnectionState::Updating);
    assert!(pill(&mut vcx).is_some());

    connect(&app, &mut vcx, ConnectionState::Ready);
    assert_eq!(pill(&mut vcx), None);
    assert_eq!(layout(&mut vcx), before);
}

/// The timer alone brings an idle window back to draw the pill.
#[gpui_kit::test]
fn the_delay_wakes_an_idle_window(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-wake");
    let (app, mut vcx) = running(cx);
    connect(&app, &mut vcx, ConnectionState::Connecting);
    vcx.executor().advance_clock(DELAY);
    vcx.run_until_parked();
    app.read_with(&vcx, |app, cx| {
        let presence = app.frame.surfaces.connection_pill.borrow();
        assert!(presence.peek().is_some(), "no frame was asked for");
        assert!(!presence.moving(crate::ui::surface_reveal::now_in(cx)));
    });
}

#[gpui_kit::test]
fn the_first_seconds_after_start_are_quiet(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-start");
    let (app, mut vcx) = open(cx, "ready-chats", 1180., 800.);
    connect(&app, &mut vcx, ConnectionState::Connecting);
    wait(&mut vcx, Duration::from_millis(2_900));
    assert_eq!(pill(&mut vcx), None);
    wait(&mut vcx, Duration::from_millis(100));
    assert!(pill(&mut vcx).is_some());
}

#[gpui_kit::test]
fn offline_uses_the_same_pill(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-offline");
    let (app, mut vcx) = running(cx);
    let before = layout(&mut vcx);
    connect(&app, &mut vcx, ConnectionState::WaitingForNetwork);
    assert_eq!(pill(&mut vcx), None);
    wait(&mut vcx, DELAY);
    assert!(pill(&mut vcx).is_some());
    assert_eq!(layout(&mut vcx), before);
    assert!(
        vcx.update(|window, _| window.try_find("proxy-strip-settings").is_none()),
        "no proxy link while there is no network"
    );
}

#[gpui_kit::test]
fn the_proxy_link_in_the_pill_opens_the_proxy_settings(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-proxy");
    let (app, mut vcx) = running(cx);
    connect(&app, &mut vcx, ConnectionState::ConnectingToProxy);
    wait(&mut vcx, DELAY);
    let shown = pill(&mut vcx).expect("the connection pill");
    let link = vcx.update(|window, _| window.find("proxy-strip-settings").bounds());
    assert!(shown.contains(&link.center()), "{shown:?} {link:?}");
    vcx.update(|window, cx| window.click("proxy-strip-settings", cx));
    frames(&mut vcx);
    app.read_with(&vcx, |app, _| {
        assert!(app.settings.open(), "the proxy list is a Settings page");
    });
}

#[gpui_kit::test]
fn a_click_beside_the_pill_reaches_the_chat_list(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-beside");
    // Short enough that the rows reach the bottom of the window.
    let (app, mut vcx) = open(cx, "ready-chats", 1180., 420.);
    wait(&mut vcx, START_QUIET);
    connect(&app, &mut vcx, ConnectionState::Connecting);
    wait(&mut vcx, DELAY);
    let shown = pill(&mut vcx).expect("the connection pill");
    let before = app.read_with(&vcx, |app, _| app.open_chat_id());
    vcx.simulate_click(
        point(shown.right() + px(12.), shown.center().y),
        Modifiers::none(),
    );
    frames(&mut vcx);
    let after = app.read_with(&vcx, |app, _| app.open_chat_id());
    assert_ne!(after, before, "the row beside the pill took the click");
}

/// The header's card or row, the message rows' pane, and the composer.
fn chat_layout(vcx: &mut VisualTestContext) -> [Bounds<Pixels>; 3] {
    let header = vcx.debug_bounds("conversation-header").expect("header");
    let messages = vcx.debug_bounds("conversation-slot").expect("messages");
    [header, messages, composer_bounds(vcx)]
}

fn header_state(vcx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    vcx.debug_bounds("header-connection")
}

fn styled(
    cx: &mut TestAppContext,
    style: LayoutStyle,
    width: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = open(cx, "ready-chats", width, 800.);
    app.update(&mut vcx, |app, cx| {
        app.appearance.layout = style;
        cx.notify();
    });
    wait(&mut vcx, START_QUIET);
    (app, vcx)
}

/// One column with a chat open: the header says it, after the same delay,
/// and nothing covers a message or moves. The demo chat has no status
/// line of its own; a muted one has.
#[gpui_kit::test]
fn one_column_says_it_in_the_chat_header(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-narrow");
    let looks = [LayoutStyle::Classic, LayoutStyle::Floating]
        .into_iter()
        .flat_map(|style| [(style, Density::default()), (style, Density::Compact)]);
    for (style, density) in looks {
        for muted in [false, true] {
            let (app, mut vcx) = styled(cx, style, 560.);
            app.update(&mut vcx, |app, cx| {
                app.appearance.density = density;
                cx.notify();
            });
            frames(&mut vcx);
            if muted {
                mute_open_chat(&app, &mut vcx);
            }
            assert!(app.read_with(&vcx, |app, _| app.shell_layout().one_column));
            let identity = vcx.debug_bounds("conversation-identity").expect("title");
            let before = chat_layout(&mut vcx);

            connect(&app, &mut vcx, ConnectionState::ConnectingToProxy);
            wait(&mut vcx, Duration::from_millis(990));
            assert_eq!(
                header_state(&mut vcx),
                None,
                "{style:?} {density:?}: the same delay"
            );
            wait(&mut vcx, Duration::from_millis(10));
            let state = header_state(&mut vcx).expect("the header says it");
            assert_eq!(
                pill(&mut vcx),
                None,
                "{style:?} {density:?}: nothing over the messages"
            );
            assert_eq!(
                chat_layout(&mut vcx),
                before,
                "{style:?} {density:?} muted {muted}"
            );
            // Wider than the title, perhaps; as high.
            let now = vcx.debug_bounds("conversation-identity").expect("title");
            assert_eq!(
                (now.origin, now.size.height),
                (identity.origin, identity.size.height),
                "{style:?} {density:?} muted {muted}"
            );
            let [_, messages, composer] = before;
            assert!(state.bottom() <= composer.top(), "{state:?} {composer:?}");
            let [header, ..] = before;
            assert!(
                state.bottom() <= header.bottom() && state.right() <= header.right(),
                "{style:?} {density:?} muted {muted}: inside the header: {state:?} {header:?} {messages:?}"
            );

            connect(&app, &mut vcx, ConnectionState::Ready);
            assert_eq!(header_state(&mut vcx), None);
            assert_eq!(chat_layout(&mut vcx), before);
        }
    }
}

fn mute_open_chat(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let chat = session.open_chat_id().expect("an open chat").0;
        session
            .chats
            .get_mut(&chat)
            .expect("chat")
            .notification_settings
            .mute_for = i32::MAX;
        cx.notify();
    });
    frames(vcx);
}

/// Back on the chat list the pill is there, with its proxy link.
#[gpui_kit::test]
fn going_back_to_the_list_shows_the_pill(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-back");
    let (app, mut vcx) = styled(cx, LayoutStyle::Classic, 560.);
    connect(&app, &mut vcx, ConnectionState::ConnectingToProxy);
    wait(&mut vcx, DELAY);
    assert_eq!(pill(&mut vcx), None);
    vcx.update(|window, cx| app.update(cx, |app, cx| app.step_back(window, cx)));
    frames(&mut vcx);
    assert!(pill(&mut vcx).is_some(), "at once: the delay has passed");
    assert_eq!(header_state(&mut vcx), None);
    assert!(vcx.update(|window, _| window.try_find("proxy-strip-settings").is_some()));
}

#[gpui_kit::test]
fn a_composer_that_grows_in_one_column_stays_uncovered(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-grow");
    let (app, mut vcx) = styled(cx, LayoutStyle::Classic, 560.);
    connect(&app, &mut vcx, ConnectionState::Connecting);
    wait(&mut vcx, DELAY);
    let small = composer_bounds(&mut vcx);
    let header = vcx.debug_bounds("conversation-header");
    app.update_in(&mut vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| {
            input.set_value("one\ntwo\nthree\nfour\nfive", window, cx)
        });
    });
    frames(&mut vcx);
    frames(&mut vcx);
    let grown = composer_bounds(&mut vcx);
    assert!(grown.size.height > small.size.height, "{small:?} {grown:?}");
    assert_eq!(pill(&mut vcx), None);
    assert!(header_state(&mut vcx).is_some());
    assert_eq!(vcx.debug_bounds("conversation-header"), header);
}

/// Behind another app the frame clock stands still, so the pill must not
/// wait for it to slide in: it would stay at its first, invisible frame.
#[gpui_kit::test]
fn a_window_behind_another_app_shows_the_pill_at_once(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-behind");
    let _motion = crate::ui::surface_reveal::enable_test_motion();
    let (app, mut vcx) = running(cx);
    app.update(&mut vcx, |app, _| app.frame.window_active.set(false));
    vcx.update(|_, cx| cx.set_reduce_motion(false));
    app.update(&mut vcx, |app, cx| {
        app.demo_session.as_mut().expect("demo session").connection =
            ConnectionState::WaitingForNetwork;
        cx.notify();
    });
    vcx.run_until_parked();
    vcx.executor().advance_clock(DELAY);
    vcx.run_until_parked();
    app.read_with(&vcx, |app, cx| {
        let presence = app.frame.surfaces.connection_pill.borrow();
        assert!(!app.frame.window_active.get(), "the premise");
        assert!(presence.peek().is_some());
        assert!(!presence.moving(crate::ui::surface_reveal::now_in(cx)));
    });
}

#[gpui_kit::test]
fn a_hidden_chat_list_says_it_in_the_chat_header(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-hidden-list");
    let (app, mut vcx) = running(cx);
    hide_list(&app, &mut vcx);
    let before = chat_layout(&mut vcx);
    assert!(before[2].left() < px(20.), "the list is hidden: {before:?}");

    connect(&app, &mut vcx, ConnectionState::Connecting);
    wait(&mut vcx, DELAY);
    assert!(header_state(&mut vcx).is_some());
    assert_eq!(pill(&mut vcx), None);
    assert_eq!(chat_layout(&mut vcx), before);
}

/// Set, not toggled: a toggle is saved to the window state, which the
/// tests of this process share.
fn hide_list(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        app.frame.sidebar =
            crate::ui::sidebar_reveal::SidebarReveal::new(true, quill::clock::Instant::now());
        cx.notify();
    });
    frames(vcx);
}

/// With the list hidden beside a forum's topics, the topics are at the
/// lower left: the pill lies over that column and keeps inside it.
#[gpui_kit::test]
fn a_hidden_list_beside_forum_topics_keeps_the_pill_on_them(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-forum");
    let (app, mut vcx) = open(cx, "ready-forum-topics", 1180., 800.);
    wait(&mut vcx, START_QUIET);
    hide_list(&app, &mut vcx);
    let topics = vcx.debug_bounds("forum-column").expect("the topic column");
    assert!(topics.left() < px(20.), "{topics:?}");

    connect(&app, &mut vcx, ConnectionState::ConnectingToProxy);
    wait(&mut vcx, DELAY);
    let shown = pill(&mut vcx).expect("the connection pill");
    assert!(
        shown.bottom() > px(760.),
        "not at composer height: {shown:?}"
    );
    assert!(
        shown.right() <= topics.right() - px(BADGE_CLEAR),
        "{shown:?} {topics:?}"
    );
    assert_eq!(header_state(&mut vcx), None);
}

/// Nothing is drawn over Settings, in any width: tdesktop's is a layer
/// above the window the widget lives in.
#[gpui_kit::test]
fn settings_has_nothing_over_it(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-settings");
    let _motion = crate::ui::surface_reveal::enable_test_motion();
    for width in [1180., 560.] {
        let (app, mut vcx) = styled(cx, LayoutStyle::Classic, width);
        vcx.update(|window, _| window.activate_window());
        if width < 600. {
            // The chat list, where the pill is in one column.
            vcx.update(|window, cx| app.update(cx, |app, cx| app.step_back(window, cx)));
            frames(&mut vcx);
        }
        connect(&app, &mut vcx, ConnectionState::ConnectingToProxy);
        wait(&mut vcx, DELAY);
        wait(&mut vcx, Duration::from_millis(500));
        let shown = pill(&mut vcx).expect("the connection pill");

        app.update(&mut vcx, |app, cx| {
            app.open_settings(None, cx);
            cx.notify();
        });
        // At once, not sliding out over the page: no time passes.
        frames(&mut vcx);
        assert_eq!(pill(&mut vcx), None, "{width}");

        app.update(&mut vcx, |app, cx| {
            app.close_settings();
            cx.notify();
        });
        // And back at once, in place: the delay is not started over.
        frames(&mut vcx);
        assert_eq!(pill(&mut vcx), Some(shown), "{width}");
        connect(&app, &mut vcx, ConnectionState::Ready);
    }
}

/// The account switched to has not lost anything yet: it waits out its
/// own delay.
#[gpui_kit::test]
fn an_account_switch_starts_the_delay_over(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pill-switch");
    let (app, mut vcx) = running(cx);
    for already_shown in [false, true] {
        connect(&app, &mut vcx, ConnectionState::Connecting);
        wait(
            &mut vcx,
            if already_shown {
                DELAY
            } else {
                Duration::from_millis(600)
            },
        );
        assert_eq!(pill(&mut vcx).is_some(), already_shown);
        app.update_in(&mut vcx, |app, window, cx| {
            app.switch_account(&AccountKey("other".into()), "", window, cx);
        });
        frames(&mut vcx);
        assert_eq!(pill(&mut vcx), None, "the old account's wait is gone");
        wait(&mut vcx, Duration::from_millis(990));
        assert_eq!(pill(&mut vcx), None);
        wait(&mut vcx, Duration::from_millis(10));
        assert!(pill(&mut vcx).is_some());
        connect(&app, &mut vcx, ConnectionState::Ready);
    }
}
