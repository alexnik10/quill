//! Bottom-aligned short chats and transitions to/from tall scrolled chats,
//! verified through the real app, scroller and paint.

use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::conversation::HistoryViewport;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Bounds, Entity, ListOffset, Modifiers, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, TouchPhase, VisualTestContext, point, px, size,
};
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, MessageId};
use quill::layout_style::LayoutStyle;
use quill::state::SavedScroll;
use quill::telegram::client::copy_and_parse;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const A: ChatId = ChatId(11);
const B: ChatId = ChatId(12);
const BASE_DATE: i64 = 1_790_631_720;

fn frames(vcx: &mut VisualTestContext) {
    for _ in 0..5 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn open_demo(
    cx: &mut TestAppContext,
    layout: LayoutStyle,
    height: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1100.), px(height)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    if layout != LayoutStyle::Classic {
        app.update(&mut vcx, |app, cx| {
            app.set_appearance(cx, |a| a.layout = layout);
        });
    }
    frames(&mut vcx);
    (app, vcx)
}

fn apply(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, jsons: &[String]) {
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let seq = AtomicU64::new(session.last_seq);
        for json in jsons {
            if let Some(owned) = copy_and_parse(json, &seq, &sink) {
                session.apply(owned);
            }
        }
        cx.notify();
    });
    frames(vcx);
}

fn message_json(id: i64, date: i64, outgoing: bool, text: &str) -> String {
    format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":{},"is_outgoing":{outgoing},"date":{date},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}}}}"#,
        A.0
    )
}

fn viewport(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> HistoryViewport {
    app.read_with(vcx, |app, _| app.history.viewport.get())
        .expect("history painted")
}

fn row_bounds(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    id: i64,
) -> Option<Bounds<Pixels>> {
    app.read_with(vcx, |app, _| {
        app.history
            .hit_rows
            .borrow()
            .iter()
            .find(|(ix, _)| {
                app.history
                    .rows
                    .get(*ix)
                    .is_some_and(|row| row.contains(MessageId(id)))
            })
            .map(|(_, bounds)| *bounds)
    })
}

fn wheel(vcx: &mut VisualTestContext, at: gpui_kit::Point<Pixels>, dy: f32) {
    vcx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., dy / 20.)),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: gpui_kit::ScrollSource::Pointer,
    });
    vcx.executor().advance_clock(gpui_kit::WHEEL_GLIDE_DURATION);
    vcx.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    frames(vcx);
}

#[gpui_kit::test]
fn short_chat_anchors_at_the_bottom_above_the_composer(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-bottom-align-short");
    for layout in [LayoutStyle::Classic, LayoutStyle::Floating] {
        let (app, mut vcx) = open_demo(cx, layout, 700.);
        let vcx = &mut vcx;
        // Mark all 3 demo messages read so read-receipt reporting runs cleanly.
        apply(
            &app,
            vcx,
            &[format!(
                r#"{{"@type":"updateChatReadInbox","chat_id":{},"last_read_inbox_message_id":103,"unread_count":0}}"#,
                A.0
            )],
        );

        let view = viewport(&app, vcx);
        let first = row_bounds(&app, vcx, 101).expect("first row painted");
        let last = row_bounds(&app, vcx, 103).expect("last row painted");

        assert!(
            first.top() > view.readable.top() + px(200.),
            "{layout:?}: short chat must anchor at bottom, not float at top (first.top={:?}, readable.top={:?})",
            first.top(),
            view.readable.top()
        );
        let gap_below = view.readable.bottom() - last.bottom();
        assert!(
            gap_below >= px(0.) && gap_below <= px(24.),
            "{layout:?}: last row must sit just above composer/readable bottom (gap={gap_below:?})"
        );

        app.read_with(vcx, |app, cx| {
            let scroller = app.history.scroller.read(cx);
            let count = scroller.item_count();
            assert_eq!(count, 3);
            assert!(scroller.is_following_tail());
            assert!(!scroller.is_scrolled_up());
            assert_eq!(scroller.top_anchor(), None);
            assert_eq!(scroller.logical_scroll_top().item_ix, count);
            let (above, below, _) = scroller.distance_to_edges().expect("laid out");
            assert!(above < px(1.), "{layout:?}: short chat above={above:?}");
            assert!(below < px(1.), "{layout:?}: short chat below={below:?}");

            let on_screen = app.history.on_screen.borrow();
            let seen = app.history.seen.borrow();
            let seen_ids = seen
                .as_ref()
                .filter(|(chat, _)| *chat == A)
                .map(|(_, ids)| ids.as_slice())
                .unwrap_or(&[]);
            for id in [101, 102, 103] {
                assert!(on_screen.contains(&MessageId(id)), "{id} on screen");
                assert!(seen_ids.contains(&MessageId(id)), "{id} seen");
            }
            assert_eq!(
                app.history
                    .reported_visible
                    .as_ref()
                    .map(|r| r.ids.as_slice()),
                Some(seen_ids)
            );
        });
    }
}

#[gpui_kit::test]
fn short_chat_grows_past_viewport_and_transitions_to_tail_following(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-bottom-align-grow");
    let (app, mut vcx) = open_demo(cx, LayoutStyle::Classic, 700.);
    let vcx = &mut vcx;

    // Grow past viewport in batches, staying pinned to the bottom throughout.
    let mut next_id = 104i64;
    for batch in 0..4 {
        let updates: Vec<String> = (0..10)
            .map(|_| {
                let id = next_id;
                next_id += 1;
                message_json(
                    id,
                    BASE_DATE + (id - 100) * 60,
                    id % 2 == 0,
                    &format!("Growing message {id} with words to add height"),
                )
            })
            .collect();
        apply(&app, vcx, &updates);
        let view = viewport(&app, vcx);
        let last = row_bounds(&app, vcx, next_id - 1).expect("newest row painted");
        assert!(
            last.bottom() <= view.readable.bottom() + px(1.),
            "batch {batch}: newest row bottom {:?} past {:?}",
            last.bottom(),
            view.readable.bottom()
        );
        app.read_with(vcx, |app, cx| {
            let scroller = app.history.scroller.read(cx);
            assert!(
                scroller.is_following_tail(),
                "batch {batch}: following tail"
            );
            assert!(!scroller.is_scrolled_up(), "batch {batch}: not scrolled up");
        });
    }

    // Now tall: row 101 is above the viewport and `distance_to_edges` sees it.
    app.read_with(vcx, |app, cx| {
        let (above, below, _) = app
            .history
            .scroller
            .read(cx)
            .distance_to_edges()
            .expect("laid out");
        assert!(above > px(100.), "grown past viewport: above={above:?}");
        assert!(below < px(1.), "still at tail: below={below:?}");
    });

    // Wheel up leaves the tail; jumping back to latest resumes tail following.
    let center = viewport(&app, vcx).full.center();
    wheel(vcx, center, 400.);
    app.read_with(vcx, |app, cx| {
        let scroller = app.history.scroller.read(cx);
        assert!(scroller.is_scrolled_up());
        assert!(!scroller.is_following_tail());
        assert!(scroller.top_anchor().is_some());
        assert!(scroller.logical_scroll_top().item_ix < scroller.item_count());
    });

    app.update(vcx, |app, cx| app.jump_to_latest_messages(cx));
    frames(vcx);
    app.read_with(vcx, |app, cx| {
        let scroller = app.history.scroller.read(cx);
        assert!(scroller.is_following_tail());
        assert!(!scroller.is_scrolled_up());
        assert_eq!(scroller.top_anchor(), None);
    });
}

#[gpui_kit::test]
fn switching_away_and_back_keeps_short_chat_at_tail_and_restores_scrolled_tall_chat(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-bottom-align-switch");
    let (app, mut vcx) = open_demo(cx, LayoutStyle::Classic, 700.);
    let vcx = &mut vcx;

    // Short chat A starts at tail with nothing in `scroll_memory`.
    app.read_with(vcx, |app, cx| {
        assert!(app.history.scroller.read(cx).is_following_tail());
        assert_eq!(app.history.scroll_memory.get((A.0, None, 0)), None);
    });

    // Switch to short chat B (1 message): B also anchors at the bottom.
    app.update_in(vcx, |app, window, cx| app.select_listed_chat(B, window, cx));
    frames(vcx);
    let view_b = viewport(&app, vcx);
    let row_b = row_bounds(&app, vcx, 40).expect("chat B message painted");
    assert!(row_b.top() > view_b.readable.top() + px(200.));
    assert!(view_b.readable.bottom() - row_b.bottom() <= px(24.));
    app.read_with(vcx, |app, cx| {
        assert!(app.history.scroller.read(cx).is_following_tail());
    });

    // Switch back to short chat A: still at tail, anchored at the bottom.
    app.update_in(vcx, |app, window, cx| app.select_listed_chat(A, window, cx));
    frames(vcx);
    let view_a = viewport(&app, vcx);
    let last_a = row_bounds(&app, vcx, 103).expect("chat A last message painted");
    assert!(view_a.readable.bottom() - last_a.bottom() <= px(24.));
    app.read_with(vcx, |app, cx| {
        assert!(app.history.scroller.read(cx).is_following_tail());
        assert_eq!(app.history.scroll_memory.get((A.0, None, 0)), None);
    });

    // Make A tall, scroll to row 20 + 12px, and verify `scroll_memory` records it.
    let tall: Vec<String> = (104..164)
        .map(|id| {
            message_json(
                id,
                BASE_DATE + (id - 100) * 60,
                id % 2 == 0,
                &format!("Tall message {id} with words"),
            )
        })
        .collect();
    apply(&app, vcx, &tall);
    apply(
        &app,
        vcx,
        &[format!(
            r#"{{"@type":"updateChatReadInbox","chat_id":{},"last_read_inbox_message_id":163,"unread_count":0}}"#,
            A.0
        )],
    );

    app.update(vcx, |app, cx| {
        app.history.scroller.update(cx, |state, cx| {
            state.scroll_to_offset(
                ListOffset {
                    item_ix: 20,
                    offset_in_item: px(12.),
                },
                cx,
            );
        });
    });
    frames(vcx);

    let expected_id = app.read_with(vcx, |app, cx| {
        let (ix, off) = app
            .history
            .scroller
            .read(cx)
            .top_anchor()
            .expect("scrolled up");
        assert_eq!((ix, off), (20, 12.));
        let id = app.history.rows[20].first_id().expect("row 20 id");
        assert_eq!(
            app.history.scroll_memory.get((A.0, None, 0)),
            Some(SavedScroll {
                anchor: id,
                offset: 12.,
            })
        );
        id
    });

    // Leave A without dropping its saved scroll (as when opening a reply thread
    // over A) and return: `anchor_opened_history` restores row 20 + 12px.
    app.update(vcx, |app, cx| {
        app.demo_session.as_mut().expect("demo").open_chat(B);
        cx.notify();
    });
    frames(vcx);
    app.update(vcx, |app, cx| {
        app.demo_session.as_mut().expect("demo").open_chat(A);
        cx.notify();
    });
    frames(vcx);

    app.read_with(vcx, |app, cx| {
        let scroller = app.history.scroller.read(cx);
        assert!(!scroller.is_following_tail());
        assert!(scroller.is_scrolled_up());
        let (ix, off) = scroller.top_anchor().expect("restored away from tail");
        assert_eq!(app.history.rows[ix].first_id(), Some(expected_id));
        assert!((off - 12.).abs() < 0.5, "restored offset {off}");
    });

    // Opening A again from the chat list drops saved scroll and lands at the bottom.
    app.update_in(vcx, |app, window, cx| app.select_listed_chat(B, window, cx));
    frames(vcx);
    app.update_in(vcx, |app, window, cx| app.select_listed_chat(A, window, cx));
    frames(vcx);
    app.read_with(vcx, |app, cx| {
        assert!(app.history.scroller.read(cx).is_following_tail());
        assert_eq!(app.history.scroll_memory.get((A.0, None, 0)), None);
    });
}

#[gpui_kit::test]
fn opening_at_unread_reply_and_target_message_offsets(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-bottom-align-jumps");
    let (app, mut vcx) = open_demo(cx, LayoutStyle::Classic, 700.);
    let vcx = &mut vcx;

    // 1. Short chat with 2 unread messages fits on the last screen: opens at
    // bottom without an unread divider, landing clears cleanly.
    apply(
        &app,
        vcx,
        &[format!(
            r#"{{"@type":"updateChatReadInbox","chat_id":{},"last_read_inbox_message_id":101,"unread_count":2}}"#,
            A.0
        )],
    );
    app.update_in(vcx, |app, window, cx| app.select_listed_chat(B, window, cx));
    frames(vcx);
    app.update_in(vcx, |app, window, cx| app.select_listed_chat(A, window, cx));
    frames(vcx);
    let view = viewport(&app, vcx);
    let last = row_bounds(&app, vcx, 103).expect("last row painted");
    assert!(view.readable.bottom() - last.bottom() <= px(24.));
    app.read_with(vcx, |app, cx| {
        assert!(app.history.scroller.read(cx).is_following_tail());
        assert_eq!(app.history.aim.landing(), None);
    });

    // 2. Jumping to a message in a short chat finishes landing and keeps bottom alignment.
    app.update(vcx, |app, cx| {
        let _ = app
            .demo_session
            .as_mut()
            .expect("demo")
            .begin_chat_search_jump(MessageId(101));
        cx.notify();
    });
    frames(vcx);
    let view = viewport(&app, vcx);
    let last = row_bounds(&app, vcx, 103).expect("last row painted");
    assert!(view.readable.bottom() - last.bottom() <= px(24.));
    app.read_with(vcx, |app, _| {
        assert_eq!(app.history.aim.landing(), None);
    });

    // 3. Tall chat: jumping to a message near the end (inside the last screen,
    // above viewport centre) uses `scroll_by` from the bottom-aligned end and
    // centers the target rather than snapping back to the bottom.
    let tall: Vec<String> = (104..160)
        .map(|id| {
            message_json(
                id,
                BASE_DATE + (id - 100) * 60,
                id % 2 == 0,
                &format!("Message {id} with enough text for a normal bubble row"),
            )
        })
        .collect();
    apply(&app, vcx, &tall);
    apply(
        &app,
        vcx,
        &[format!(
            r#"{{"@type":"updateChatReadInbox","chat_id":{},"last_read_inbox_message_id":159,"unread_count":0}}"#,
            A.0
        )],
    );

    // Pick a message a few rows from the end so initial `scroll_to_offset`
    // hits bottom clamp and `advance_landing` must `scroll_by(negative)`.
    let target = 152i64;
    app.update(vcx, |app, cx| {
        let _ = app
            .demo_session
            .as_mut()
            .expect("demo")
            .begin_chat_search_jump(MessageId(target));
        cx.notify();
    });
    frames(vcx);
    let view = viewport(&app, vcx);
    let row = row_bounds(&app, vcx, target).expect("target row painted");
    let off = (row.center().y - view.readable.center().y).abs();
    assert!(
        off < px(2.),
        "near-tail jump target should center ({off:?} off, row={row:?}, view={:?})",
        view.readable
    );
}

#[gpui_kit::test]
fn prepending_older_messages_to_short_and_tall_chats_does_not_jump(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-bottom-align-prepend");
    let (app, mut vcx) = open_demo(cx, LayoutStyle::Classic, 700.);
    let vcx = &mut vcx;

    // Short chat at bottom: `distance_to_edges` shows `above == 0`, so preload
    // wants older history. Record exact painted bounds of 101, 102, and 103.
    let before_101 = row_bounds(&app, vcx, 101).expect("row 101 painted");
    let before_102 = row_bounds(&app, vcx, 102).expect("row 102 painted");
    let before_103 = row_bounds(&app, vcx, 103).expect("row 103 painted");

    // Prepend 40 older messages on the previous day so 101 keeps its day header.
    let older: Vec<String> = (61..=100)
        .map(|id| {
            message_json(
                id,
                BASE_DATE - 86_400 - (101 - id) * 60,
                id % 2 == 0,
                &format!("Older message {id} before the short chat"),
            )
        })
        .collect();
    apply(&app, vcx, &older);

    // Row 101 becomes index 40 (gaining `run_start` 8px gap at its top), while
    // its bottom and rows 102..=103 stay at their exact painted positions.
    let after_101 = row_bounds(&app, vcx, 101).expect("row 101 still painted");
    let after_102 = row_bounds(&app, vcx, 102).expect("row 102 still painted");
    let after_103 = row_bounds(&app, vcx, 103).expect("row 103 still painted");
    assert!(
        (after_101.bottom() - before_101.bottom()).abs() < px(1.),
        "row 101 bottom jumped from {:?} to {:?}",
        before_101.bottom(),
        after_101.bottom()
    );
    assert!(
        (after_102.top() - before_102.top()).abs() < px(1.),
        "row 102 jumped from {:?} to {:?}",
        before_102.top(),
        after_102.top()
    );
    assert!(
        (after_103.bottom() - before_103.bottom()).abs() < px(1.),
        "row 103 jumped from {:?} to {:?}",
        before_103.bottom(),
        after_103.bottom()
    );
    app.read_with(vcx, |app, cx| {
        assert!(app.history.scroller.read(cx).is_following_tail());
    });

    // Scrolled-up tall chat: wheel up, prepend 30 more older messages, verify
    // the visible top row does not jump.
    let center = viewport(&app, vcx).full.center();
    wheel(vcx, center, 400.);
    let watched = app.read_with(vcx, |app, cx| {
        let (ix, _) = app
            .history
            .scroller
            .read(cx)
            .top_anchor()
            .expect("scrolled up");
        app.history.rows[ix].first_id().expect("top row id").0
    });
    let before_watched = row_bounds(&app, vcx, watched).expect("watched painted");

    let even_older: Vec<String> = (31..=60)
        .map(|id| {
            message_json(
                id,
                BASE_DATE - 2 * 86_400 - (61 - id) * 60,
                id % 2 == 0,
                &format!("Even older message {id}"),
            )
        })
        .collect();
    apply(&app, vcx, &even_older);

    let after_watched = row_bounds(&app, vcx, watched).expect("watched still painted");
    assert!(
        (after_watched.top() - before_watched.top()).abs() < px(1.),
        "watched row jumped from {:?} to {:?}",
        before_watched.top(),
        after_watched.top()
    );
}
