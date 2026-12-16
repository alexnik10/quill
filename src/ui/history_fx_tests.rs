//! The floating date through the real app, list and render loop: it draws
//! while it fades and nothing while it rests, and it shows the day of the
//! row at the top from the moment that row is painted. Over the demo;
//! nothing reaches Telegram.

use crate::ui::app::QuillApp;
use crate::ui::frame_clock::take_slice_renders;
use crate::ui::history::demo_chat::{A, frames, open, select};
use gpui_kit::{
    Entity, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext,
    point, px,
};
use std::time::Duration;

const ROWS: usize = 300;
const CLEAR_OF_SEPARATOR: usize = 30;
const PAST_DAY_CHANGE_HOLD_MS: u64 = 3200;
const BEFORE_SCROLL_BAR_HIDES_MS: u64 = 900;

fn opened(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = open(cx, ROWS);
    select(&app, &mut vcx, A);
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    (app, vcx)
}

fn scroll_to(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, row: usize) {
    app.update(vcx, |app, cx| {
        app.history.scroller.update(cx, |state, cx| {
            state.scroll_to_offset(
                gpui_kit::ListOffset {
                    item_ix: row,
                    offset_in_item: px(12.),
                },
                cx,
            )
        });
    });
    vcx.run_until_parked();
}

fn day_start(app: &Entity<QuillApp>, vcx: &VisualTestContext) -> usize {
    app.read_with(vcx, |app, _| {
        let rows = &app.history.rows;
        (2 * CLEAR_OF_SEPARATOR..rows.len().saturating_sub(2 * CLEAR_OF_SEPARATOR))
            .find(|ix| rows.get(*ix).is_some_and(|row| row.day_label().is_some()))
            .expect("a day starts here")
    })
}

fn day_of(app: &Entity<QuillApp>, vcx: &VisualTestContext, row: usize) -> String {
    app.read_with(vcx, |app, _| {
        let rows = app.history.rows.get(..=row).expect("the row");
        rows.iter()
            .rev()
            .find_map(|row| row.day_label().map(str::to_string))
            .expect("a day")
    })
}

fn date_up(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, day: &str) -> bool {
    let label = app.read_with(vcx, |app, _| app.history.scroll_date.top_label.clone());
    vcx.debug_bounds("floating-date").is_some() && label.as_deref() == Some(day)
}

fn advance(vcx: &mut VisualTestContext, ms: u64) {
    for _ in 0..ms / 100 {
        vcx.executor().advance_clock(Duration::from_millis(100));
        vcx.run_until_parked();
    }
}

fn renders_over(vcx: &mut VisualTestContext, ms: u64) -> u32 {
    let _ = take_slice_renders();
    advance(vcx, ms);
    let drawn = take_slice_renders();
    drawn.get("conversation").copied().unwrap_or(0)
}

#[gpui_kit::test]
fn the_date_draws_nothing_while_it_rests(cx: &mut TestAppContext) {
    let (app, mut vcx) = opened(cx);
    let vcx = &mut vcx;
    let start = day_start(&app, vcx);
    let row = start + CLEAR_OF_SEPARATOR;
    let day = day_of(&app, vcx, row);
    scroll_to(&app, vcx, start - CLEAR_OF_SEPARATOR);
    scroll_to(&app, vcx, row);
    frames(vcx);
    assert!(renders_over(vcx, 1000) > 0, "it fades in");
    assert!(date_up(&app, vcx, &day));

    assert_eq!(renders_over(vcx, BEFORE_SCROLL_BAR_HIDES_MS), 0, "it rests");
    assert!(date_up(&app, vcx, &day));

    assert!(renders_over(vcx, 1200) > 1, "it fades out");
    assert!(!date_up(&app, vcx, &day));
    let clock = app.read_with(vcx, |app, _| app.frame.clock_running());
    assert!(!clock, "nothing asks for ticks");
}

#[gpui_kit::test]
fn a_later_scroll_moves_the_fade(cx: &mut TestAppContext) {
    let (app, mut vcx) = opened(cx);
    let vcx = &mut vcx;
    let row = day_start(&app, vcx) + CLEAR_OF_SEPARATOR;
    let day = day_of(&app, vcx, row);
    scroll_to(&app, vcx, row);
    frames(vcx);
    advance(vcx, PAST_DAY_CHANGE_HOLD_MS);
    scroll_to(&app, vcx, row + 1);
    frames(vcx);
    advance(vcx, 500);
    scroll_to(&app, vcx, row + 2);
    advance(vcx, 700);
    assert!(
        date_up(&app, vcx, &day),
        "the first timer only looked again"
    );
    advance(vcx, 500);
    assert!(!date_up(&app, vcx, &day), "a second after the last scroll");
}

#[gpui_kit::test]
fn the_date_shows_as_soon_as_a_separator_leaves_the_top(cx: &mut TestAppContext) {
    let (app, mut vcx) = opened(cx);
    let vcx = &mut vcx;
    let start = day_start(&app, vcx);
    let day = day_of(&app, vcx, start);
    app.update(vcx, |app, cx| {
        app.history.scroller.update(cx, |state, cx| {
            state.scroll_to_offset(
                gpui_kit::ListOffset {
                    item_ix: start,
                    offset_in_item: px(0.),
                },
                cx,
            )
        });
    });
    frames(vcx);
    assert!(!date_up(&app, vcx, &day), "the separator says it");
    advance(vcx, 300);

    let center = vcx.update(|window, _| window.bounds().center());
    vcx.simulate_event(ScrollEvent {
        position: center,
        delta: ScrollDelta::Pixels(point(px(0.), px(-10.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: gpui_kit::ScrollSource::Pointer,
    });
    vcx.run_until_parked();
    assert!(date_up(&app, vcx, &day));
    // One pill: the row's own one gives way to the floating one.
    let covered = app.read_with(vcx, |app, _| app.history.scroll_date.covered_row());
    assert_eq!(covered, Some(start), "the separator under the pill hides");
}

/// A reaction's fly leaves the history with its run: the first row drawn
/// after it ended takes it out, whichever message that row is.
#[gpui_kit::test]
fn a_finished_reaction_fly_leaves_the_slot(cx: &mut TestAppContext) {
    let (app, mut vcx) = opened(cx);
    let vcx = &mut vcx;
    let long_ago = quill::clock::Instant::now()
        .checked_sub(Duration::from_secs(5))
        .expect("the clock has run for five seconds");
    app.update(vcx, |app, cx| {
        app.history
            .reaction_fly
            .set(Some(crate::ui::history_fx::ReactionFly {
                chat_id: 1,
                message_id: 2,
                glyph: "x".into(),
                started: long_ago,
            }));
        assert!(app.reaction_fly_for(9, 9, cx).is_none());
        assert!(app.history.reaction_fly.take().is_none(), "the run ended");
    });
}

/// Sweep r4-10: a wheel sends no mouse move, so a link tooltip shown over a
/// row that scrolled away would stay at its old spot over other messages.
#[gpui_kit::test]
fn scrolling_the_history_ends_a_link_tooltip(cx: &mut TestAppContext) {
    let (app, mut vcx) = opened(cx);
    app.update(&mut vcx, |app, cx| {
        app.set_link_tooltip(
            Some((point(px(100.), px(100.)), "https://x.test".into())),
            cx,
        );
        assert!(app.chat_ui.link_tooltip.is_some());
    });
    scroll_to(&app, &mut vcx, 40);
    app.read_with(&vcx, |app, _| {
        assert!(app.chat_ui.link_tooltip.is_none(), "the tooltip went");
    });
}

/// A wheel scroll that keeps the list scrolled up changes neither
/// "scrolled up" nor "following the tail", so the kit scroller does not
/// notify; each scroll still reaches the history as `MessageScrolled`, which
/// ends a link tooltip, shows the date pill and records the reading position
/// (the same handler asks for the next page, `preload_history_by_scroll`).
#[gpui_kit::test]
fn a_scroll_that_stays_scrolled_up_still_drives_the_date_and_saved_place(cx: &mut TestAppContext) {
    let (app, mut vcx) = opened(cx);
    let vcx = &mut vcx;
    let row = day_start(&app, vcx) + CLEAR_OF_SEPARATOR;
    scroll_to(&app, vcx, row);
    frames(vcx);
    let wheel = |vcx: &mut VisualTestContext, at| {
        vcx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-30.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: gpui_kit::ScrollSource::Pointer,
        });
    };
    let at = app.read_with(vcx, |app, _| {
        app.history
            .viewport
            .get()
            .map(|view| view.full)
            .expect("history painted")
            .center()
    });
    // The first scroll the list reports is the one that left the tail.
    wheel(vcx, at);
    frames(vcx);
    // Let the pill shown by these scrolls fade out.
    advance(vcx, PAST_DAY_CHANGE_HOLD_MS + 2000);
    let saved = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.update(vcx, |app, _| {
            app.history
                .scroll_memory
                .get((A.0, None, 0))
                .map(|s| s.anchor)
        })
    };
    let before = saved(&app, vcx);
    let pill_before = vcx.debug_bounds("floating-date").is_some();
    assert!(!pill_before, "the pill rests before the scroll");

    // A wheel sends no mouse move, so only the scroll handler ends a link
    // tooltip.
    app.update(vcx, |app, cx| {
        app.set_link_tooltip(Some((at, "https://x.test".into())), cx);
    });
    let top = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, cx| {
            let top = app.history.scroller.read(cx).logical_scroll_top();
            (top.item_ix, f32::from(top.offset_in_item))
        })
    };
    let top_before = top(&app, vcx);
    // Scrolls with no gesture around them (a trackpad gesture's start and
    // end notify the list through its bounce as well), enough to move past
    // a row.
    for _ in 0..8 {
        wheel(vcx, at);
    }
    frames(vcx);
    assert_ne!(top(&app, vcx), top_before, "the wheel scrolled the list");
    let still_up = app.read_with(vcx, |app, cx| {
        app.history.scroller.read(cx).is_scrolled_up()
    });
    assert!(still_up, "the scroll kept the list scrolled up");
    app.read_with(vcx, |app, _| {
        assert!(
            app.chat_ui.link_tooltip.is_none(),
            "the scroll handler ran and ended the tooltip"
        );
    });
    assert!(
        vcx.debug_bounds("floating-date").is_some(),
        "the date pill shows for the scroll"
    );
    assert_ne!(
        saved(&app, vcx),
        before,
        "the reading position follows the scroll"
    );
}
