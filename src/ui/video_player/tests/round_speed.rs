//! A round video message's speed pill (#1586) on scripted players: none on
//! the muted loop, which stays at 1×; with sound the pill shows, a click
//! steps 1× → 1.5× → 2× → 1× and the clip follows (sound and picture), a
//! right click opens the shared speed dial, and no press on the pill
//! toggles play, grabs the seek ring or opens the viewer. The speed is the
//! app's voice speed: the next play with sound starts at it.

use super::{Script, queue_backend};
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::round_speed::SPEED_PILL;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::video_player::VideoPlayer;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext, Bounds, Entity, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext,
    point, px, size,
};
use std::cell::RefCell;
use std::rc::Rc;

const ROUND: (i64, i64) = (11, 611);
/// The pill's button, and a row of its dial (the 0.5× preset).
const PILL: (&str, usize) = (SPEED_PILL, 0);
const SLOW_ROW: (&str, usize) = (SPEED_PILL, 5);

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(900.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("ready-video-inline")),
            )
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn settle(vcx: &mut VisualTestContext) {
    for _ in 0..4 {
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked();
    }
}

type Scripts = Vec<Rc<RefCell<Script>>>;

/// The chat with the round video, both clips playing muted in view, and
/// the backends its clips may take.
fn open_chat(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext, Scripts) {
    let scripts: Scripts = (0..8)
        .map(|_| {
            Rc::new(RefCell::new(Script {
                ready: true,
                picture: true,
                ..Script::default()
            }))
        })
        .collect();
    for script in &scripts {
        queue_backend(script);
    }
    let (app, mut vcx) = new_app(cx);
    vcx.update(|window, _| window.activate_window());
    settle(&mut vcx);
    (app, vcx, scripts)
}

fn round_player(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> VideoPlayer {
    app.read_with(vcx, |app, _| app.players.inline_videos.player(ROUND))
        .expect("the round video's player")
}

fn circle(vcx: &mut VisualTestContext) -> Bounds<Pixels> {
    vcx.debug_bounds("video-note-611")
        .expect("the round video's circle")
}

/// The pill's bounds and accessibility label, when it shows.
fn pill(vcx: &mut VisualTestContext) -> Option<(Bounds<Pixels>, String)> {
    vcx.update(|window, cx| {
        window.render_frame(cx);
        window
            .try_find(PILL)
            .map(|pill| (pill.bounds(), pill.label().unwrap_or_default().to_string()))
    })
}

fn dial_open(vcx: &mut VisualTestContext) -> bool {
    vcx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(SLOW_ROW).is_some()
    })
}

/// The app's speed, the round video's rate, whether it is heard (playing
/// with sound, not paused), held by a seek drag, and the viewer's state.
fn heard(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> (f64, f64, bool, bool, bool) {
    let rate = round_player(app, vcx).transport().rate;
    app.read_with(vcx, |app, _| {
        let videos = &app.players.inline_videos;
        (
            app.players.speed,
            rate,
            videos.is_sounding(ROUND),
            videos.is_seeking(ROUND.0, ROUND.1),
            app.viewer.state.is_open(),
        )
    })
}

fn right_click(vcx: &mut VisualTestContext, at: gpui_kit::Point<Pixels>) {
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    settle(vcx);
}

#[gpui_kit::test]
fn the_pill_shows_with_sound_and_steps_the_voice_speed(cx: &mut TestAppContext) {
    let (app, mut vcx, _scripts) = open_chat(cx);
    let vcx = &mut vcx;
    // The muted autoplay loop: no pill, normal speed.
    let player = round_player(&app, vcx);
    assert!(player.state().animates(), "{:?}", player.state());
    assert_eq!(player.transport().rate, 1.0);
    assert_eq!(pill(vcx), None, "no pill on the muted loop");

    // A click on the circle plays it with sound: the pill shows.
    let round = circle(vcx);
    vcx.simulate_click(round.center(), Modifiers::none());
    settle(vcx);
    assert_eq!(heard(&app, vcx), (1.0, 1.0, true, false, false));
    let (at, label) = pill(vcx).expect("the pill shows with sound");
    assert_eq!(label, "Video message speed 1×");
    assert!(round.contains(&at.center()), "{at:?} on {round:?}");

    // Each click steps the speed; the clip keeps playing, at that rate.
    for (speed, name) in [(1.5, "1.5×"), (2.0, "2×"), (1.0, "1×")] {
        let (at, _) = pill(vcx).expect("the pill");
        vcx.simulate_click(at.center(), Modifiers::none());
        settle(vcx);
        assert_eq!(heard(&app, vcx), (speed, speed, true, false, false));
        let (_, label) = pill(vcx).expect("the pill");
        assert_eq!(label, format!("Video message speed {name}"));
    }

    // A press on the pill dragged across the ring grabs nothing.
    let (at, _) = pill(vcx).expect("the pill");
    vcx.simulate_mouse_down(at.center(), MouseButton::Left, Modifiers::none());
    let along = point(round.left() + px(6.), round.center().y);
    vcx.simulate_mouse_move(along, MouseButton::Left, Modifiers::none());
    assert!(!heard(&app, vcx).3, "the ring was grabbed");
    vcx.simulate_mouse_up(along, MouseButton::Left, Modifiers::none());
    settle(vcx);
    assert_eq!(heard(&app, vcx), (1.0, 1.0, true, false, false));

    // A right click opens the dial; a slow preset slows sound and picture.
    right_click(vcx, at.center());
    assert!(dial_open(vcx), "the speed dial opens on a right click");
    assert_eq!(heard(&app, vcx), (1.0, 1.0, true, false, false));
    vcx.update(|window, cx| window.click(SLOW_ROW, cx));
    settle(vcx);
    assert!(!dial_open(vcx), "a pick closes the dial");
    assert_eq!(heard(&app, vcx), (0.5, 0.5, true, false, false));
    // Below 1× a click steps up to normal speed.
    let (at, label) = pill(vcx).expect("the pill");
    assert_eq!(label, "Video message speed 0.5×");
    vcx.simulate_click(at.center(), Modifiers::none());
    settle(vcx);
    assert_eq!(heard(&app, vcx), (1.0, 1.0, true, false, false));

    // Paused, the pill stays and still sets the speed.
    vcx.simulate_click(round.center(), Modifiers::none());
    settle(vcx);
    assert!(!heard(&app, vcx).2, "paused");
    let (at, _) = pill(vcx).expect("the pill stays while paused");
    vcx.simulate_click(at.center(), Modifiers::none());
    settle(vcx);
    assert_eq!(heard(&app, vcx), (1.5, 1.5, false, false, false));
}

#[gpui_kit::test]
fn the_end_drops_the_pill_and_its_dial_and_the_speed_carries_on(cx: &mut TestAppContext) {
    let (app, mut vcx, scripts) = open_chat(cx);
    let vcx = &mut vcx;
    let round = circle(vcx);
    vcx.simulate_click(round.center(), Modifiers::none());
    settle(vcx);
    let (at, _) = pill(vcx).expect("the pill");
    vcx.simulate_click(at.center(), Modifiers::none());
    settle(vcx);
    assert_eq!(heard(&app, vcx), (1.5, 1.5, true, false, false));
    // Escape closes the dial (the pill widened for "1.5×").
    let (at, _) = pill(vcx).expect("the pill");
    right_click(vcx, at.center());
    assert!(dial_open(vcx));
    vcx.simulate_keystrokes("escape");
    settle(vcx);
    assert!(!dial_open(vcx), "Escape closes the dial");
    // Only the dial: the chat and its playing note stay.
    assert_eq!(heard(&app, vcx), (1.5, 1.5, true, false, false));
    right_click(vcx, at.center());
    assert!(dial_open(vcx), "a right click opens it again");

    // Played to its end: back to the muted loop at 1×, pill and dial gone.
    let script = scripts
        .iter()
        .find(|script| script.borrow().calls.iter().any(|call| call == "volume 1"))
        .expect("the backend playing with sound");
    script.borrow_mut().at_end = true;
    settle(vcx);
    settle(vcx);
    let (speed, rate, sounding, _, _) = heard(&app, vcx);
    assert!(!sounding, "back to the muted loop");
    assert_eq!((speed, rate), (1.5, 1.0), "the loop plays at 1×");
    assert_eq!(pill(vcx), None);
    assert!(!dial_open(vcx), "the dial went with the pill");

    // The next play with sound starts at the speed picked before.
    vcx.simulate_click(round.center(), Modifiers::none());
    settle(vcx);
    assert_eq!(heard(&app, vcx), (1.5, 1.5, true, false, false));
    let (_, label) = pill(vcx).expect("the pill");
    assert_eq!(label, "Video message speed 1.5×");
}
