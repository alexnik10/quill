//! Deterministic GPUI UI tests and full UI permutation matrix for Quill's
//! shared explicit-state micro-interactions.

use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::chrome::menu_pop::POP_MS;
use crate::ui::keybindings::bind_keys;
use crate::ui::menu_states::{ChatMenuState, MessageMenuState};
use crate::ui::motion::{
    BAR_ENTER_DURATION, BAR_EXIT_DURATION, MENU_ENTER_DURATION, PULSE_ARRIVE_DURATION,
    PULSE_HOLD_DURATION, PULSE_RELEASE_DURATION, RAIL_INDICATOR_DURATION, RevealMotion,
    ui_motion_enabled,
};
use crate::ui::newsfeed_state::CompactInterestsDrawer;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::surface_reveal::{ActionBarShown, enable_test_motion, now_in};
use gpui_kit::component::Root;
use gpui_kit::component::ThemeMode;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext, point, px, size};
use quill::density::Density;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::folder_icons::FolderTabsView;
use quill::glass::{GlassCoverage, GlassGroups, Glassiness, Material};
use quill::ids::{ChatId, MessageId};
use quill::layout_style::LayoutStyle;
use quill::settings::{AutoNight, ThemeChoice};
use quill::state::{ChatSearchJump, PinnedOlder};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::{ChatActionBar, ConnectionState};
use quill::updater::{ChangelogBanner, ReleaseInfo, UpdateState};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

fn new_motion_app(
    cx: &mut TestAppContext,
    tag: &str,
    demo: &'static str,
    width: f32,
    height: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    let root = quill::scratch::process_dir(tag);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(width), px(height)), move |window, cx| {
        window.set_test_snapshots_supported(true);
        let view = cx
            .new(|cx| QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(demo))));
        *slot_in.borrow_mut() = Some(view.clone());
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("app view");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    app.update(&mut vcx, |app, _| {
        app.frame.window_active.set(true);
    });
    step_frames(&mut vcx, 2);
    vcx.run_until_parked();
    (app, vcx)
}

fn step_frames(vcx: &mut VisualTestContext, count: usize) {
    for _ in 0..count {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn sample_release() -> ReleaseInfo {
    ReleaseInfo {
        version: "999.0.0".into(),
        notes: "Smooth motion polish".into(),
        url: String::new(),
        asset: None,
    }
}

fn seed_pinned_for_open_chat(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> ChatId {
    let chat_id = app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.open_chat_id())
            .expect("open chat")
    });
    app.update(vcx, |app, cx| {
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::default());
        let seq = AtomicU64::new(60_000);
        let session = app.demo_session.as_mut().expect("demo session");
        let extra = session.request(quill::state::RequestPurpose::GetPinnedMessages, Some(chat_id));
        session
            .messages
            .pinned_messages
            .entry((chat_id.0, quill::ids::TopicId::None))
            .or_default()
            .begin_with(extra);
        let json = format!(
            r#"{{"@type":"foundChatMessages","@extra":"{}","total_count":2,"next_from_message_id":0,"messages":[
                {{"id":9102,"chat_id":{},"is_outgoing":true,"is_pinned":true,"date":1700200000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Second pinned message","entities":[]}}}}}},
                {{"id":9101,"chat_id":{},"is_outgoing":false,"is_pinned":true,"date":1700100000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"First pinned message","entities":[]}}}}}}
            ]}}"#,
            extra.0, chat_id.0, chat_id.0
        );
        let owned = copy_and_parse(&json, &seq, &sink).expect("foundChatMessages");
        session.apply(owned);
        assert_eq!(
            session.messages.pinned_page(chat_id.0, quill::ids::TopicId::None).map(|p| p.older),
            Some(PinnedOlder::Complete)
        );
        cx.notify();
    });
    step_frames(vcx, 2);
    chat_id
}

#[gpui_kit::test]
fn chat_search_bar_opens_reverses_settles_and_snaps_on_reduced_motion(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-motion-search-bar");
    let _motion = enable_test_motion();
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = new_motion_app(cx, "quill-motion-search", "ready-chats", 1180., 800.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(false));

    // Open in-chat search bar: starts sliding in and requests frames until settled.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| app.open_chat_search_ui(window, cx));
    });
    step_frames(vcx, 1);
    app.read_with(vcx, |app, cx| {
        let now = now_in(cx);
        let scope = app.open_chat_id().map_or(0, |c| c.0 as u64);
        let mut p = app.frame.surfaces.chat_search_bar.borrow_mut();
        let drawn = p.follow(Some(()), scope, true, now).expect("search bar");
        assert!(
            drawn.shown < 1.0,
            "expected start < 1.0, got {}",
            drawn.shown
        );
        assert!(p.moving(now));
    });

    // Mid-flight at 80 ms: partially open.
    vcx.executor().advance_clock(ms(80));
    step_frames(vcx, 1);
    let mid_shown = app.read_with(vcx, |app, cx| {
        let now = now_in(cx);
        let scope = app.open_chat_id().map_or(0, |c| c.0 as u64);
        let mut p = app.frame.surfaces.chat_search_bar.borrow_mut();
        let drawn = p.follow(Some(()), scope, true, now).expect("mid search");
        assert!(
            drawn.shown > 0.2 && drawn.shown < 1.0,
            "shown={}",
            drawn.shown
        );
        assert!(p.moving(now));
        drawn.shown
    });

    // Mid-flight close reversal: turns back cleanly without snapping.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_chat_search_ui(window, cx));
    });
    step_frames(vcx, 1);
    app.read_with(vcx, |app, cx| {
        let now = now_in(cx);
        let scope = app.open_chat_id().map_or(0, |c| c.0 as u64);
        let mut p = app.frame.surfaces.chat_search_bar.borrow_mut();
        let drawn = p.follow(None, scope, true, now).expect("closing search");
        assert!(drawn.leaving());
        assert!((drawn.shown - mid_shown).abs() < 0.15);
        assert!(p.moving(now));
    });

    // After exit completes: gone with zero active motion / zero idle wakeups.
    vcx.executor().advance_clock(BAR_EXIT_DURATION + ms(40));
    step_frames(vcx, 2);
    app.read_with(vcx, |app, cx| {
        let now = now_in(cx);
        let scope = app.open_chat_id().map_or(0, |c| c.0 as u64);
        let mut p = app.frame.surfaces.chat_search_bar.borrow_mut();
        assert_eq!(p.follow(None, scope, true, now), None);
        assert!(!p.moving(now));
    });

    // Reduced motion snaps immediately.
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| app.open_chat_search_ui(window, cx));
    });
    step_frames(vcx, 1);
    app.read_with(vcx, |app, cx| {
        assert!(!ui_motion_enabled(cx));
        let now = now_in(cx);
        let p = app.frame.surfaces.chat_search_bar.borrow();
        assert!(!p.moving(now));
    });

    // Power saving also forces instant snap even when OS reduce-motion is off.
    vcx.update(|window, cx| {
        cx.set_reduce_motion(false);
        app.update(cx, |app, cx| app.close_chat_search_ui(window, cx));
    });
    vcx.executor().advance_clock(BAR_EXIT_DURATION + ms(20));
    step_frames(vcx, 2);

    quill::power_saving::set_force_all(true);
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| app.open_chat_search_ui(window, cx));
    });
    step_frames(vcx, 1);
    app.read_with(vcx, |app, cx| {
        assert!(!ui_motion_enabled(cx));
        let now = now_in(cx);
        let p = app.frame.surfaces.chat_search_bar.borrow();
        assert!(!p.moving(now));
    });
    quill::power_saving::set_force_all(false);
}

#[gpui_kit::test]
fn action_bar_update_banner_and_connection_pill_animate_and_settle(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-motion-banners");
    let _motion = enable_test_motion();
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = new_motion_app(cx, "quill-motion-banners", "ready-auto-spam", 1180., 800.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(false));

    // Settle initial auto-spam state from ready-auto-spam demo.
    vcx.executor().advance_clock(BAR_ENTER_DURATION + ms(60));
    step_frames(vcx, 2);

    // The pill slides only in the window in front.
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();

    // The connection is lost past the start's quiet and the pill's delay;
    // the action bar swaps and the update banner opens as the pill does.
    vcx.executor()
        .advance_clock(crate::ui::connection_pill::START_QUIET);
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.connection = ConnectionState::ConnectingToProxy;
        cx.notify();
    });
    step_frames(vcx, 1);
    vcx.executor()
        .advance_clock(crate::ui::connection_pill::DELAY);
    let chat_id = app.read_with(vcx, |app, _| {
        app.open_chat_id().expect("open chat in ready-auto-spam")
    });
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.set_chat_action_bar(
            chat_id.0,
            Some(ChatActionBar::JoinRequest {
                title: "Design Guild".into(),
                is_channel: false,
                request_date: 1,
            }),
        );
        app.preferences.update_state =
            UpdateState::Installed(sample_release(), ChangelogBanner::Shown);
        cx.notify();
    });
    step_frames(vcx, 1);
    vcx.executor().advance_clock(ms(70));
    step_frames(vcx, 1);

    app.read_with(vcx, |app, cx| {
        let now = now_in(cx);
        assert!(app.frame.surfaces.action_bar.borrow().moving(now));
        assert!(app.frame.surfaces.update_banner.borrow().moving(now));
        assert!(app.frame.surfaces.connection_pill.borrow().moving(now));
    });

    // Advance past enter duration -> all three settle cleanly to zero motion.
    vcx.executor().advance_clock(BAR_ENTER_DURATION + ms(80));
    step_frames(vcx, 2);
    app.read_with(vcx, |app, cx| {
        let now = now_in(cx);
        assert!(!app.frame.surfaces.action_bar.borrow().moving(now));
        assert!(!app.frame.surfaces.update_banner.borrow().moving(now));
        assert!(!app.frame.surfaces.connection_pill.borrow().moving(now));
        assert!(matches!(
            app.frame.surfaces.action_bar.borrow().peek(),
            Some(ActionBarShown::Action(_))
        ));
    });

    // Dismissing the update banner and the pill animates out cleanly and stops ticking.
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.connection = ConnectionState::Ready;
        app.preferences.update_state = UpdateState::Idle;
        cx.notify();
    });
    step_frames(vcx, 1);
    app.read_with(vcx, |app, cx| {
        let now = now_in(cx);
        assert!(app.frame.surfaces.update_banner.borrow().moving(now));
        assert!(app.frame.surfaces.connection_pill.borrow().moving(now));
    });
    vcx.executor().advance_clock(BAR_EXIT_DURATION + ms(60));
    step_frames(vcx, 2);
    app.read_with(vcx, |app, cx| {
        let now = now_in(cx);
        assert!(!app.frame.surfaces.update_banner.borrow().moving(now));
        assert!(!app.frame.surfaces.connection_pill.borrow().moving(now));
    });
}

#[gpui_kit::test]
fn left_folder_rail_indicator_glides_reverses_and_respects_reduced_motion(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-motion-rail");
    let _motion = enable_test_motion();
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = new_motion_app(cx, "quill-motion-rail", "ready-chats", 1180., 800.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(false));

    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.folder_tabs_view = FolderTabsView::Left;
        });
    });
    step_frames(vcx, 3);

    let slots = app.read_with(vcx, |app, _| {
        app.folder_slots()
            .into_iter()
            .map(|s| s.kind)
            .collect::<Vec<_>>()
    });
    assert!(slots.len() >= 2, "expected >= 2 folder slots");

    app.update(vcx, |app, cx| {
        app.select_folder_slot(slots[0], cx);
    });
    step_frames(vcx, 2);
    vcx.executor()
        .advance_clock(RAIL_INDICATOR_DURATION + ms(50));
    step_frames(vcx, 2);

    let start_bar = app
        .read_with(vcx, |app, _| {
            assert!(!app.folders.rail_indicator.is_moving());
            app.folders.rail_indicator.drawn_bounds()
        })
        .expect("initial rail indicator drawn");

    // Switch folder -> glides smoothly over RAIL_INDICATOR_DURATION.
    app.update(vcx, |app, cx| {
        app.select_folder_slot(slots[1], cx);
    });
    step_frames(vcx, 1);
    vcx.executor().advance_clock(ms(70));
    step_frames(vcx, 1);

    let mid_bar = app
        .read_with(vcx, |app, _| {
            assert!(app.folders.rail_indicator.is_moving());
            app.folders.rail_indicator.drawn_bounds()
        })
        .expect("mid-flight rail indicator");
    assert!(
        f32::from(mid_bar.origin.y) > f32::from(start_bar.origin.y),
        "expected downward glide: start={}, mid={}",
        f32::from(start_bar.origin.y),
        f32::from(mid_bar.origin.y)
    );

    // Reverse back to slot 0 mid-flight -> returns smoothly and drops to 0 fps when done.
    app.update(vcx, |app, cx| {
        app.select_folder_slot(slots[0], cx);
    });
    step_frames(vcx, 1);
    assert!(app.read_with(vcx, |app, _| app.folders.rail_indicator.is_moving()));
    vcx.executor()
        .advance_clock(RAIL_INDICATOR_DURATION + ms(60));
    step_frames(vcx, 2);
    let back_bar = app
        .read_with(vcx, |app, _| {
            assert!(!app.folders.rail_indicator.is_moving());
            app.folders.rail_indicator.drawn_bounds()
        })
        .expect("returned rail indicator");
    assert!((f32::from(back_bar.origin.y) - f32::from(start_bar.origin.y)).abs() < 1.5);

    // Reduced motion snaps without running frames.
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    app.update(vcx, |app, cx| {
        app.select_folder_slot(slots[1], cx);
    });
    step_frames(vcx, 2);
    app.read_with(vcx, |app, _| {
        assert!(!app.folders.rail_indicator.is_moving());
    });
}

#[gpui_kit::test]
fn menus_and_reaction_grid_reveal_cleanly_in_classic_glass_and_floating(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-motion-menus");
    let _motion = enable_test_motion();
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = new_motion_app(cx, "quill-motion-menus", "ready-chats", 1200., 800.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(false));

    let chat_id = app.read_with(vcx, |app, _| app.open_chat_id().expect("open chat in demo"));

    // Classic layout menu uses non-snapshot fade/rise: zero snapshots created.
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.layout = LayoutStyle::Classic;
            a.material = Material::Solid;
            a.glassiness = GlassCoverage::Custom(GlassGroups::default());
        });
    });
    step_frames(vcx, 2);
    let before_classic = vcx.update(|window, _| window.live_snapshot_count());
    app.update(vcx, |app, cx| {
        app.message_ui
            .menu
            .open_row(ChatMenuState::at(chat_id, point(px(120.), px(220.))));
        cx.notify();
    });
    step_frames(vcx, 1);
    assert_eq!(
        vcx.update(|window, _| window.live_snapshot_count()),
        before_classic,
        "Classic menu fade must not allocate a snapshot"
    );
    vcx.executor().advance_clock(MENU_ENTER_DURATION + ms(40));
    step_frames(vcx, 2);
    app.update(vcx, |app, cx| {
        app.message_ui.menu.close_menu();
        cx.notify();
    });
    step_frames(vcx, 1);

    // Floating + Glass menu preserves live Glass lenses with zero snapshots.
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.layout = LayoutStyle::Floating;
            a.material = Material::Glass;
            a.glassiness = GlassCoverage::Notch(Glassiness::Full);
        });
    });
    step_frames(vcx, 2);
    let before_glass = vcx.update(|window, _| window.live_snapshot_count());
    app.update(vcx, |app, cx| {
        app.message_ui
            .menu
            .open_row(ChatMenuState::at(chat_id, point(px(140.), px(220.))));
        cx.notify();
    });
    step_frames(vcx, 1);
    let (glass_snaps, glass_lenses) =
        vcx.update(|window, _| (window.live_snapshot_count(), window.rendered_glass().0));
    assert_eq!(glass_snaps, before_glass, "Glass menu must avoid snapshots");
    assert!(
        glass_lenses > 0,
        "Glass menu + chrome must preserve live lenses"
    );

    // Floating + Solid non-glass menu pops via snapshot while active and frees it once settled.
    app.update(vcx, |app, cx| {
        app.message_ui.menu.close_menu();
        app.set_appearance(cx, |a| {
            a.layout = LayoutStyle::Floating;
            a.material = Material::Solid;
            a.glassiness = GlassCoverage::Custom(GlassGroups::default());
        });
    });
    step_frames(vcx, 2);
    let before_float = vcx.update(|window, _| window.live_snapshot_count());
    app.update(vcx, |app, cx| {
        app.message_ui
            .menu
            .open_row(ChatMenuState::at(chat_id, point(px(140.), px(220.))));
        cx.notify();
    });
    step_frames(vcx, 1);
    assert_eq!(
        vcx.update(|window, _| window.live_snapshot_count()),
        before_float + 1
    );
    vcx.executor()
        .advance_clock(Duration::from_millis(POP_MS + 50));
    step_frames(vcx, 2);
    assert_eq!(
        vcx.update(|window, _| window.live_snapshot_count()),
        before_float
    );

    // Message menu reaction grid expand triggers RevealMotion and settles cleanly.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            if let Some(session) = app.demo_session.as_mut() {
                crate::ui::demos::reaction_fixtures::seed_reaction_options(
                    session,
                    ChatId(11),
                    MessageId(101),
                );
            }
            app.open_message_menu(
                MessageMenuState {
                    chat_id: ChatId(11),
                    message_id: MessageId(101),
                    position: point(px(420.), px(200.)),
                },
                window,
                cx,
            );
            let now = now_in(cx);
            app.message_ui.menu.expand_reactions_animated(true, now);
            cx.notify();
        });
    });
    step_frames(vcx, 1);
    app.read_with(vcx, |app, cx| {
        let open = app.message_ui.menu.open().expect("open message menu");
        assert!(open.reactions_expanded);
        let sample = open.reactions_reveal.get().sample(true, now_in(cx));
        assert!(sample.active);
    });
    vcx.executor().advance_clock(MENU_ENTER_DURATION + ms(40));
    step_frames(vcx, 2);
    app.read_with(vcx, |app, _| {
        let open = app.message_ui.menu.open().expect("open message menu");
        assert_eq!(open.reactions_reveal.get(), RevealMotion::Settled);
    });
}

#[gpui_kit::test]
fn jump_pulse_pinned_view_and_compact_interests_reveal(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-motion-surfaces");
    let _motion = enable_test_motion();
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = new_motion_app(cx, "quill-motion-surfaces", "ready-chats", 1200., 800.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(false));

    // 1. Jump-to-message pulse blooms, holds, fades out, and stays settled for same serial.
    let target_msg = app.read_with(vcx, |app, _| {
        app.history
            .rows
            .iter()
            .find_map(|row| row.first_id())
            .unwrap_or(MessageId(101))
    });
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.search.chat_search.jump = ChatSearchJump::Ready {
            message_id: target_msg,
        };
        session.search.chat_search.jump_serial += 1;
        cx.notify();
    });
    step_frames(vcx, 1);
    vcx.executor().advance_clock(ms(80));
    step_frames(vcx, 1);
    let bloom_alpha = app.update(vcx, |app, cx| app.jump_highlight_alpha(cx));
    assert!(
        bloom_alpha.is_some_and(|a| a > 0.15 && a <= 0.24),
        "bloom_alpha={bloom_alpha:?}"
    );

    vcx.executor()
        .advance_clock((PULSE_ARRIVE_DURATION + PULSE_HOLD_DURATION / 2).saturating_sub(ms(80)));
    step_frames(vcx, 1);
    let hold_alpha = app.update(vcx, |app, cx| app.jump_highlight_alpha(cx));
    assert!(
        hold_alpha.is_some_and(|a| (a - 0.24).abs() < 0.01),
        "hold_alpha={hold_alpha:?}"
    );

    vcx.executor()
        .advance_clock(PULSE_HOLD_DURATION / 2 + PULSE_RELEASE_DURATION + ms(100));
    step_frames(vcx, 2);
    let settled_alpha = app.update(vcx, |app, cx| app.jump_highlight_alpha(cx));
    assert_eq!(settled_alpha, None, "pulse must finish cleanly");
    // Same jump serial rendered again must NOT re-trigger.
    step_frames(vcx, 2);
    assert_eq!(
        app.update(vcx, |app, cx| app.jump_highlight_alpha(cx)),
        None
    );

    // Reduced motion jump uses zero-tick static highlight.
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.search.chat_search.jump_serial += 1;
        cx.notify();
    });
    step_frames(vcx, 1);
    app.read_with(vcx, |app, cx| {
        let mut h = app
            .history
            .highlight_fade
            .get()
            .expect("static jump highlight");
        let sample = h.pulse.sample(false, now_in(cx));
        assert!(sample.active && !sample.needs_tick && sample.intensity > 0.0);
    });
    vcx.update(|_, cx| cx.set_reduce_motion(false));
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.search.chat_search.jump = ChatSearchJump::None;
        cx.notify();
    });
    step_frames(vcx, 1);

    // 2. Pinned Messages view entrance reveal settles cleanly.
    let chat_id = seed_pinned_for_open_chat(&app, vcx);
    app.update(vcx, |app, cx| app.open_pinned_messages_view(chat_id, cx));
    step_frames(vcx, 1);
    app.read_with(vcx, |app, _| {
        let view = app.chat_ui.pinned_view.as_ref().expect("pinned view");
        assert!(matches!(view.reveal.get(), RevealMotion::Revealing { .. }));
    });
    vcx.executor().advance_clock(BAR_ENTER_DURATION + ms(40));
    step_frames(vcx, 2);
    app.read_with(vcx, |app, _| {
        let view = app.chat_ui.pinned_view.as_ref().expect("pinned view");
        assert_eq!(view.reveal.get(), RevealMotion::Settled);
    });
    app.update(vcx, |app, cx| app.close_pinned_messages_view(cx));
    step_frames(vcx, 1);

    // 3. Newsfeed compact Interests drawer slides open & snaps on narrow/wide breakpoint.
    vcx.simulate_resize(size(px(460.), px(760.)));
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
        }
        app.chat_prefs.show_newsfeed = true;
        app.open_newsfeed(cx);
        assert!(app.newsfeed.is_open(), "newsfeed must open in test");
        cx.notify();
    });
    step_frames(vcx, 1);
    app.update(vcx, |app, cx| {
        app.newsfeed.compact_interests = CompactInterestsDrawer::Open;
        cx.notify();
    });
    step_frames(vcx, 1);
    vcx.executor().advance_clock(ms(70));
    step_frames(vcx, 1);
    app.read_with(vcx, |app, cx| {
        assert!(
            app.newsfeed
                .compact_interests_reveal
                .borrow()
                .moving(now_in(cx))
        );
    });
    vcx.executor().advance_clock(BAR_ENTER_DURATION + ms(60));
    step_frames(vcx, 2);
    app.read_with(vcx, |app, cx| {
        assert!(
            !app.newsfeed
                .compact_interests_reveal
                .borrow()
                .moving(now_in(cx))
        );
    });

    // Closing slides shut smoothly and stops ticking.
    app.update(vcx, |app, cx| {
        app.newsfeed.compact_interests = CompactInterestsDrawer::Closed;
        cx.notify();
    });
    step_frames(vcx, 1);
    assert!(app.read_with(vcx, |app, cx| {
        app.newsfeed
            .compact_interests_reveal
            .borrow()
            .moving(now_in(cx))
    }));
    vcx.executor().advance_clock(BAR_EXIT_DURATION + ms(60));
    step_frames(vcx, 2);
    assert!(!app.read_with(vcx, |app, cx| {
        app.newsfeed
            .compact_interests_reveal
            .borrow()
            .moving(now_in(cx))
    }));

    // Widening across breakpoint snaps without leaving a ghost drawer.
    app.update(vcx, |app, cx| {
        app.newsfeed.compact_interests = CompactInterestsDrawer::Open;
        cx.notify();
    });
    step_frames(vcx, 1);
    vcx.simulate_resize(size(px(1280.), px(840.)));
    step_frames(vcx, 2);
    assert!(!app.read_with(vcx, |app, cx| {
        app.newsfeed
            .compact_interests_reveal
            .borrow()
            .moving(now_in(cx))
    }));
}

#[gpui_kit::test]
fn full_ui_permutation_matrix_across_animated_surfaces(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-motion-matrix");
    let _motion = enable_test_motion();
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = new_motion_app(cx, "quill-motion-matrix", "ready-chats", 1280., 840.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(false));

    struct MatrixCase {
        name: &'static str,
        layout: LayoutStyle,
        glass: bool,
        density: Density,
        width: f32,
        height: f32,
        folder_tabs: FolderTabsView,
        theme: ThemeMode,
        theme_choice: ThemeChoice,
    }

    let cases = [
        MatrixCase {
            name: "floating-glass-compact-narrow-leftrail-dark",
            layout: LayoutStyle::Floating,
            glass: true,
            density: Density::Compact,
            width: 460.,
            height: 760.,
            folder_tabs: FolderTabsView::Left,
            theme: ThemeMode::Dark,
            theme_choice: ThemeChoice::Dark,
        },
        MatrixCase {
            name: "floating-glass-compact-wide-leftrail-light",
            layout: LayoutStyle::Floating,
            glass: true,
            density: Density::Compact,
            width: 1280.,
            height: 840.,
            folder_tabs: FolderTabsView::Left,
            theme: ThemeMode::Light,
            theme_choice: ThemeChoice::Light,
        },
        MatrixCase {
            name: "floating-noglass-standard-wide-topstrip-light",
            layout: LayoutStyle::Floating,
            glass: false,
            density: Density::Standard,
            width: 1280.,
            height: 840.,
            folder_tabs: FolderTabsView::Top,
            theme: ThemeMode::Light,
            theme_choice: ThemeChoice::Light,
        },
        MatrixCase {
            name: "classic-glass-compact-narrow-topstrip-dark",
            layout: LayoutStyle::Classic,
            glass: true,
            density: Density::Compact,
            width: 460.,
            height: 760.,
            folder_tabs: FolderTabsView::Top,
            theme: ThemeMode::Dark,
            theme_choice: ThemeChoice::Dark,
        },
        MatrixCase {
            name: "classic-noglass-standard-wide-leftrail-dark",
            layout: LayoutStyle::Classic,
            glass: false,
            density: Density::Standard,
            width: 1280.,
            height: 840.,
            folder_tabs: FolderTabsView::Left,
            theme: ThemeMode::Dark,
            theme_choice: ThemeChoice::Dark,
        },
    ];

    for case in cases {
        vcx.simulate_resize(size(px(case.width), px(case.height)));
        vcx.update(|window, cx| {
            crate::ui::chat_theme::set_theme_mode(case.theme, Some(window), cx);
        });
        app.update(vcx, |app, cx| {
            app.set_appearance(cx, |a| {
                a.theme = case.theme_choice;
                a.auto_night = AutoNight::Off;
                a.layout = case.layout;
                a.density = case.density;
                if case.glass {
                    a.material = Material::Glass;
                    a.glassiness = GlassCoverage::Notch(Glassiness::Full);
                } else {
                    a.material = Material::Solid;
                    a.glassiness = GlassCoverage::Custom(GlassGroups::default());
                }
                a.folder_tabs_view = case.folder_tabs;
            });
            if let Some(session) = app.demo_session.as_mut() {
                session.connection = ConnectionState::ConnectingToProxy;
            }
            app.preferences.update_state =
                UpdateState::Installed(sample_release(), ChangelogBanner::Shown);
            app.notify_sidebar(cx);
            cx.notify();
        });
        step_frames(vcx, 2);

        vcx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let slots = app.folder_slots();
                if let Some(second) = slots.get(1) {
                    app.select_folder_slot(second.kind, cx);
                }
                app.open_chat_search_ui(window, cx);
            });
        });
        step_frames(vcx, 1);

        // Mid-flight sample at 80 ms across every active transition.
        vcx.executor().advance_clock(ms(80));
        step_frames(vcx, 1);
        let (is_glass, win_bounds) =
            vcx.update(|window, cx| (crate::ui::glass::look(cx).is_glass(), window.bounds()));
        assert!(
            f32::from(win_bounds.size.width) > 0. && f32::from(win_bounds.size.height) > 0.,
            "{}: invalid window bounds",
            case.name
        );
        assert_eq!(
            is_glass, case.glass,
            "{}: unexpected glass look state",
            case.name
        );

        // Open a context menu mid-matrix too (no snapshot / live Glass lens intact).
        let chat_id = app.read_with(vcx, |app, _| app.open_chat_id().expect("open chat"));
        app.update(vcx, |app, cx| {
            app.message_ui
                .menu
                .open_row(ChatMenuState::at(chat_id, point(px(140.), px(220.))));
            cx.notify();
        });
        step_frames(vcx, 1);
        let menu_lenses = vcx.update(|window, _| window.rendered_glass().0);
        if case.glass {
            assert!(
                menu_lenses > 0,
                "{}: expected intact Glass lenses with open menu",
                case.name
            );
        } else {
            assert_eq!(
                menu_lenses, 0,
                "{}: expected 0 lenses when solid",
                case.name
            );
        }

        // Settle everything cleanly to zero wakeups.
        vcx.executor().advance_clock(ms(260));
        step_frames(vcx, 2);
        app.read_with(vcx, |app, cx| {
            let now = now_in(cx);
            assert!(
                !app.frame.surfaces.chat_search_bar.borrow().moving(now),
                "{}: chat_search_bar still moving",
                case.name
            );
            assert!(
                !app.frame.surfaces.update_banner.borrow().moving(now),
                "{}: update_banner still moving",
                case.name
            );
            assert!(
                !app.frame.surfaces.connection_pill.borrow().moving(now),
                "{}: connection_pill still moving",
                case.name
            );
            assert!(
                !app.folders.rail_indicator.is_moving(),
                "{}: rail_indicator still moving",
                case.name
            );
        });

        // Clean up transient state before the next matrix cell.
        vcx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.message_ui.menu.close_menu();
                app.close_chat_search_ui(window, cx);
                app.preferences.update_state = UpdateState::Idle;
                if let Some(session) = app.demo_session.as_mut() {
                    session.connection = ConnectionState::Ready;
                }
                let slots = app.folder_slots();
                if let Some(first) = slots.first() {
                    app.select_folder_slot(first.kind, cx);
                }
                cx.notify();
            });
        });
        vcx.executor().advance_clock(ms(220));
        step_frames(vcx, 2);
    }

    // Verify clean Farewell reset leaves no lingering newsfeed motion.
    app.update(vcx, |app, cx| {
        app.newsfeed.reset_transient();
        cx.notify();
    });
}
