//! The viewer over a chat with two looping stickers: they play through the
//! viewer's fade, hold still once it has faded in, though they show through
//! its backdrop, and play again from the moment it closes. Over the demo;
//! nothing reaches Telegram.

use super::super::navigation::wheel_ui_tests::{add_photo, new_app, open as open_viewer, settle};
use crate::ui::anim_layer::layer_tick_tests::open_stickers;
use crate::ui::app::QuillApp;
use crate::ui::frame_clock::frames_over;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Entity, Hsla, TestAppContext, VisualTestContext, point, px, rgba, size};
use quill::ids::{ChatId, MessageId};
use std::collections::BTreeMap;

const PHOTO: i64 = 900;

fn count(drawn: &BTreeMap<&'static str, u32>, kind: &str) -> u32 {
    drawn.get(kind).copied().unwrap_or(0)
}

/// GPUI's fade runs by the wall clock, which hardly moves here, so it keeps
/// asking for frames.
fn frames_not_from_the_fade(drawn: &BTreeMap<&'static str, u32>) -> u32 {
    count(drawn, "(window frame)").saturating_sub(count(drawn, "(next frame)"))
}

fn clock_runs(app: &Entity<QuillApp>, vcx: &VisualTestContext) -> bool {
    app.read_with(vcx, |app, _| app.frame.clock_running())
}

#[gpui_kit::test]
fn the_chat_behind_the_viewer_holds_still_until_it_closes(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_stickers(cx);
    let vcx = &mut vcx;
    add_photo(&app, vcx, PHOTO);
    let _ = frames_over(vcx, 1);
    let alone = frames_over(vcx, 2);
    assert!(count(&alone, "animation layer") > 10, "it plays: {alone:?}");

    open_viewer(&app, vcx, PHOTO);
    let fade = frames_over(vcx, 1);
    assert!(
        count(&fade, "animation layer") > 0,
        "the chat shows through the fade: {fade:?}"
    );
    let hidden = frames_over(vcx, 2);
    assert_eq!(frames_not_from_the_fade(&hidden), 0, "{hidden:?}");
    assert!(!clock_runs(&app, vcx), "nothing asks for ticks");

    app.update(vcx, |app, cx| app.close_media_viewer(cx));
    let back = frames_over(vcx, 2);
    assert!(count(&back, "animation layer") > 10, "it plays: {back:?}");
}

#[gpui_kit::test]
fn a_chat_left_behind_another_opening_shows_through_its_fade(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_stickers(cx);
    let vcx = &mut vcx;
    add_photo(&app, vcx, PHOTO);
    open_viewer(&app, vcx, PHOTO);
    let _ = frames_over(vcx, 2);
    app.update(vcx, |app, cx| app.close_media_viewer(cx));
    open_viewer(&app, vcx, PHOTO);
    let fade = frames_over(vcx, 1);
    assert!(
        count(&fade, "animation layer") > 0,
        "a new fade shows the chat again: {fade:?}"
    );
    let hidden = frames_over(vcx, 1);
    assert_eq!(frames_not_from_the_fade(&hidden), 0, "{hidden:?}");
}

#[gpui_kit::test]
fn the_window_shows_through_behind_a_photo(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    // The fade runs by the wall clock: take it at its end.
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    add_photo(&app, vcx, PHOTO);
    open_viewer(&app, vcx, PHOTO);
    settle(vcx);
    let fills: Vec<Hsla> = vcx.update(|window, cx| {
        window.render_frame(cx);
        let size = window.viewport_size();
        let scale = window.scale_factor();
        let mut quads = window.painted_quads();
        quads.sort_by_key(|quad| quad.order);
        quads
            .iter()
            .filter(|quad| {
                quad.bounds.size.width.0 >= f32::from(size.width) * scale
                    && quad.bounds.size.height.0 >= f32::from(size.height) * scale
            })
            .filter_map(|quad| quad.background.as_solid())
            .collect()
    });
    assert_eq!(fills.last(), Some(&rgba(0x222222eb).into()), "{fills:?}");
}

/// A chat window's own viewer covers that window the same way.
#[gpui_kit::test]
fn a_chat_window_behind_its_viewer_holds_still(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_stickers(cx);
    let vcx = &mut vcx;
    add_photo(&app, vcx, PHOTO);
    // Over the whole main window, which then draws nothing.
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1100.), px(700.)));
    app.update_in(vcx, |app, window, cx| {
        app.open_chat_window_at(ChatId(11), Some(bounds), window, cx);
    });
    vcx.run_until_parked();
    let _ = frames_over(vcx, 1);
    let playing = frames_over(vcx, 2);
    assert!(count(&playing, "chat window layer") > 10, "{playing:?}");

    app.update(vcx, |app, cx| {
        app.in_window_scope(Some(ChatId(11)), cx, |app, cx| {
            app.open_media_viewer(ChatId(11), MessageId(PHOTO), cx);
        });
    });
    vcx.run_until_parked();
    // Past the fade, and past the one-off redraws after it (the viewer's
    // controls hiding, notes going away).
    let _ = frames_over(vcx, 20);
    let hidden = frames_over(vcx, 2);
    assert_eq!(count(&hidden, "chat window layer"), 0, "{hidden:?}");

    app.update(vcx, |app, cx| {
        app.in_window_scope(Some(ChatId(11)), cx, |app, cx| app.close_media_viewer(cx));
    });
    vcx.run_until_parked();
    let back = frames_over(vcx, 2);
    assert!(count(&back, "chat window layer") > 10, "{back:?}");
}
