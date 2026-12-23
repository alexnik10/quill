//! UI tests of the effect around an added reaction, on the same demo.

use super::reaction_chip_art::around_head;
use super::reaction_chip_tests::{
    add_thumb, bounds, layer_draws_at_rest, only, open, open_with, play_for, settle,
};
use crate::ui::app::QuillApp;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px};
use quill::ids::{ChatId, MessageId};
use std::time::Duration;

const CHAT: ChatId = ChatId(11);
const COUNTS: i64 = 9_603;
const CUSTOM: i64 = 9_602;
const AROUND_FILE: i32 = 7_605;

fn played(app: &Entity<QuillApp>, vcx: &VisualTestContext) -> Option<(Duration, Duration)> {
    app.read_with(vcx, |app, _| {
        app.players
            .stickers
            .head_progress(around_head(CHAT, MessageId(COUNTS), "👍", 1), AROUND_FILE)
    })
}

#[gpui_kit::test]
fn an_added_reaction_bursts_around_its_chip_once(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    assert!(bounds(&mut vcx, "reaction-art-9603-0-around").is_none());
    add_thumb(&app, &mut vcx);
    let around = bounds(&mut vcx, "reaction-art-9603-0-around").expect("the effect");
    let chip = bounds(&mut vcx, "reaction-chip-9603-0").expect("the chip");
    assert_eq!(around.size.width, px(64.));
    assert_eq!(around.center().y, chip.center().y);
    assert!(played(&app, &vcx).is_some_and(|(at, total)| at < total));
    play_for(&app, &mut vcx, Duration::from_millis(1500));
    assert!(played(&app, &vcx).is_some_and(|(at, total)| at >= total));
    assert!(
        bounds(&mut vcx, "reaction-art-9603-0-around").is_none(),
        "gone once played"
    );
}

/// Move the executor's clock, which a `ticking` demo plays on, a frame at a
/// time: a head advances from paint to paint, and the player is let finish
/// its drawing at each.
fn ticking_for(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, by: Duration) {
    vcx.update(|window, _| window.activate_window());
    for _ in 0..by.as_millis() / 50 {
        vcx.executor().advance_clock(Duration::from_millis(50));
        app.update(vcx, |_, cx| cx.notify());
        settle(app, vcx);
    }
}

#[gpui_kit::test]
fn the_effect_over_leaves_nothing_ticking(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[COUNTS]);
    add_thumb(&app, &mut vcx);
    ticking_for(&app, &mut vcx, Duration::from_secs(3));
    assert_eq!(layer_draws_at_rest(&app, &mut vcx), 0);
}

#[gpui_kit::test]
fn with_effects_off_no_burst(cx: &mut TestAppContext) {
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = open(cx);
    quill::power_saving::set(quill::power_saving::Flag::ChatEffects.bit());
    add_thumb(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-9603-0").is_some());
    assert!(bounds(&mut vcx, "reaction-art-9603-0-around").is_none());
}

/// The `updateFile` of the effect's file: there, or not yet.
fn effect_file(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, there: bool) {
    app.update(vcx, |app, cx| {
        let path = crate::ui::demo::demo_media_allowlist().join("demo-star-burst.tgs");
        let path = if there {
            path.to_string_lossy().into_owned()
        } else {
            String::new()
        };
        let json = format!(
            r#"{{"@type":"updateFile","file":{}}}"#,
            crate::ui::demo::demo_file_json(AROUND_FILE, &path, there)
        );
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let update = quill::telegram::client::copy_and_parse(&json, &app.demo_ui.seq, &sink)
            .expect("parses");
        app.demo_session.as_mut().expect("demo").apply(update);
        if there {
            app.players.stickers.set_fixture(
                AROUND_FILE,
                std::sync::Arc::new(|edge| quill::sticker_playback::player::DecodedFrames {
                    frames: vec![vec![9; (edge as usize).pow(2) * 4]; 30],
                    fps: 30.0,
                }),
            );
        } else {
            app.players.stickers.remove_fixture(AROUND_FILE);
        }
        cx.notify();
    });
}

/// Add 👍 without the effect's file and let the center animation end.
fn added_without_the_effect(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[COUNTS]);
    effect_file(&app, &mut vcx, false);
    add_thumb(&app, &mut vcx);
    ticking_for(&app, &mut vcx, Duration::from_secs(3));
    app.update(&mut vcx, |_, cx| cx.notify());
    settle(&app, &mut vcx);
    (app, vcx)
}

#[gpui_kit::test]
fn without_the_effects_file_the_add_still_ends(cx: &mut TestAppContext) {
    let (app, mut vcx) = added_without_the_effect(cx);
    assert!(
        bounds(&mut vcx, "reaction-art-9603-0-still").is_some(),
        "back to its picture"
    );
    assert_eq!(layer_draws_at_rest(&app, &mut vcx), 0);
}

#[gpui_kit::test]
fn an_effect_that_arrives_late_does_not_burst(cx: &mut TestAppContext) {
    let (app, mut vcx) = added_without_the_effect(cx);
    effect_file(&app, &mut vcx, true);
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-9603-0-around").is_none());
    assert_eq!(played(&app, &vcx), None, "never started");
    assert!(bounds(&mut vcx, "reaction-art-9603-0-still").is_some());
}

/// Long after: a row is built now and then, as a chat left open would be.
fn rebuilt_for(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, minutes: u64) {
    for _ in 0..minutes {
        app.read_with(vcx, |app, _| {
            app.players.stickers.skip(Duration::from_secs(60));
        });
        vcx.executor().advance_clock(Duration::from_secs(60));
        vcx.run_until_parked();
        app.update(vcx, |_, cx| cx.notify());
        settle(app, vcx);
    }
}

#[gpui_kit::test]
fn an_old_add_never_plays_its_effect_again(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    add_thumb(&app, &mut vcx);
    play_for(&app, &mut vcx, Duration::from_millis(1500));
    rebuilt_for(&app, &mut vcx, 12);
    assert!(bounds(&mut vcx, "reaction-art-9603-0-around").is_none());
    for file in [7_601, AROUND_FILE] {
        let open = app.read_with(&vcx, |app, _| app.players.stickers.clips_of(file));
        assert_eq!(open, 0, "no clip of {file} opened again");
    }
}

#[gpui_kit::test]
fn effects_turned_on_after_an_add_play_nothing(cx: &mut TestAppContext) {
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = open(cx);
    quill::power_saving::set(quill::power_saving::Flag::ChatEffects.bit());
    add_thumb(&app, &mut vcx);
    quill::power_saving::set(0);
    app.update(&mut vcx, |_, cx| cx.notify());
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-9603-0-around").is_none());
}

#[gpui_kit::test]
fn the_last_frame_goes_with_nothing_else_redrawing(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[COUNTS]);
    // Active from the start: the ticks are asked for as the chip is drawn.
    vcx.update(|window, _| window.activate_window());
    add_thumb(&app, &mut vcx);
    let showing = || super::reaction_chip_art::EFFECT_SHOWING.get();
    assert!(showing(), "playing");
    // Only the frame clock's ticks from here.
    let _ = crate::ui::frame_clock::frames_over(&mut vcx, 3);
    assert!(!showing(), "the last frame is still on screen");
}

/// Play the one-second clips to 900ms, painting on the way: a head advances
/// only between paints less than 200ms apart.
fn to_just_before_the_end(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    for _ in 0..6 {
        app.read_with(vcx, |app, _| {
            app.players.stickers.skip(Duration::from_millis(150));
        });
        app.update(vcx, |_, cx| cx.notify());
        settle(app, vcx);
    }
    // 2ms short of the length, which the head already counts as the end.
    app.read_with(vcx, |app, _| {
        app.players.stickers.skip(Duration::from_millis(98));
    });
}

#[gpui_kit::test]
fn an_effect_ending_just_short_of_its_length_leaves_no_frame(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    only(&app, &mut vcx, &[COUNTS]);
    vcx.update(|window, _| window.activate_window());
    add_thumb(&app, &mut vcx);
    to_just_before_the_end(&app, &mut vcx);
    // Only the frame clock from here.
    let _ = crate::ui::frame_clock::frames_over(&mut vcx, 2);
    let shown = app.read_with(&vcx, |app, _| {
        app.players
            .stickers
            .head_shown(around_head(CHAT, MessageId(COUNTS), "👍", 1), AROUND_FILE)
    });
    assert_eq!(shown, Some(29), "its last frame was still shown");
    assert!(
        !super::reaction_chip_art::EFFECT_SHOWING.get(),
        "and then left"
    );
}

#[gpui_kit::test]
fn a_play_ending_just_short_of_its_length_is_over(cx: &mut TestAppContext) {
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = open(cx);
    quill::power_saving::set(quill::power_saving::Flag::ChatEffects.bit());
    only(&app, &mut vcx, &[COUNTS]);
    vcx.update(|window, _| window.activate_window());
    add_thumb(&app, &mut vcx);
    to_just_before_the_end(&app, &mut vcx);
    let _ = crate::ui::frame_clock::frames_over(&mut vcx, 1);
    app.update(&mut vcx, |_, cx| cx.notify());
    settle(&app, &mut vcx);
    assert!(
        bounds(&mut vcx, "reaction-art-9603-0-still").is_some(),
        "back to its picture, well before the ten seconds"
    );
}

#[gpui_kit::test]
fn an_effect_that_cannot_reopen_stops_asking_for_draws(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[COUNTS]);
    vcx.update(|window, _| window.activate_window());
    add_thumb(&app, &mut vcx);
    app.read_with(&vcx, |app, _| {
        // Closed with a frame on screen, and no file to open it from again.
        app.players.stickers.close_file(AROUND_FILE);
        app.players.stickers.set_fixture(
            AROUND_FILE,
            std::sync::Arc::new(|_| quill::sticker_playback::player::DecodedFrames {
                frames: Vec::new(),
                fps: 30.0,
            }),
        );
    });
    // Only the frame clock from here, past the longest a play lasts.
    let _ = crate::ui::frame_clock::frames_over(&mut vcx, 12);
    let after = crate::ui::frame_clock::frames_over(&mut vcx, 1);
    assert_eq!(after.get("animation layer"), None, "{after:?}");
}

#[gpui_kit::test]
fn a_finished_effect_is_not_opened_again(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    // The custom emoji loops, so the layer goes on drawing.
    only(&app, &mut vcx, &[CUSTOM, COUNTS]);
    vcx.update(|window, _| window.activate_window());
    add_thumb(&app, &mut vcx);
    let _ = crate::ui::frame_clock::frames_over(&mut vcx, 3);
    assert!(!super::reaction_chip_art::EFFECT_SHOWING.get(), "over");
    app.read_with(&vcx, |app, _| app.players.stickers.close_file(AROUND_FILE));
    let drawn = crate::ui::frame_clock::frames_over(&mut vcx, 1);
    assert!(drawn.contains_key("animation layer"), "{drawn:?}");
    let open = app.read_with(&vcx, |app, _| app.players.stickers.clips_of(AROUND_FILE));
    assert_eq!(open, 0);
}

#[gpui_kit::test]
fn the_effect_goes_when_quill_loses_focus(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[COUNTS]);
    vcx.update(|window, _| window.activate_window());
    add_thumb(&app, &mut vcx);
    let showing = || super::reaction_chip_art::EFFECT_SHOWING.get();
    assert!(showing(), "playing");
    vcx.deactivate_window();
    let _ = crate::ui::frame_clock::frames_over(&mut vcx, 1);
    assert!(!showing(), "stopped on screen");
}
