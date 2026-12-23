//! A flight with nothing but the frame clock to move it, in either window
//! and when the chip or the window goes away.

use super::reaction_chip_art::reaction_head;
use super::reaction_chip_tests::{bounds, only, open_with, settle};
use crate::ui::app::QuillApp;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, point, px, size};
use quill::ids::{ChatId, MessageId};
use quill::state::ReactionChoice;

const CHAT: ChatId = ChatId(11);
const COUNTS: i64 = 9_603;
const STICKER: i64 = 9_604;
const CENTER_FILE: i32 = 7_601;
const AWAITING: &str = "reaction-art-9603-0-still-awaiting";

fn pick_in(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, window: Option<ChatId>) {
    app.update(vcx, |app, cx| {
        app.in_window_scope(window, cx, |app, cx| {
            app.pick_reaction(
                CHAT,
                MessageId(COUNTS),
                ReactionChoice::Emoji("👍".into()),
                point(px(700.), px(300.)),
                cx,
            );
        });
    });
}

/// A second of the frame clock, and nothing else asking for a draw.
fn clock(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    for _ in 0..30 {
        app.read_with(vcx, |app, _| app.players.stickers.settle());
        frame(vcx);
    }
}

fn plays(app: &Entity<QuillApp>, vcx: &VisualTestContext) -> bool {
    app.read_with(vcx, |app, _| {
        app.players
            .stickers
            .head_progress(reaction_head(CHAT, MessageId(COUNTS), "👍", 1), CENTER_FILE)
            .is_some()
    })
}

fn landed(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    assert!(bounds(vcx, "reaction-flight").is_none(), "still in the air");
    assert!(bounds(vcx, AWAITING).is_none(), "the chip is still empty");
    assert!(bounds(vcx, "reaction-art-9603-0").is_some());
    assert!(plays(app, vcx), "and plays");
}

#[gpui_kit::test]
fn a_flight_lands_on_the_clock_alone(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    vcx.update(|window, _| window.activate_window());
    settle(&app, &mut vcx);
    pick_in(&app, &mut vcx, None);
    clock(&app, &mut vcx);
    landed(&app, &mut vcx);
}

#[gpui_kit::test]
fn a_flight_in_a_chat_window_lands_there(cx: &mut TestAppContext) {
    let (app, mut main) = open_with(cx, true);
    // The tall messages under the chips would push them off the small window.
    only(&app, &mut main, &[COUNTS]);
    let main_window = main.update(|window, _| window.window_handle());
    // The demo has no server to load the chat from again.
    let history = app.update(&mut main, |app, _| {
        let session = app.demo_session.as_mut().expect("demo");
        session.histories.remove(&CHAT.0)
    });
    main.update(|window, cx| {
        app.update(cx, |app, cx| app.open_chat_in_new_window(CHAT, window, cx));
    });
    main.run_until_parked();
    app.update(&mut main, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        session
            .histories
            .insert(CHAT.0, history.expect("the loaded chat"));
        cx.notify();
    });
    let chat_window = main
        .windows()
        .into_iter()
        .find(|window| window.window_id() != main_window.window_id())
        .expect("the chat window");
    let mut vcx = VisualTestContext::from_window(chat_window, &main);
    vcx.update(|window, _| window.activate_window());
    // The chips' pictures were cached by the main window: forget them, so
    // this window opens the clips itself and has them when the chip lands.
    app.read_with(&vcx, |app, _| {
        if let Ok(mut stills) = app.players.reaction_stills.try_borrow_mut() {
            *stills = Default::default();
        }
    });
    settle(&app, &mut vcx);
    assert!(
        bounds(&mut vcx, "reaction-art-9603-0").is_some(),
        "the chat window shows the chips"
    );
    pick_in(&app, &mut vcx, Some(CHAT));
    clock(&app, &mut vcx);
    landed(&app, &mut vcx);
}

#[gpui_kit::test]
fn losing_focus_ends_the_flight_at_once(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    vcx.update(|window, _| window.activate_window());
    settle(&app, &mut vcx);
    pick_in(&app, &mut vcx, None);
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(60));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.simulate_next_frame(cx));
    vcx.run_until_parked();
    assert!(bounds(&mut vcx, "reaction-flight").is_some(), "in the air");
    vcx.deactivate_window();
    clock(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-flight").is_none(), "over");
    assert!(
        bounds(&mut vcx, AWAITING).is_none(),
        "the chip is still empty"
    );
    assert!(bounds(&mut vcx, "reaction-art-9603-0").is_some());
}

#[gpui_kit::test]
fn a_chip_scrolled_into_view_later_shows_its_emoji(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[COUNTS, STICKER]);
    vcx.update(|window, _| window.activate_window());
    // Too short for both: the history rests at its end, past the chips.
    vcx.simulate_resize(size(px(1000.), px(320.)));
    settle(&app, &mut vcx);
    pick_in(&app, &mut vcx, None);
    clock(&app, &mut vcx);
    assert!(!plays(&app, &vcx), "not drawn yet");
    app.update(&mut vcx, |app, cx| {
        app.history.scroller.update(cx, |state, cx| {
            state.scroll_to_item(0, cx);
        });
    });
    app.read_with(&vcx, |app, _| app.players.stickers.settle());
    clock(&app, &mut vcx);
    landed(&app, &mut vcx);
}

/// 30ms of the frame clock at a time.
fn frame(vcx: &mut VisualTestContext) {
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(30));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.simulate_next_frame(cx));
    vcx.run_until_parked();
}

fn wheel_up_by(vcx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>, by: f32) {
    vcx.simulate_event(gpui_kit::ScrollEvent {
        position: at,
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-by))),
        ..Default::default()
    });
    vcx.run_until_parked();
}

/// A short window scrolled to the chips, with room to scroll further.
fn at_the_chips(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[COUNTS, STICKER]);
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(1000.), px(360.)));
    settle(&app, &mut vcx);
    app.update(&mut vcx, |app, cx| {
        app.history.scroller.update(cx, |state, cx| {
            state.scroll_to_item(0, cx);
        });
    });
    settle(&app, &mut vcx);
    (app, vcx)
}

#[gpui_kit::test]
fn a_chip_above_the_list_is_no_landing_place(cx: &mut TestAppContext) {
    let (app, mut vcx) = at_the_chips(cx);
    let chip = bounds(&mut vcx, "reaction-chip-9603-0").expect("the chip");
    let top = app.read_with(&vcx, |app, _| {
        app.history.viewport.get().expect("painted").readable.top()
    });
    // Its middle just behind the header.
    let at = point(chip.center().x, top + px(60.));
    wheel_up_by(&mut vcx, at, f32::from(chip.center().y - top) + 3.);
    settle(&app, &mut vcx);
    let moved = bounds(&mut vcx, "reaction-chip-9603-0").expect("still drawn");
    assert!(moved.center().y < top && moved.bottom() > top, "{moved:?}");
    pick_in(&app, &mut vcx, None);
    for _ in 0..4 {
        frame(&mut vcx);
        assert!(
            bounds(&mut vcx, "reaction-flight").is_none(),
            "over the header"
        );
    }
}

#[gpui_kit::test]
fn the_flight_follows_a_chip_that_scrolls(cx: &mut TestAppContext) {
    let (app, mut vcx) = at_the_chips(cx);
    pick_in(&app, &mut vcx, None);
    vcx.run_until_parked();
    frame(&mut vcx);
    frame(&mut vcx);
    let before = bounds(&mut vcx, "reaction-chip-9603-0").expect("the chip");
    wheel_up_by(&mut vcx, point(before.center().x, before.center().y), 30.);
    for _ in 0..7 {
        frame(&mut vcx);
    }
    // 297ms of 300: all but landed.
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(27));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.simulate_next_frame(cx));
    vcx.run_until_parked();
    let after = bounds(&mut vcx, "reaction-chip-9603-0").expect("the chip");
    assert!(
        before.center().y - after.center().y > px(20.),
        "it scrolled"
    );
    let flying = bounds(&mut vcx, "reaction-flight").expect("in the air");
    let off = f32::from(flying.center().y - after.center().y).abs();
    assert!(off < 8., "heading for where the chip is now: {off}");
}

#[gpui_kit::test]
fn the_flight_starts_at_the_pressed_cell(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    vcx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| {
            if let Some(session) = app.demo_session.as_mut() {
                crate::ui::demos::reaction_fixtures::seed_reaction_options(
                    session,
                    CHAT,
                    MessageId(COUNTS),
                );
            }
            app.open_message_menu(
                crate::ui::menu_states::MessageMenuState {
                    chat_id: CHAT,
                    message_id: MessageId(COUNTS),
                    position: point(px(500.), px(300.)),
                },
                window,
                cx,
            );
        });
    });
    settle(&app, &mut vcx);
    let cell = bounds(&mut vcx, "reaction-strip-1").expect("the cell");
    // Off its middle, as a finger or a pointer lands.
    let near_corner = cell.origin + point(px(4.), px(4.));
    vcx.simulate_click(near_corner, Default::default());
    vcx.run_until_parked();
    let flying = bounds(&mut vcx, "reaction-flight").expect("in the air");
    let off = flying.center() - cell.center();
    assert!(
        f32::from(off.x).abs() < 1. && f32::from(off.y).abs() < 1.,
        "from the cell's middle: {off:?}"
    );
}
