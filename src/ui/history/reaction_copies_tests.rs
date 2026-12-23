//! UI tests of an added custom emoji reaction: its effect and small copies.

use super::reaction_chip_tests::{bounds, only, open_with, settle};
use super::reaction_copies_paint::COPIES_DRAWN;
use crate::ui::app::QuillApp;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use quill::ids::{ChatId, MessageId};
use quill::state::ReactionChoice;

const CHAT: ChatId = ChatId(11);
const CUSTOM: i64 = 9_602;
const EMOJI: i64 = 8_901;

pub(super) fn open_custom(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[CUSTOM]);
    vcx.update(|window, _| window.activate_window());
    settle(&app, &mut vcx);
    (app, vcx)
}

pub(super) fn add(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        session.stickers.reaction_art.added(
            CHAT,
            MessageId(CUSTOM),
            ReactionChoice::CustomEmoji(EMOJI),
        );
        cx.notify();
    });
    settle(app, vcx);
}

/// `ms` of the frame clock.
pub(super) fn run(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, ms: u64) {
    for _ in 0..ms / 50 {
        app.read_with(vcx, |app, _| app.players.stickers.settle());
        vcx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        vcx.run_until_parked();
        vcx.update(|window, cx| window.simulate_next_frame(cx));
        vcx.run_until_parked();
    }
}

fn rebuild(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |_, cx| cx.notify());
    settle(app, vcx);
}

#[gpui_kit::test]
fn an_added_custom_reaction_bursts_and_throws_copies(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_custom(cx);
    add(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-9602-0-around").is_some());
    let area = bounds(&mut vcx, "reaction-art-9602-0-copies").expect("copies");
    let chip = bounds(&mut vcx, "reaction-art-9602-0").expect("the emoji");
    assert_eq!(area.center(), chip.center());
    assert!(area.size.width >= gpui_kit::px(2. * 48.), "all they reach");
    run(&app, &mut vcx, 400);
    assert!(COPIES_DRAWN.get() > 0, "in the air");
    // The longest lasts 1.4s.
    run(&app, &mut vcx, 1200);
    assert_eq!(COPIES_DRAWN.get(), 0, "all gone");
    rebuild(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-9602-0-around").is_none());
    assert!(bounds(&mut vcx, "reaction-art-9602-0-copies").is_none());
    assert!(
        bounds(&mut vcx, "reaction-art-9602-0").is_some(),
        "the emoji stays"
    );
}

#[gpui_kit::test]
fn with_effects_off_no_copies(cx: &mut TestAppContext) {
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = open_custom(cx);
    quill::power_saving::set(quill::power_saving::Flag::ChatEffects.bit());
    add(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-9602-0").is_some());
    assert!(bounds(&mut vcx, "reaction-art-9602-0-around").is_none());
    assert!(bounds(&mut vcx, "reaction-art-9602-0-copies").is_none());
}

#[gpui_kit::test]
fn under_reduced_motion_no_copies(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_custom(cx);
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    add(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-art-9602-0-around").is_none());
    assert!(bounds(&mut vcx, "reaction-art-9602-0-copies").is_none());
}

#[gpui_kit::test]
fn the_copies_go_when_quill_loses_focus(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_custom(cx);
    add(&app, &mut vcx);
    run(&app, &mut vcx, 400);
    assert!(COPIES_DRAWN.get() > 0, "in the air");
    vcx.deactivate_window();
    run(&app, &mut vcx, 200);
    assert_eq!(COPIES_DRAWN.get(), 0, "stopped in mid-air");
}

#[gpui_kit::test]
fn the_copies_fly_on_while_another_quill_window_has_focus(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_custom(cx);
    let main = vcx.update(|window, _| window.window_handle());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_chat_in_new_window(ChatId(12), window, cx)
        });
    });
    vcx.run_until_parked();
    let other = vcx
        .windows()
        .into_iter()
        .find(|window| window.window_id() != main.window_id())
        .expect("the chat window");
    vcx.update(|window, _| window.activate_window());
    settle(&app, &mut vcx);
    add(&app, &mut vcx);
    run(&app, &mut vcx, 200);
    VisualTestContext::from_window(other, &vcx).update(|window, _| window.activate_window());
    run(&app, &mut vcx, 200);
    assert!(COPIES_DRAWN.get() > 0, "still flying");
}

#[gpui_kit::test]
fn a_custom_reactions_effect_goes_when_quill_loses_focus(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_custom(cx);
    add(&app, &mut vcx);
    let showing = || super::reaction_chip_art::EFFECT_SHOWING.get();
    run(&app, &mut vcx, 100);
    assert!(showing(), "playing");
    vcx.deactivate_window();
    run(&app, &mut vcx, 200);
    assert!(!showing(), "stopped on screen");
}
