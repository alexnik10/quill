//! Deterministic unit and GPUI UI tests for Newsfeed UX polish:
//! - Smooth Collapsed <-> Expanded transitions & scroll-anchor preservation
//! - Reduced-motion and power-saving instant swap handling
//! - Explicit Back to Newsfeed return-point capture, exact restoration,
//!   Escape precedence, stale clearing, and full UI permutation matrix.

use super::transition::{
    VIEW_MODE_TRANSITION_DURATION, compute_anchor_scroll_offset, ease_out_cubic,
    predict_scroll_delta_above_anchor,
};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::newsfeed_state::{
    NewsfeedItemKey, NewsfeedScrollAnchor, NewsfeedTab, NewsfeedUi, ViewModeTransition,
    pick_top_visible_anchor,
};
use crate::ui::on_screen::Farewell;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Bounds, Entity, TestAppContext, VisualTestContext, point, px, size};
use quill::folder_icons::FolderTabsView;
use quill::glass::{GlassCoverage, GlassGroups, Glassiness, Material};
use quill::ids::{ChatId, MessageId};
use quill::layout_style::LayoutStyle;
use quill::settings::{AutoNight, NewsfeedViewMode, ThemeChoice};
use quill::state::fetch::Fetch;
use quill::state::{ChannelFeed, FeedCursor, RecommendedSearch};
use quill::telegram::envelope::{
    ChatFolderInfo, EnvelopePayload, NewsfeedItem, NewsfeedRecommendations, ParsedMessage,
};
use quill::telegram::requests::NewsfeedMediaType;
use std::collections::HashMap;
use std::time::{Duration, Instant};

fn new_app_sized(
    cx: &mut TestAppContext,
    tag: &str,
    width: f32,
    height: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    let root = quill::scratch::process_dir(tag);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    cx.update(crate::ui::bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(width), px(height)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("app view");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    app.update(&mut vcx, |app, _| {
        app.chat_prefs.show_newsfeed = true;
        app.chat_prefs.newsfeed_hide_hint_shown = false;
        app.chat_prefs.newsfeed_view_mode = NewsfeedViewMode::Collapsed;
    });
    (app, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn apply_json(session: &mut quill::state::Session, json: &str) {
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
        std::sync::Arc::new(quill::diagnostics::MemorySink::new());
    let seq = std::sync::atomic::AtomicU64::new(session.last_seq.saturating_add(1));
    if let Some(mut owned) = quill::telegram::client::copy_and_parse(json, &seq, &sink) {
        owned.seq = quill::telegram::client::LOCAL_ANSWER_SEQ;
        session.apply(owned);
    }
}

fn sample_msg(chat_id: i64, id: i64, text: &str) -> ParsedMessage {
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
        std::sync::Arc::new(quill::diagnostics::MemorySink::new());
    let seq = std::sync::atomic::AtomicU64::new(1);
    let date = 1_700_000_500 + id as i32;
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    let json = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":{chat_id},"date":{date},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{escaped}","entities":[]}}}}}}}}"#
    );
    let env = quill::telegram::client::copy_and_parse(&json, &seq, &sink).expect("parse msg");
    match env.envelope.payload {
        EnvelopePayload::Messages(
            quill::telegram::envelope::MessagesPayload::UpdateNewMessage(message),
        ) => message,
        other => panic!("unexpected payload: {other:?}"),
    }
}

fn seed_rich_newsfeed(app: &mut QuillApp, post_count: usize) {
    let Some(session) = app.demo_session.as_mut() else {
        panic!("demo session");
    };
    session.newsfeed.availability.available = true;
    apply_json(
        session,
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":13,"usernames":{"@type":"usernames","active_usernames":["demo_channel"],"disabled_usernames":[],"editable_username":"demo_channel","collectible_usernames":[]},"is_channel":true,"is_hidden_from_chat_lists":false,"member_count":4200,"status":{"@type":"chatMemberStatusMember"}}}"#,
    );
    session.chat_list.chat_folders = vec![
        ChatFolderInfo {
            id: 1,
            name: "Tech".into(),
            icon_name: "Custom".into(),
            color_id: -1,
            is_shareable: false,
            has_my_invite_links: false,
        },
        ChatFolderInfo {
            id: 2,
            name: "Design".into(),
            icon_name: "Palette".into(),
            color_id: -1,
            is_shareable: false,
            has_my_invite_links: false,
        },
    ];

    let mut rec_items = Vec::new();
    let mut feed_items = Vec::new();
    for i in 1..=post_count {
        let msg_id = 1000 + i as i64;
        let long_body = (1..=11)
            .map(|line| {
                format!(
                    "Post {i} line {line}: GPUI layout verification paragraph with sufficient vertical span for smooth density animation."
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let msg = sample_msg(13, msg_id, &long_body);
        apply_json(
            session,
            &format!(
                r#"{{"@type":"updateNewMessage","message":{{"id":{msg_id},"chat_id":13,"date":{},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Channel message {i}","entities":[]}}}}}}}}"#,
                1_700_000_500 + msg_id
            ),
        );
        rec_items.push(NewsfeedItem::Message {
            message: Box::new(msg.clone()),
            recommendation_rank: i as i32,
        });
        feed_items.push(msg);
    }

    session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
        recommendation_id: 501,
        items: rec_items,
    }]);
    session.newsfeed.feeds.insert(
        0,
        ChannelFeed {
            items: feed_items.clone(),
            page: Fetch::Ready(FeedCursor::default()),
        },
    );
    session.newsfeed.feeds.insert(
        2,
        ChannelFeed {
            items: feed_items,
            page: Fetch::Ready(FeedCursor::default()),
        },
    );
}

#[test]
fn view_mode_transition_easing_settlement_and_midflight_reversal() {
    assert_eq!(ease_out_cubic(0.0), 0.0);
    assert_eq!(ease_out_cubic(1.0), 1.0);
    assert!(ease_out_cubic(0.5) > 0.5);

    let t0 = Instant::now();
    let anchor = Some(NewsfeedScrollAnchor {
        key: NewsfeedItemKey::Post {
            chat_id: 13,
            message_id: 1003,
        },
        viewport_offset_y: -8.0,
    });
    let mut from_heights = HashMap::new();
    from_heights.insert(
        NewsfeedItemKey::Post {
            chat_id: 13,
            message_id: 1001,
        },
        84.0,
    );

    let mut stage = ViewModeTransition::begin(
        NewsfeedViewMode::Collapsed,
        NewsfeedViewMode::Expanded,
        true,
        t0,
        from_heights.clone(),
        anchor,
        &ViewModeTransition::Idle,
    );
    assert!(stage.is_animating());

    let (mid, finished) = stage.sample(
        NewsfeedViewMode::Expanded,
        true,
        t0 + Duration::from_millis(110),
    );
    assert!(finished.is_none());
    assert!(mid.active);
    assert!(mid.expansion > 0.5 && mid.expansion < 1.0);

    // Reverse mid-flight back to Collapsed at 110ms.
    let mut reversed = ViewModeTransition::begin(
        NewsfeedViewMode::Expanded,
        NewsfeedViewMode::Collapsed,
        true,
        t0 + Duration::from_millis(110),
        from_heights,
        anchor,
        &stage,
    );
    assert!(reversed.is_animating());
    let (rev_start, _) = reversed.sample(
        NewsfeedViewMode::Collapsed,
        true,
        t0 + Duration::from_millis(110),
    );
    assert!((rev_start.expansion - mid.expansion).abs() < 1e-4);

    let (done, finished_anchor) = reversed.sample(
        NewsfeedViewMode::Collapsed,
        true,
        t0 + Duration::from_millis(110) + VIEW_MODE_TRANSITION_DURATION + Duration::from_millis(20),
    );
    assert!(!done.active);
    assert_eq!(done.expansion, 0.0);
    assert_eq!(finished_anchor, anchor);
    assert!(!reversed.is_animating());
}

#[test]
fn view_mode_transition_reduced_motion_snaps_without_animating() {
    let t0 = Instant::now();
    let anchor = Some(NewsfeedScrollAnchor {
        key: NewsfeedItemKey::Post {
            chat_id: 13,
            message_id: 1002,
        },
        viewport_offset_y: 4.0,
    });
    let instant = ViewModeTransition::begin(
        NewsfeedViewMode::Collapsed,
        NewsfeedViewMode::Expanded,
        false,
        t0,
        HashMap::new(),
        anchor,
        &ViewModeTransition::Idle,
    );
    assert!(!instant.is_animating());

    // Even if an animation had started earlier, disabling motion settles immediately.
    let mut running = ViewModeTransition::begin(
        NewsfeedViewMode::Collapsed,
        NewsfeedViewMode::Expanded,
        true,
        t0,
        HashMap::new(),
        anchor,
        &ViewModeTransition::Idle,
    );
    let (settled, finished_anchor) = running.sample(
        NewsfeedViewMode::Expanded,
        false,
        t0 + Duration::from_millis(40),
    );
    assert!(!settled.active);
    assert_eq!(settled.expansion, 1.0);
    assert_eq!(finished_anchor, anchor);
    assert!(!running.is_animating());
}

#[test]
fn anchor_selection_and_scroll_reconciliation_math() {
    let k1 = NewsfeedItemKey::Post {
        chat_id: 13,
        message_id: 1,
    };
    let k2 = NewsfeedItemKey::Post {
        chat_id: 13,
        message_id: 2,
    };
    let k3 = NewsfeedItemKey::Post {
        chat_id: 13,
        message_id: 3,
    };
    let cards = vec![
        (
            k1,
            Bounds::new(point(px(0.), px(-20.)), size(px(500.), px(90.))),
        ),
        (
            k2,
            Bounds::new(point(px(0.), px(78.)), size(px(500.), px(90.))),
        ),
        (
            k3,
            Bounds::new(point(px(0.), px(176.)), size(px(500.), px(90.))),
        ),
    ];

    assert!(pick_top_visible_anchor(&[], 80.0).is_none());
    let anchor = pick_top_visible_anchor(&cards, 80.0).expect("anchor");
    assert_eq!(anchor.key, k2);
    assert!((anchor.viewport_offset_y - (-2.0)).abs() < 1e-4);

    // Card 2 drifted down by 120px when Card 1 grew: scroll offset moves by -120.
    let adjusted = compute_anchor_scroll_offset(-90.0, 198.0, 80.0, -2.0);
    assert!((adjusted - (-210.0)).abs() < 1e-4);
    assert_eq!(compute_anchor_scroll_offset(-10.0, 40.0, 80.0, -2.0), 0.0);

    let mut from_heights = HashMap::new();
    from_heights.insert(k1, 90.0);
    from_heights.insert(k2, 90.0);
    let delta = predict_scroll_delta_above_anchor(
        &cards,
        k2,
        &from_heights,
        |_| Some(250.0),
        0.5,
        6.0,
        12.0,
    );
    // Card 1 grew from 90 -> lerp(90, 250, 0.5)=170 (+80), plus gap delta (12-6)=6 => +86.
    assert!((delta - 86.0).abs() < 1e-3);
}

#[gpui_kit::test]
fn newsfeed_view_mode_animation_interpolates_height_preserves_anchor_and_honors_reduced_motion(
    cx: &mut TestAppContext,
) {
    quill::power_saving::isolate_for_tests();
    let _prefs = own_appearance_prefs("quill-newsfeed-anim-anchor");
    let (app, mut vcx) = new_app_sized(cx, "quill-newsfeed-anim-anchor", 1100., 800.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(false));
    frames(vcx);

    app.update(vcx, |app, cx| {
        seed_rich_newsfeed(app, 8);
        app.open_newsfeed(cx);
    });
    frames(vcx);

    // Scroll down in Collapsed mode so post 1004 sits near the reading top.
    app.update(vcx, |app, cx| {
        app.newsfeed.scroll.set_offset(point(px(0.), px(-240.)));
        cx.notify();
    });
    frames(vcx);

    let anchor_key = NewsfeedItemKey::Post {
        chat_id: 13,
        message_id: 1004,
    };
    let (collapsed_h, anchor_before, scroll_before) = app.read_with(vcx, |app, _| {
        let reading_top = app.newsfeed_reading_top();
        let h = app
            .newsfeed
            .card_metrics
            .outer_bounds(anchor_key)
            .map(|b| f32::from(b.size.height))
            .expect("collapsed card measured");
        let anchor = app
            .newsfeed
            .card_metrics
            .top_visible_anchor(reading_top)
            .expect("top visible anchor");
        (h, anchor, f32::from(app.newsfeed.scroll.offset().y))
    });
    assert!(scroll_before < -100.0);

    // Toggle Collapsed -> Expanded; verify animation starts and mid-flight height interpolates.
    vcx.update(|window, cx| window.click("newsfeed-view-mode-toggle", cx));
    // Frame 0 renders at t=0 and measures target Expanded natural heights.
    vcx.update(|window, cx| window.render_frame(cx));
    app.read_with(vcx, |app, _| {
        assert!(app.newsfeed.view_transition.is_animating());
    });

    // Advance halfway (110ms) and render a mid-animation frame.
    vcx.executor().advance_clock(Duration::from_millis(110));
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.update(|window, cx| window.render_frame(cx));

    let (mid_h, expanded_natural_h, mid_scroll_y) = app.read_with(vcx, |app, _| {
        assert!(app.newsfeed.view_transition.is_animating());
        let mid_h = app
            .newsfeed
            .card_metrics
            .outer_bounds(anchor_key)
            .map(|b| f32::from(b.size.height))
            .expect("mid card height");
        let nat_h = app
            .newsfeed
            .card_metrics
            .natural_height(anchor_key, NewsfeedViewMode::Expanded)
            .expect("expanded natural height");
        (mid_h, nat_h, f32::from(app.newsfeed.scroll.offset().y))
    });
    assert!(
        mid_h > collapsed_h + 10.0 && mid_h < expanded_natural_h - 10.0,
        "expected mid-flight height ({mid_h}) strictly between collapsed ({collapsed_h}) and expanded ({expanded_natural_h})"
    );
    assert!(
        mid_scroll_y < -100.0,
        "scroll must not reset to 0 mid-animation"
    );

    // Finish the animation and verify settled Expanded state + preserved anchor.
    vcx.executor()
        .advance_clock(VIEW_MODE_TRANSITION_DURATION + Duration::from_millis(40));
    frames(vcx);

    let (settled_y, anchor_after_offset) = app.read_with(vcx, |app, _| {
        assert!(!app.newsfeed.view_transition.is_animating());
        let reading_top = app.newsfeed_reading_top();
        let b = app
            .newsfeed
            .card_metrics
            .outer_bounds(anchor_before.key)
            .expect("settled anchor bounds");
        (
            f32::from(app.newsfeed.scroll.offset().y),
            f32::from(b.origin.y) - reading_top,
        )
    });
    assert!(
        settled_y < -150.0,
        "expanded mode must preserve reading scroll (got {settled_y})"
    );
    assert!(
        (anchor_after_offset - anchor_before.viewport_offset_y).abs() <= 18.0,
        "anchored card viewport offset ({anchor_after_offset}) drifted too far from ({})",
        anchor_before.viewport_offset_y
    );

    // Enable OS reduce-motion -> toggling Expanded -> Collapsed snaps instantly without animating.
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    let before_reduced = app.read_with(vcx, |app, _| {
        let reading_top = app.newsfeed_reading_top();
        app.newsfeed
            .card_metrics
            .top_visible_anchor(reading_top)
            .expect("anchor before reduced toggle")
    });
    vcx.update(|window, cx| window.click("newsfeed-view-mode-toggle", cx));
    app.read_with(vcx, |app, _| {
        assert!(!app.newsfeed.view_transition.is_animating());
        assert_eq!(
            app.chat_prefs.newsfeed_view_mode,
            NewsfeedViewMode::Collapsed
        );
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        let reading_top = app.newsfeed_reading_top();
        let b = app
            .newsfeed
            .card_metrics
            .outer_bounds(before_reduced.key)
            .expect("anchor after reduced toggle");
        let after_offset = f32::from(b.origin.y) - reading_top;
        assert!(
            (after_offset - before_reduced.viewport_offset_y).abs() <= 18.0,
            "reduced-motion instant swap must preserve anchor ({after_offset} vs {})",
            before_reduced.viewport_offset_y
        );
    });

    // Also verify power-saving forced animations off skips animation.
    vcx.update(|_, cx| cx.set_reduce_motion(false));
    quill::power_saving::set_force_all(true);
    vcx.update(|window, cx| window.click("newsfeed-view-mode-toggle", cx));
    app.read_with(vcx, |app, _| {
        assert!(!app.newsfeed.view_transition.is_animating());
    });
    quill::power_saving::set_force_all(false);
}

#[gpui_kit::test]
fn newsfeed_return_point_restores_folder_view_mode_search_and_scroll_across_all_entry_paths(
    cx: &mut TestAppContext,
) {
    quill::power_saving::isolate_for_tests();
    let _prefs = own_appearance_prefs("quill-newsfeed-return-paths");
    let (app, mut vcx) = new_app_sized(cx, "quill-newsfeed-return-paths", 1200., 820.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    frames(vcx);

    app.update(vcx, |app, cx| {
        seed_rich_newsfeed(app, 6);
        app.open_newsfeed(cx);
        app.select_newsfeed_folder(2, cx);
        app.chat_prefs.newsfeed_view_mode = NewsfeedViewMode::Expanded;
        app.expand_newsfeed_post(13, 1004, cx);
        cx.notify();
    });
    frames(vcx);

    // Scroll down in Folder 2 + Expanded mode, then click Open in channel (`newsfeed_open_message`).
    app.update(vcx, |app, cx| {
        app.newsfeed.scroll.set_offset(point(px(0.), px(-280.)));
        cx.notify();
    });
    frames(vcx);
    let (saved_y, saved_anchor) = app.read_with(vcx, |app, _| {
        let reading_top = app.newsfeed_reading_top();
        (
            f32::from(app.newsfeed.scroll.offset().y),
            app.newsfeed.card_metrics.top_visible_anchor(reading_top),
        )
    });
    assert!(saved_y < -150.0);

    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.newsfeed_open_message(ChatId(13), MessageId(1004), None, window, cx);
        });
    });
    frames(vcx);

    app.read_with(vcx, |app, _| {
        assert!(!app.newsfeed.is_open());
        assert_eq!(app.open_chat_id(), Some(ChatId(13)));
        assert!(app.has_newsfeed_return());
    });
    assert!(vcx.debug_bounds("chat-newsfeed-return").is_some());

    // Click "Back to Newsfeed" -> restores exact folder, view mode, expanded post, and scroll!
    vcx.update(|window, cx| window.click("chat-newsfeed-return-btn", cx));
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.newsfeed.is_open());
        assert_eq!(
            app.newsfeed.active_tab(),
            NewsfeedTab::Channels { folder_id: 2 }
        );
        assert_eq!(app.newsfeed_view_mode(), NewsfeedViewMode::Expanded);
        assert!(app.newsfeed.expanded_posts.contains(&(13, 1004)));
        assert!(!app.has_newsfeed_return());
        let restored_y = f32::from(app.newsfeed.scroll.offset().y);
        assert!(
            (restored_y - saved_y).abs() <= 16.0,
            "expected scroll restored near {saved_y}, got {restored_y}"
        );
        if let Some(anchor) = saved_anchor {
            let reading_top = app.newsfeed_reading_top();
            let b = app
                .newsfeed
                .card_metrics
                .outer_bounds(anchor.key)
                .expect("restored anchor card bounds");
            let offset_after = f32::from(b.origin.y) - reading_top;
            assert!((offset_after - anchor.viewport_offset_y).abs() <= 16.0);
        }
    });

    // Entry path 2: For You + active search query + Collapsed mode -> Open Chat -> Back restores search!
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.switch_newsfeed_tab(NewsfeedTab::ForYou, cx);
            app.chat_prefs.newsfeed_view_mode = NewsfeedViewMode::Collapsed;
            app.newsfeed
                .search_input
                .update(cx, |input, cx| input.set_value("Post 3", window, cx));
            app.submit_newsfeed_search("Post 3", cx);
        });
    });
    frames(vcx);
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.newsfeed_open_chat(ChatId(13), 1003, None, window, cx);
        });
    });
    frames(vcx);
    assert!(vcx.debug_bounds("chat-newsfeed-return").is_some());

    vcx.update(|window, cx| window.click("chat-newsfeed-return-btn", cx));
    frames(vcx);
    app.read_with(vcx, |app, cx| {
        assert!(app.newsfeed.is_open());
        assert_eq!(app.newsfeed.active_tab(), NewsfeedTab::ForYou);
        assert_eq!(app.newsfeed_view_mode(), NewsfeedViewMode::Collapsed);
        assert_eq!(app.newsfeed.search_input.read(cx).value(), "Post 3");
        assert!(matches!(
            app.session().map(|s| &s.newsfeed.search),
            Some(RecommendedSearch::Ready { query, results })
                if query == "Post 3" && results.items.len() == 1
        ));
    });

    // Entry path 3: Open media -> Back to Newsfeed works cleanly.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.clear_newsfeed_search(cx);
            app.newsfeed_open_media(
                ChatId(13),
                MessageId(1002),
                NewsfeedMediaType::Photo,
                None,
                window,
                cx,
            );
        });
    });
    frames(vcx);
    assert!(vcx.debug_bounds("chat-newsfeed-return").is_some());
    vcx.update(|window, cx| window.click("chat-newsfeed-return-btn", cx));
    frames(vcx);
    app.read_with(vcx, |app, _| assert!(app.newsfeed.is_open()));

    // Entry path 4: Newsfeed Navigator sidebar channel row click -> Escape returns to Newsfeed.
    vcx.update(|window, cx| window.click("newsfeed-sidebar-channel-13", cx));
    frames(vcx);
    assert!(vcx.debug_bounds("chat-newsfeed-return").is_some());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.cancel_search(window, cx);
        });
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.newsfeed.is_open());
        assert!(!app.has_newsfeed_return());
    });
}

#[gpui_kit::test]
fn newsfeed_return_escape_precedence_and_stale_clearing(cx: &mut TestAppContext) {
    quill::power_saving::isolate_for_tests();
    let _prefs = own_appearance_prefs("quill-newsfeed-esc-stale");
    let (app, mut vcx) = new_app_sized(cx, "quill-newsfeed-esc-stale", 1200., 800.);
    let vcx = &mut vcx;
    frames(vcx);

    app.update(vcx, |app, cx| {
        seed_rich_newsfeed(app, 4);
        app.open_newsfeed(cx);
    });
    frames(vcx);

    // Open channel 13 from Newsfeed, then open in-chat search.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.newsfeed_open_message(ChatId(13), MessageId(1001), None, window, cx);
            app.open_chat_search_ui(window, cx);
        });
    });
    frames(vcx);

    // First Escape closes in-chat search and leaves channel + return point intact.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| app.cancel_search(window, cx));
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(!app.chat_search_is_open());
        assert!(!app.newsfeed.is_open());
        assert!(app.has_newsfeed_return());
    });

    // Open the info panel, then verify Escape closes the info panel first
    // before the subsequent Escape returns cleanly to Newsfeed.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_info_panel_target(quill::state::InfoPanelTarget::Supergroup(13), window, cx);
        });
    });
    frames(vcx);
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| app.cancel_search(window, cx));
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(!app.info_panel_open());
        assert!(!app.newsfeed.is_open());
        assert!(app.has_newsfeed_return());
    });

    // Next Escape returns cleanly to Newsfeed.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| app.cancel_search(window, cx));
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.newsfeed.is_open());
        assert!(!app.has_newsfeed_return());
    });

    // Navigating directly to another chat clears stale return point.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.newsfeed_open_chat(ChatId(13), 1001, None, window, cx);
        });
    });
    frames(vcx);
    assert!(vcx.debug_bounds("chat-newsfeed-return").is_some());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_listed_chat(ChatId(11), window, cx);
        });
    });
    frames(vcx);
    app.read_with(vcx, |app, _| assert!(!app.has_newsfeed_return()));
    assert!(vcx.debug_bounds("chat-newsfeed-return").is_none());

    // Direct re-selection of the SAME chat from the chat list also clears return point.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_newsfeed(cx);
            app.newsfeed_open_chat(ChatId(13), 1001, None, window, cx);
        });
    });
    frames(vcx);
    assert!(vcx.debug_bounds("chat-newsfeed-return").is_some());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_listed_chat(ChatId(13), window, cx);
        });
    });
    frames(vcx);
    app.read_with(vcx, |app, _| assert!(!app.has_newsfeed_return()));
    assert!(vcx.debug_bounds("chat-newsfeed-return").is_none());

    // Explicit dismiss and Farewell both clear cleanly.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_newsfeed(cx);
            app.newsfeed_open_chat(ChatId(13), 1001, None, window, cx);
        });
    });
    frames(vcx);
    app.update(vcx, |app, cx| app.dismiss_newsfeed_return(cx));
    frames(vcx);
    app.read_with(vcx, |app, _| assert!(!app.has_newsfeed_return()));

    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_newsfeed(cx);
            app.newsfeed_open_chat(ChatId(13), 1001, None, window, cx);
            NewsfeedUi::farewell(app, window, cx);
            app.leave_open_chat(window, cx);
        });
    });
    frames(vcx);
    app.read_with(vcx, |app, _| assert!(!app.has_newsfeed_return()));
}

#[gpui_kit::test]
fn newsfeed_ux_polish_full_ui_permutation_matrix(cx: &mut TestAppContext) {
    quill::power_saving::isolate_for_tests();
    let _prefs = own_appearance_prefs("quill-newsfeed-ux-matrix");

    // 1. Wide Classic + Standard + Top folder strip + Light
    let (classic_app, mut classic_vcx) =
        new_app_sized(cx, "quill-newsfeed-matrix-classic", 1280., 860.);
    let classic_vcx = &mut classic_vcx;
    classic_vcx.update(|window, cx| {
        crate::ui::chat_theme::set_theme_mode(
            gpui_kit::component::ThemeMode::Light,
            Some(window),
            cx,
        );
        cx.set_reduce_motion(true);
    });
    frames(classic_vcx);
    classic_app.update(classic_vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.theme = ThemeChoice::Light;
            a.auto_night = AutoNight::Off;
            a.layout = LayoutStyle::Classic;
            a.density = quill::density::Density::Standard;
            a.material = Material::Solid;
            a.glassiness = GlassCoverage::Custom(GlassGroups::default());
            a.folder_tabs_view = FolderTabsView::Top;
        });
        seed_rich_newsfeed(app, 4);
        app.open_newsfeed(cx);
    });
    frames(classic_vcx);
    classic_vcx.update(|window, cx| {
        classic_app.update(cx, |app, cx| {
            app.newsfeed_open_message(ChatId(13), MessageId(1001), None, window, cx);
        });
    });
    frames(classic_vcx);
    let ret_bounds = classic_vcx
        .debug_bounds("chat-newsfeed-return")
        .expect("classic wide Back to Newsfeed");
    let id_bounds = classic_vcx
        .debug_bounds("conversation-identity")
        .expect("classic conversation identity");
    assert!(ret_bounds.right() <= id_bounds.origin.x + px(1.));
    classic_vcx.update(|window, cx| window.click("chat-newsfeed-return-btn", cx));
    frames(classic_vcx);
    classic_app.read_with(classic_vcx, |app, _| assert!(app.newsfeed.is_open()));

    // 2. Wide Floating + Glass Full + Compact + Left folder rail + Dark
    let (float_app, mut float_vcx) =
        new_app_sized(cx, "quill-newsfeed-matrix-floating", 1280., 860.);
    let float_vcx = &mut float_vcx;
    float_vcx.update(|window, cx| {
        crate::ui::chat_theme::set_theme_mode(
            gpui_kit::component::ThemeMode::Dark,
            Some(window),
            cx,
        );
        cx.set_reduce_motion(false);
    });
    frames(float_vcx);
    float_app.update(float_vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.theme = ThemeChoice::Dark;
            a.auto_night = AutoNight::Off;
            a.layout = LayoutStyle::Floating;
            a.density = quill::density::Density::Compact;
            a.material = Material::Glass;
            a.glassiness = GlassCoverage::Notch(Glassiness::Full);
            a.folder_tabs_view = FolderTabsView::Left;
        });
        seed_rich_newsfeed(app, 4);
        app.open_newsfeed(cx);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(float_vcx);

    // Toggle to Expanded and confirm floating header clearance mid-flight and settled.
    float_vcx.update(|window, cx| window.click("newsfeed-view-mode-toggle", cx));
    float_vcx.update(|window, cx| window.render_frame(cx));
    float_vcx
        .executor()
        .advance_clock(Duration::from_millis(100));
    float_vcx.update(|window, cx| window.render_frame(cx));
    let float_hdr = float_vcx
        .debug_bounds("newsfeed-floating-header")
        .expect("floating newsfeed header");
    let first_card = float_vcx
        .debug_bounds("newsfeed-expanded-card-1001")
        .expect("first card mid-transition");
    assert!(first_card.origin.y >= float_hdr.bottom());
    float_vcx
        .executor()
        .advance_clock(VIEW_MODE_TRANSITION_DURATION);
    frames(float_vcx);

    // Open channel post from Floating+Glass+Compact+LeftRail Newsfeed -> check header pill fit!
    float_vcx.update(|window, cx| {
        float_app.update(cx, |app, cx| {
            app.newsfeed_open_message(ChatId(13), MessageId(1002), None, window, cx);
        });
    });
    frames(float_vcx);
    let pill_bounds = float_vcx
        .debug_bounds("conversation-bars-card")
        .expect("floating conversation header pill");
    let float_ret = float_vcx
        .debug_bounds("chat-newsfeed-return")
        .expect("floating Back to Newsfeed");
    let float_id = float_vcx
        .debug_bounds("conversation-identity")
        .expect("floating channel identity");
    assert!(float_ret.origin.x >= pill_bounds.origin.x);
    assert!(float_ret.bottom() <= pill_bounds.bottom() + px(1.));
    assert!(float_ret.right() <= float_id.origin.x + px(1.));
    float_vcx.update(|window, cx| window.click("chat-newsfeed-return-btn", cx));
    frames(float_vcx);
    float_app.read_with(float_vcx, |app, _| assert!(app.newsfeed.is_open()));

    // 3. Narrow one-column Floating + Glass Full + Compact (540px, Dark)
    //    followed by Classic + Glass Off + Standard + Light on the same narrow window.
    let (narrow_app, mut narrow_vcx) =
        new_app_sized(cx, "quill-newsfeed-matrix-narrow", 540., 800.);
    let narrow_vcx = &mut narrow_vcx;
    narrow_vcx.update(|window, cx| {
        crate::ui::chat_theme::set_theme_mode(
            gpui_kit::component::ThemeMode::Dark,
            Some(window),
            cx,
        );
        cx.set_reduce_motion(true);
    });
    frames(narrow_vcx);
    narrow_app.update(narrow_vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.theme = ThemeChoice::Dark;
            a.auto_night = AutoNight::Off;
            a.layout = LayoutStyle::Floating;
            a.density = quill::density::Density::Compact;
            a.material = Material::Glass;
            a.glassiness = GlassCoverage::Notch(Glassiness::Full);
        });
        seed_rich_newsfeed(app, 3);
        app.open_newsfeed(cx);
    });
    frames(narrow_vcx);
    narrow_vcx.update(|window, cx| {
        narrow_app.update(cx, |app, cx| {
            app.newsfeed_open_message(ChatId(13), MessageId(1001), None, window, cx);
        });
    });
    frames(narrow_vcx);
    let narrow_ret = narrow_vcx
        .debug_bounds("chat-newsfeed-return")
        .expect("narrow Floating Back to Newsfeed");
    let narrow_id = narrow_vcx
        .debug_bounds("conversation-identity")
        .expect("narrow Floating channel identity");
    assert!(narrow_ret.right() <= narrow_id.origin.x + px(1.));
    assert!(narrow_id.size.width > px(60.));
    narrow_vcx.update(|window, cx| window.click("chat-newsfeed-return-btn", cx));
    frames(narrow_vcx);
    narrow_app.read_with(narrow_vcx, |app, _| assert!(app.newsfeed.is_open()));

    // Switch narrow window to Classic + Glass Off + Standard + Light and verify again.
    narrow_vcx.update(|window, cx| {
        crate::ui::chat_theme::set_theme_mode(
            gpui_kit::component::ThemeMode::Light,
            Some(window),
            cx,
        );
        narrow_app.update(cx, |app, cx| {
            app.set_appearance(cx, |a| {
                a.theme = ThemeChoice::Light;
                a.auto_night = AutoNight::Off;
                a.layout = LayoutStyle::Classic;
                a.density = quill::density::Density::Standard;
                a.material = Material::Solid;
                a.glassiness = GlassCoverage::Custom(GlassGroups::default());
            });
            app.newsfeed_open_message(ChatId(13), MessageId(1002), None, window, cx);
        });
    });
    frames(narrow_vcx);
    let narrow_classic_ret = narrow_vcx
        .debug_bounds("chat-newsfeed-return")
        .expect("narrow Classic Back to Newsfeed");
    let narrow_classic_id = narrow_vcx
        .debug_bounds("conversation-identity")
        .expect("narrow Classic channel identity");
    assert!(narrow_classic_ret.right() <= narrow_classic_id.origin.x + px(1.));
    assert!(narrow_classic_id.size.width > px(60.));
    narrow_vcx.update(|window, cx| window.click("chat-newsfeed-return-btn", cx));
    frames(narrow_vcx);
    narrow_app.read_with(narrow_vcx, |app, _| assert!(app.newsfeed.is_open()));
    assert!(narrow_vcx.debug_bounds("newsfeed-back").is_some());
    narrow_vcx.update(|window, cx| window.click("newsfeed-back-btn", cx));
    frames(narrow_vcx);
    narrow_app.read_with(narrow_vcx, |app, _| {
        assert!(!app.newsfeed.is_open());
        assert!(app.open_chat_id().is_none());
    });

    // 4. Medium drawer-band Floating + Glass Full + Compact + Dark (820px)
    let (drawer_app, mut drawer_vcx) =
        new_app_sized(cx, "quill-newsfeed-matrix-drawer", 820., 800.);
    let drawer_vcx = &mut drawer_vcx;
    drawer_vcx.update(|window, cx| {
        crate::ui::chat_theme::set_theme_mode(
            gpui_kit::component::ThemeMode::Dark,
            Some(window),
            cx,
        );
        cx.set_reduce_motion(true);
    });
    frames(drawer_vcx);
    drawer_app.update(drawer_vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.theme = ThemeChoice::Dark;
            a.auto_night = AutoNight::Off;
            a.layout = LayoutStyle::Floating;
            a.density = quill::density::Density::Compact;
            a.material = Material::Glass;
            a.glassiness = GlassCoverage::Notch(Glassiness::Full);
        });
        seed_rich_newsfeed(app, 3);
        app.open_newsfeed(cx);
    });
    frames(drawer_vcx);
    drawer_vcx.update(|window, cx| {
        drawer_app.update(cx, |app, cx| {
            app.newsfeed_open_message(ChatId(13), MessageId(1001), None, window, cx);
        });
    });
    frames(drawer_vcx);
    let drawer_pill = drawer_vcx
        .debug_bounds("conversation-bars-card")
        .expect("drawer floating conversation header pill");
    let drawer_ret = drawer_vcx
        .debug_bounds("chat-newsfeed-return")
        .expect("drawer Back to Newsfeed");
    let drawer_id = drawer_vcx
        .debug_bounds("conversation-identity")
        .expect("drawer channel identity");
    assert!(drawer_ret.origin.x >= drawer_pill.origin.x);
    assert!(drawer_ret.bottom() <= drawer_pill.bottom() + px(1.));
    assert!(drawer_ret.right() <= drawer_id.origin.x + px(1.));
    drawer_vcx.update(|window, cx| window.click("chat-newsfeed-return-btn", cx));
    frames(drawer_vcx);
    drawer_app.read_with(drawer_vcx, |app, _| assert!(app.newsfeed.is_open()));
}
