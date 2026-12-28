//! Reactions on a clip (`message.media.reactions: on_picture`): the animation
//! layer draws a playing clip over the row, so it draws the reactions again
//! above it, and the row keeps its own for clicks, focus and hover.

use super::inline::{TILE, new_app, ready_script, settle};
use super::queue_backend;
use crate::ui::app::QuillApp;
use crate::ui::appearance::test_window::{Named, follow};
use crate::ui::frame_clock::take_slice_renders;
use gpui_kit::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, px};

const REACTIONS: &str = r#"{"@type":"updateMessageInteractionInfo","chat_id":11,"message_id":204,"interaction_info":{"@type":"messageInteractionInfo","view_count":0,"forward_count":0,"reactions":{"@type":"messageReactions","reactions":[{"@type":"messageReaction","type":{"@type":"reactionTypeEmoji","emoji":"👍"},"total_count":3,"is_chosen":false,"recent_sender_ids":[]},{"@type":"messageReaction","type":{"@type":"reactionTypeEmoji","emoji":"🔥"},"total_count":12,"is_chosen":true,"recent_sender_ids":[]}],"are_tags":false,"can_get_added_reactions":false}}}"#;

fn react(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let session = app.demo_session.as_mut().expect("a session");
        let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
        let update = quill::telegram::client::copy_and_parse(REACTIONS, &seq, &sink);
        session.apply(update.expect("the update is read"));
        app.notify_conversation(cx);
    });
    settle(vcx);
}

fn named(vcx: &mut VisualTestContext, name: &'static str) -> Option<Bounds<Pixels>> {
    vcx.debug_bounds(name)
}

/// Where the fill of a reaction at `chip` stands among all that is painted
/// (the topmost one), and the topmost picture under it.
fn heights(vcx: &mut VisualTestContext, chip: Bounds<Pixels>) -> (u32, u32) {
    vcx.update(|window, _| {
        let scale = window.scale_factor();
        let at = chip.scale(scale);
        let scene = window.rendered_scene();
        let same = |a: Bounds<gpui_kit::ScaledPixels>| {
            (a.origin.x - at.origin.x).as_f32().abs() < 1.5
                && (a.size.width - at.size.width).as_f32().abs() < 1.5
                && (a.origin.y - at.origin.y).as_f32().abs() < 1.5
        };
        let fills = scene.quads.iter().filter(|quad| same(quad.bounds));
        let wide = |a: Bounds<gpui_kit::ScaledPixels>| {
            a.contains(&at.center()) && a.size.width > at.size.width * 1.5
        };
        let pictures = scene
            .polychrome_sprites
            .iter()
            .filter(|sprite| wide(sprite.bounds))
            .map(|sprite| sprite.order);
        let videos = scene
            .surfaces
            .iter()
            .filter(|surface| wide(surface.bounds))
            .map(|surface| surface.order);
        (
            fills.map(|quad| quad.order).max().unwrap_or(0),
            pictures.chain(videos).max().unwrap_or(0),
        )
    })
}

#[gpui_kit::test]
fn reactions_stay_above_a_playing_clip(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-style-prefs-chips-on-clip");
    for _ in 0..12 {
        queue_backend(&ready_script());
    }
    let file = Named::new("chips-on-clip");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    react(&app, vcx);
    vcx.update(|window, _| window.activate_window());
    for base in ["classic", "floating"] {
        file.write(&format!(
            "base: {base}; message.media.reactions: on_picture;"
        ));
        follow(&app, vcx, &file);
        settle(vcx);
        let player = app.read_with(vcx, |app, _| app.players.inline_videos.player(TILE));
        assert!(
            player.is_some_and(|player| player.state().animates()),
            "it plays, {base}"
        );
        for (chip, copy) in [
            ("reaction-chip-204-0", "reaction-chip-204-0-copy"),
            ("reaction-chip-204-1", "reaction-chip-204-1-copy"),
        ] {
            let chip = named(vcx, chip).expect("a reaction");
            assert_eq!(named(vcx, copy), Some(chip), "its copy, {base}");
            let (fill, clip) = heights(vcx, chip);
            assert!(clip > 0, "a clip is under it, {base}");
            assert!(fill > clip, "{base}: {fill} over {clip}");
        }
        // The layer still draws alone: nothing it builds takes the pointer.
        let interactive = vcx.update(|window, _| window.interactive_live_views());
        assert_eq!(interactive, 0, "{base}");
        let (_, layer) = app
            .read_with(vcx, |app, _| app.slices.conversation_ids())
            .expect("the conversation");
        let _ = take_slice_renders();
        vcx.update(|_, cx| cx.notify(layer));
        vcx.run_until_parked();
        let drawn = take_slice_renders();
        assert!(drawn.contains_key("animation layer"), "{drawn:?}");
        assert!(!drawn.contains_key("conversation"), "{base}: {drawn:?}");
        let chip = named(vcx, "reaction-chip-204-0").expect("a reaction");
        let (fill, clip) = heights(vcx, chip);
        assert!(fill > clip, "after a tick, {base}: {fill} over {clip}");
    }
}

/// The row's own reaction is under the clip, and takes the click.
#[gpui_kit::test]
fn a_reaction_on_a_playing_clip_is_clicked(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-style-prefs-click-on-clip");
    for _ in 0..12 {
        queue_backend(&ready_script());
    }
    let file = Named::new("click-on-clip");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    react(&app, vcx);
    vcx.update(|window, _| window.activate_window());
    file.write("base: classic; message.media.reactions: on_picture;");
    follow(&app, vcx, &file);
    settle(vcx);
    let chosen = |vcx: &VisualTestContext| {
        app.read_with(vcx, |app, _| {
            let session = app.session().expect("a session");
            let history = session.histories.get(&TILE.0).expect("the chat");
            let message = history.messages.get(&TILE.1).expect("the clip");
            let chips = message.reaction_chips();
            chips.iter().filter(|chip| chip.is_chosen).count()
        })
    };
    assert_eq!(chosen(vcx), 1);
    let chip = named(vcx, "reaction-chip-204-0").expect("a reaction");
    assert!(chip.size.width > px(20.));
    vcx.simulate_click(chip.center(), Modifiers::default());
    settle(vcx);
    assert_ne!(chosen(vcx), 1, "it reacted");
    app.read_with(vcx, |app, _| assert!(!app.viewer.state.is_open()));
}

/// The fills where `chip` stands, from the bottom up: the row's own, and its
/// copy. Each is in the scene in several pieces.
fn fills(vcx: &mut VisualTestContext, chip: Bounds<Pixels>) -> Vec<gpui_kit::Background> {
    vcx.update(|window, _| {
        let at = chip.scale(window.scale_factor());
        let near =
            |a: gpui_kit::ScaledPixels, b: gpui_kit::ScaledPixels| (a - b).as_f32().abs() < 1.5;
        let mut quads: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                near(quad.bounds.origin.x, at.origin.x)
                    && near(quad.bounds.origin.y, at.origin.y)
                    && near(quad.bounds.size.width, at.size.width)
                    && !quad.background.is_transparent()
            })
            .collect();
        quads.sort_by_key(|quad| quad.order);
        quads.iter().map(|quad| quad.background).collect()
    })
}

/// Until the clip has a picture nothing is over the row's own reactions, and
/// a copy on top of them would only make them darker.
#[gpui_kit::test]
fn a_copy_waits_for_the_first_picture(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-style-prefs-first-picture");
    let scripts: Vec<_> = (0..12).map(|_| ready_script()).collect();
    for script in &scripts {
        script.borrow_mut().picture = false;
        queue_backend(script);
    }
    let file = Named::new("first-picture");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    react(&app, vcx);
    vcx.update(|window, _| window.activate_window());
    file.write("base: classic; message.media.reactions: on_picture;");
    follow(&app, vcx, &file);
    settle(vcx);
    let chip = named(vcx, "reaction-chip-204-0").expect("a reaction");
    let own = fills(vcx, chip).len();
    assert!(own > 0, "the row's own");
    for script in &scripts {
        script.borrow_mut().picture = true;
    }
    settle(vcx);
    settle(vcx);
    let chip = named(vcx, "reaction-chip-204-0").expect("a reaction");
    assert_eq!(
        fills(vcx, chip).len(),
        2 * own,
        "and its copy over the clip"
    );
}

/// The copy shows a press as a reaction elsewhere does.
#[gpui_kit::test]
fn a_reaction_held_down_on_a_playing_clip_shows_it(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-style-prefs-held-on-clip");
    for _ in 0..12 {
        queue_backend(&ready_script());
    }
    let file = Named::new("held-on-clip");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    react(&app, vcx);
    vcx.update(|window, _| window.activate_window());
    file.write("base: classic; message.media.reactions: on_picture;");
    follow(&app, vcx, &file);
    settle(vcx);
    let chip = named(vcx, "reaction-chip-204-0").expect("a reaction");
    let at = chip.center();
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    settle(vcx);
    let hovered = fills(vcx, chip);
    vcx.simulate_mouse_down(at, gpui_kit::MouseButton::Left, Modifiers::default());
    settle(vcx);
    let held = fills(vcx, chip);
    assert_eq!(hovered.len(), held.len());
    assert_ne!(held.last(), hovered.last(), "it shows the press");
    assert_eq!(held.last(), held.first(), "as the row's own does");
    vcx.simulate_mouse_up(
        gpui_kit::point(px(900.), px(20.)),
        gpui_kit::MouseButton::Left,
        Modifiers::default(),
    );
    settle(vcx);
    assert_ne!(fills(vcx, chip).last(), held.last(), "until it is let go");
}
