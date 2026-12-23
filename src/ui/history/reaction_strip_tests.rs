//! UI tests of the message menu's reaction strip, on the reaction chips
//! demo: its animations, the growth under the pointer, and the keys.

use super::reaction_chip_tests::{bounds, frames, only, open, open_with, play_for, settle};
use crate::ui::app::QuillApp;
use crate::ui::menu_states::MessageMenuState;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use quill::ids::{ChatId, MessageId};
use quill::state::ReactionChoice;
use quill::sticker_playback::player::DecodedFrames;
use std::sync::Arc;
use std::time::Duration;

const CHAT: ChatId = ChatId(11);
const COUNTS: MessageId = MessageId(9_603);
/// The files of the demo's `appear_animation` and `select_animation`.
const APPEAR_FILE: i32 = 7_606;

/// Press `key` and let go: a keyboard click completes on key up.
fn press(vcx: &mut VisualTestContext, key: &str) {
    vcx.simulate_keystrokes(key);
    vcx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse_with_os(key, crate::ui::host_os::HOST_OS)
            .expect("a known key"),
    });
    vcx.run_until_parked();
}

fn open_menu(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    show_menu(app, vcx, None);
    settle(app, vcx);
}

/// Open the menu in `window` without waiting for any clip.
fn show_menu(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, window_chat: Option<ChatId>) {
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_scope(window_chat, cx, |app, cx| {
                if let Some(session) = app.demo_session.as_mut() {
                    crate::ui::demos::reaction_fixtures::seed_reaction_options(
                        session, CHAT, COUNTS,
                    );
                }
                app.open_message_menu(
                    MessageMenuState {
                        chat_id: CHAT,
                        message_id: COUNTS,
                        position: point(px(500.), px(300.)),
                    },
                    window,
                    cx,
                );
            });
        });
    });
    frames(vcx);
}

/// The strip's focused target in `window_chat`'s menu.
fn focused(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    window_chat: Option<ChatId>,
) -> Option<usize> {
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_scope(window_chat, cx, |app, _| {
                app.message_ui
                    .menu
                    .open()
                    .and_then(|open| open.strip.focused_target(window))
            })
            .flatten()
        })
    })
}

/// The chat in a window of its own.
pub(super) fn open_chat_window(
    app: &Entity<QuillApp>,
    main: &mut VisualTestContext,
) -> VisualTestContext {
    // The tall messages under the chips would push them off the small window.
    only(app, main, &[COUNTS.0]);
    let main_window = main.update(|window, _| window.window_handle());
    // The demo has no server to load the chat from again.
    let history = app.update(main, |app, _| {
        let session = app.demo_session.as_mut().expect("demo");
        session.histories.remove(&CHAT.0)
    });
    main.update(|window, cx| {
        app.update(cx, |app, cx| app.open_chat_in_new_window(CHAT, window, cx));
    });
    main.run_until_parked();
    app.update(main, |app, cx| {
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
    let mut vcx = VisualTestContext::from_window(chat_window, main);
    settle(app, &mut vcx);
    vcx
}

/// Give `file` a clip that does not decode until the returned sender drops.
pub(super) fn hold_back(
    app: &Entity<QuillApp>,
    vcx: &VisualTestContext,
    file: i32,
) -> std::sync::mpsc::Sender<()> {
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = std::sync::Mutex::new(held);
    app.read_with(vcx, |app, _| {
        app.players.stickers.set_fixture(
            file,
            Arc::new(move |edge| {
                if let Ok(held) = held.lock() {
                    let _ = held.recv();
                }
                DecodedFrames {
                    frames: (0..30u8)
                        .map(|i| vec![i; (edge as usize).pow(2) * 4])
                        .collect(),
                    fps: 30.0,
                }
            }),
        );
    });
    release
}

/// Move both clocks: the clips' and the one growth runs on.
fn advance(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, ms: u64) {
    vcx.executor().advance_clock(Duration::from_millis(ms));
    play_for(app, vcx, Duration::from_millis(ms));
}

fn width(vcx: &mut VisualTestContext, name: &'static str) -> f32 {
    f32::from(bounds(vcx, name).expect(name).size.width)
}

fn hover(vcx: &mut VisualTestContext, name: &'static str) {
    let at = bounds(vcx, name).expect(name).center();
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    frames(vcx);
}

fn chosen(app: &Entity<QuillApp>, vcx: &VisualTestContext, emoji: &str) -> bool {
    app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.loaded_message(CHAT, COUNTS))
            .is_some_and(|m| m.chosen_reaction(&ReactionChoice::Emoji(emoji.into())))
    })
}

#[gpui_kit::test]
fn the_strips_emoji_appear_once_and_rest(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    open_menu(&app, &mut vcx);
    // The first cell shows its picture at once; the others appear.
    assert!(bounds(&mut vcx, "reaction-art-0-still").is_some());
    assert!(bounds(&mut vcx, "reaction-art-1-appear").is_some());
    advance(&app, &mut vcx, 1_500);
    assert!(bounds(&mut vcx, "reaction-art-1-appear").is_none());
    assert!(bounds(&mut vcx, "reaction-art-1-still").is_some());
    advance(&app, &mut vcx, 1_500);
    assert!(bounds(&mut vcx, "reaction-art-1-appear").is_none(), "once");
}

#[gpui_kit::test]
fn the_cell_under_the_pointer_grows_and_plays(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    open_menu(&app, &mut vcx);
    advance(&app, &mut vcx, 1_500);
    hover(&mut vcx, "reaction-strip-1");
    advance(&app, &mut vcx, 100);
    let midway = width(&mut vcx, "reaction-art-1-select");
    assert!(midway > 26.5 && midway < 32., "{midway}");
    advance(&app, &mut vcx, 150);
    assert!((width(&mut vcx, "reaction-art-1-select") - 26. * 1.24).abs() < 0.6);
    assert!((width(&mut vcx, "reaction-art-0-still") - 26.).abs() < 0.6);
    // Once: it rests while the pointer stays.
    advance(&app, &mut vcx, 1_500);
    assert!(bounds(&mut vcx, "reaction-art-1-select").is_none());
    assert!((width(&mut vcx, "reaction-art-1-still") - 26. * 1.24).abs() < 0.6);
    hover(&mut vcx, "reaction-strip-2");
    advance(&app, &mut vcx, 300);
    assert!((width(&mut vcx, "reaction-art-1-still") - 26.).abs() < 0.6);
}

#[gpui_kit::test]
fn a_resting_strip_asks_for_no_frames(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    open_menu(&app, &mut vcx);
    let tick = |vcx: &mut VisualTestContext| {
        vcx.executor().advance_clock(Duration::from_millis(50));
        vcx.run_until_parked();
        vcx.update(|window, cx| window.simulate_next_frame(cx));
        vcx.run_until_parked();
    };
    for _ in 0..40 {
        tick(&mut vcx);
        app.read_with(&vcx, |app, _| app.players.stickers.settle());
    }
    let _ = crate::ui::frame_clock::take_slice_renders();
    for _ in 0..10 {
        tick(&mut vcx);
    }
    let drawn = crate::ui::frame_clock::take_slice_renders();
    assert_eq!(drawn.get("app").copied().unwrap_or(0), 0, "{drawn:?}");
}

#[gpui_kit::test]
fn under_reduced_motion_the_strip_neither_moves_nor_grows(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    open_menu(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-1-still").is_some());
    hover(&mut vcx, "reaction-strip-1");
    advance(&app, &mut vcx, 300);
    assert!(bounds(&mut vcx, "reaction-art-1-select").is_none());
    assert!((width(&mut vcx, "reaction-art-1-still") - 26.).abs() < 0.6);
}

#[gpui_kit::test]
fn a_window_out_of_focus_leaves_nothing_in_mid_air(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    open_menu(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-1-appear").is_some());
    vcx.deactivate_window();
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-1-appear").is_none());
    assert!(bounds(&mut vcx, "reaction-art-1-still").is_some());
}

#[gpui_kit::test]
fn the_keys_reach_the_strip_and_pick(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    open_menu(&app, &mut vcx);
    advance(&app, &mut vcx, 1_500);
    assert!(!chosen(&app, &vcx, "👍"));
    // Up, from no row, enters the strip; Right moves along it.
    vcx.simulate_keystrokes("up right");
    settle(&app, &mut vcx);
    advance(&app, &mut vcx, 300);
    assert!(width(&mut vcx, "reaction-art-1-select") > 31., "selected");
    press(&mut vcx, "enter");
    settle(&app, &mut vcx);
    assert!(chosen(&app, &vcx, "👍"));
    assert!(
        bounds(&mut vcx, "reaction-flight").is_some(),
        "and it flies"
    );
    assert!(
        bounds(&mut vcx, "reaction-strip-1").is_none(),
        "menu closed"
    );
}

fn leave_and_open_the_grid(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    window_chat: Option<ChatId>,
) {
    vcx.simulate_keystrokes("up end");
    frames(vcx);
    assert_eq!(focused(app, vcx, window_chat), Some(7), "the chevron");
    vcx.simulate_keystrokes("down");
    frames(vcx);
    assert_eq!(focused(app, vcx, window_chat), None, "a menu row has it");
    vcx.simulate_keystrokes("up end");
    press(vcx, "enter");
    settle(app, vcx);
    assert!(bounds(vcx, "reaction-grid-0").is_some());
    assert_eq!(
        focused(app, vcx, window_chat),
        Some(0),
        "the grid's first cell"
    );
    vcx.simulate_keystrokes("down");
    frames(vcx);
    // The row under the single "recently used" cell.
    assert_eq!(focused(app, vcx, window_chat), Some(1));
}

#[gpui_kit::test]
fn down_leaves_the_strip_for_the_menu_and_the_keys_open_the_grid(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    open_menu(&app, &mut vcx);
    leave_and_open_the_grid(&app, &mut vcx, None);
}

#[gpui_kit::test]
fn the_keys_open_the_grid_in_a_chat_window_too(cx: &mut TestAppContext) {
    let (app, mut main) = open(cx);
    let mut vcx = open_chat_window(&app, &mut main);
    show_menu(&app, &mut vcx, Some(CHAT));
    settle(&app, &mut vcx);
    leave_and_open_the_grid(&app, &mut vcx, Some(CHAT));
}

#[gpui_kit::test]
fn a_cell_is_empty_while_its_appear_clip_opens(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let release = hold_back(&app, &vcx, APPEAR_FILE);
    show_menu(&app, &mut vcx, None);
    assert!(bounds(&mut vcx, "reaction-art-1-opening").is_some());
    assert!(bounds(&mut vcx, "reaction-art-1-glyph").is_none());
    assert!(bounds(&mut vcx, "reaction-art-1-still").is_none());
    drop(release);
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-1-appear").is_some());
}

#[gpui_kit::test]
fn a_cell_whose_appear_clip_fails_rests_and_still_plays(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    app.read_with(&vcx, |app, _| {
        app.players.stickers.set_fixture(
            APPEAR_FILE,
            Arc::new(|_| DecodedFrames {
                frames: Vec::new(),
                fps: 30.0,
            }),
        );
    });
    open_menu(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-1-still").is_some());
    hover(&mut vcx, "reaction-strip-1");
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-1-select").is_some());
}

#[gpui_kit::test]
fn the_keys_reaching_the_pointers_cell_leave_it_grown(cx: &mut TestAppContext) {
    let first = |vcx: &mut VisualTestContext| {
        let art = bounds(vcx, "reaction-art-0-still")
            .or_else(|| bounds(vcx, "reaction-art-0-select"))
            .expect("the first cell's art");
        f32::from(art.size.width)
    };
    let (app, mut vcx) = open(cx);
    open_menu(&app, &mut vcx);
    advance(&app, &mut vcx, 1_500);
    hover(&mut vcx, "reaction-strip-0");
    advance(&app, &mut vcx, 1_500);
    assert!(first(&mut vcx) > 31., "grown under the pointer");
    // Up focuses the cell the pointer is on; after a key GPUI reports the
    // pointer gone.
    vcx.simulate_keystrokes("up");
    settle(&app, &mut vcx);
    assert!(
        bounds(&mut vcx, "reaction-art-0-select").is_none(),
        "never left, so it does not play again"
    );
    advance(&app, &mut vcx, 300);
    assert_eq!(focused(&app, &mut vcx, None), Some(0));
    assert!(first(&mut vcx) > 31., "stays grown");
    // The keys had it first, then the pointer: a key that leaves the focus
    // where it is leaves the cell grown too.
    hover(&mut vcx, "reaction-strip-0");
    vcx.simulate_keystrokes("left");
    settle(&app, &mut vcx);
    advance(&app, &mut vcx, 300);
    assert!(first(&mut vcx) > 31., "still focused");
}

#[gpui_kit::test]
fn a_click_in_the_strip_still_picks(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    open_menu(&app, &mut vcx);
    vcx.update(|window, cx| window.click("reaction-strip-1", cx));
    settle(&app, &mut vcx);
    assert!(chosen(&app, &vcx, "👍"));
}
