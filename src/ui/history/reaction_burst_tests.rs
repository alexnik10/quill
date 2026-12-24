//! A burst draws past its bubble, cut only at the message list, and a new
//! chip is never an empty pill. On the reaction chips demo.

use super::reaction_chip_tests::{add_thumb, bounds, open, play_for, settle};
use crate::ui::app::QuillApp;
use gpui_kit::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, point, px};
use quill::ids::{ChatId, ChatMessage, MessageId};
use quill::state::ReactionChoice;
use std::time::Duration;

const CHAT: ChatId = ChatId(11);
const COUNTS: MessageId = MessageId(9_603);
/// `AROUND_SIDE`: the effect's box.
const AROUND: f32 = 64.;

/// Each sprite `side` wide in the last frame: its bounds and the mask it
/// was painted under, in points.
fn sprites(vcx: &mut VisualTestContext, side: f32) -> Vec<(Bounds<Pixels>, Bounds<Pixels>)> {
    vcx.update(|window, _| {
        let scale = window.scale_factor();
        let points = |b: Bounds<gpui_kit::ScaledPixels>| {
            Bounds::new(
                point(px(b.origin.x.0 / scale), px(b.origin.y.0 / scale)),
                gpui_kit::size(px(b.size.width.0 / scale), px(b.size.height.0 / scale)),
            )
        };
        window
            .rendered_scene()
            .polychrome_sprites
            .iter()
            .filter(|sprite| (sprite.bounds.size.width.0 - side * scale).abs() < 0.5)
            .map(|sprite| (points(sprite.bounds), points(sprite.content_mask.bounds)))
            .collect()
    })
}

fn list(app: &Entity<QuillApp>, vcx: &VisualTestContext) -> Bounds<Pixels> {
    app.read_with(vcx, |app, _| {
        app.history.viewport.get().expect("painted").full
    })
}

#[gpui_kit::test]
fn a_burst_passes_its_bubble_and_stops_at_the_list(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|window, _| window.activate_window());
    settle(&app, &mut vcx);
    add_thumb(&app, &mut vcx);
    settle(&app, &mut vcx);
    play_for(&app, &mut vcx, Duration::from_millis(200));
    let bubble = crate::ui::vanish::painted(ChatMessage::new(CHAT, COUNTS))
        .and_then(|(_, bubble)| bubble)
        .expect("the bubble");
    let list = list(&app, &vcx);
    let drawn = sprites(&mut vcx, AROUND);
    let (effect, mask) = *drawn.first().expect("the effect is painted");
    // The chip is at the bubble's lower left: what flies down and left
    // leaves the bubble.
    let shows = effect.intersect(&mask);
    assert!(
        shows.left() < bubble.left() || shows.bottom() > bubble.bottom(),
        "cut at the bubble: {shows:?} in {bubble:?}"
    );
    assert_eq!(shows, effect.intersect(&list), "whole, up to the list");
    assert_eq!(mask, list, "and cut there");
}

/// While the picked emoji flies: what the chip itself paints.
fn pick(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, emoji: &str) {
    app.update(vcx, |app, cx| {
        app.pick_reaction(
            CHAT,
            COUNTS,
            ReactionChoice::Emoji(emoji.into()),
            point(px(700.), px(300.)),
            cx,
        );
    });
    settle(app, vcx);
    assert!(bounds(vcx, "reaction-flight").is_some(), "in the air");
}

#[gpui_kit::test]
fn a_reaction_others_gave_keeps_its_emoji_while_yours_flies(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|window, _| window.activate_window());
    settle(&app, &mut vcx);
    pick(&app, &mut vcx, "👍");
    // The chip the emoji flies to, wherever the order put it.
    let chip = [
        "reaction-art-9603-0-still-awaiting",
        "reaction-art-9603-1-still-awaiting",
        "reaction-art-9603-2-still-awaiting",
        "reaction-art-9603-3-still-awaiting",
    ]
    .into_iter()
    .find_map(|name| bounds(&mut vcx, name))
    .expect("a chip awaits it");
    let inside = sprites(&mut vcx, 32.)
        .into_iter()
        .filter(|(sprite, _)| sprite.center() == chip.center())
        .count();
    assert_eq!(inside, 1, "its emoji");
}

#[gpui_kit::test]
fn a_new_reaction_shows_no_empty_pill_while_it_flies(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|window, _| window.activate_window());
    settle(&app, &mut vcx);
    pick(&app, &mut vcx, "✍");
    // The pills of this message: 22px quads inside its bubble.
    let chips = |vcx: &mut VisualTestContext| {
        let bubble = crate::ui::vanish::painted(ChatMessage::new(CHAT, COUNTS))
            .and_then(|(_, bubble)| bubble)
            .expect("the bubble");
        vcx.update(|window, _| {
            let scale = window.scale_factor();
            let mut pills: Vec<i64> = window
                .rendered_scene()
                .quads
                .iter()
                .filter(|quad| (quad.bounds.size.height.0 - 22. * scale).abs() < 0.5)
                .filter(|quad| {
                    bubble.contains(&point(
                        px(quad.bounds.origin.x.0 / scale + 1.),
                        px(quad.bounds.origin.y.0 / scale + 1.),
                    ))
                })
                .map(|quad| quad.bounds.origin.x.0 as i64)
                .collect();
            pills.sort_unstable();
            pills.dedup();
            pills.len()
        })
    };
    let flying = chips(&mut vcx);
    play_for(&app, &mut vcx, Duration::from_millis(200));
    vcx.executor().advance_clock(Duration::from_millis(400));
    play_for(&app, &mut vcx, Duration::from_millis(100));
    assert!(bounds(&mut vcx, "reaction-flight").is_none(), "landed");
    assert_eq!(chips(&mut vcx), flying + 1, "the pill appears as it lands");
}
