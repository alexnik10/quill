//! The video controller stays inside the window at every width the window
//! can have, with every control it shows whole, apart and clickable.
use crate::ui::esc_stack::entity_leaks_tests::{Harness, new_app};
use crate::ui::shell_layout::{WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH};
use crate::ui::video_player::controls::{BUTTONS_RIGHT, VOLUME_LEFT};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Bounds, ElementId, Modifiers, MouseButton, Pixels, TestAppContext, point, px, size,
};
use quill::ids::{ChatId, FileId, MessageId};
use quill::media_viewer::current_quality;
use quill::telegram::envelope::{MessageContent, VideoAlternative};
use std::sync::atomic::Ordering;

/// The demo's clip in chat A.
const CLIP: MessageId = MessageId(204);
const ROW: u64 = 204;

/// The narrowest window first; 528 is where the 480 px panel and its two
/// 24 px margins fit exactly.
const WIDTHS: [f32; 8] = [WINDOW_MIN_WIDTH, 400., 440., 480., 527., 528., 800., 1400.];

/// The viewer playing the clip, with its quality picker when `qualities`.
fn open(cx: &mut TestAppContext, qualities: bool) -> Harness {
    let mut h = new_app(cx, "ready-privacy");
    h.act(|app, window, cx| {
        window.activate_window();
        if let Some(session) = app.demo_session.as_mut() {
            app.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            crate::ui::demos::video_fixtures::apply_ready_video_viewer(
                session,
                &app.demo_ui.sink,
                &app.demo_ui.seq,
            );
            session.settings.media_prefs.autoplay_videos = false;
            let message = session
                .histories
                .get_mut(&11)
                .and_then(|history| history.messages.get_mut(&CLIP.0));
            if let Some(message) = message
                && let MessageContent::Video(video) = &mut message.content
                && qualities
            {
                // A 1080p original: its "1080p" is the widest quality
                // button a real video shows on Auto.
                (video.width, video.height) = (1920, 1080);
                video.alternatives.push(VideoAlternative {
                    width: 1280,
                    height: 720,
                    codec: "h264".into(),
                    file_id: FileId(9096),
                });
            }
        }
        // The widest speed face.
        app.players.speed = 1.5;
        cx.notify();
    });
    h.settle();
    crate::ui::video_player::tests::queue_scripted_ready();
    h.act(|app, _, cx| app.open_media_viewer(ChatId(11), CLIP, cx));
    h.settle();
    h
}

fn resize(h: &mut Harness, width: f32) {
    h.vcx
        .simulate_resize(size(px(width), px(WINDOW_MIN_HEIGHT)));
    // The first frame at a size measures; the next draws with it.
    h.settle();
    h.settle();
    wake(h);
}

/// Bring the controls back: they fade after a while on the test clock.
fn wake(h: &mut Harness) {
    h.act(|app, _, cx| app.viewer_note_activity(cx));
    h.vcx.update(|window, _| window.refresh());
    h.vcx.run_until_parked();
}

fn find(h: &mut Harness, id: &'static str) -> Option<Bounds<Pixels>> {
    h.vcx.update(|window, cx| {
        window.render_frame(cx);
        window
            .try_find(ElementId::from((id, ROW)))
            .map(|found| found.bounds())
    })
}

/// Every control the panel shows, by name.
fn controls(h: &mut Harness) -> Vec<(&'static str, Bounds<Pixels>)> {
    let mut out: Vec<_> = [
        "media-viewer-mute",
        "media-viewer-play",
        "media-viewer-speed",
        "media-viewer-quality-button",
        "media-viewer-pip",
        "media-viewer-fullscreen",
        "media-viewer-snap-back",
    ]
    .into_iter()
    .filter_map(|id| find(h, id).map(|bounds| (id, bounds)))
    .collect();
    for selector in [
        "viewer-volume-slider",
        "viewer-elapsed",
        "viewer-timeline",
        "viewer-remaining",
    ] {
        if let Some(bounds) = h.vcx.debug_bounds(selector) {
            out.push((selector, bounds));
        }
    }
    out
}

/// What is wrong with the panel at this width, one line each.
fn faults(h: &mut Harness, width: f32, expected: &[&str]) -> Vec<String> {
    let mut faults = Vec::new();
    let Some(panel) = find(h, "media-viewer-player") else {
        return vec![format!("{width}: no controller")];
    };
    let (left, right) = (f32::from(panel.left()), f32::from(panel.right()));
    let margin = 24.;
    if left < margin - 0.5 || right > width - margin + 0.5 {
        faults.push(format!("{width}: panel spans {left}..{right}"));
    }
    let shown = controls(h);
    // The row's ends keep their insets from the panel's edges.
    for (name, bounds) in &shown {
        let inset = match *name {
            "media-viewer-mute" => bounds.left() - panel.left() - VOLUME_LEFT,
            "media-viewer-fullscreen" => panel.right() - bounds.right() - BUTTONS_RIGHT,
            _ => continue,
        };
        if inset < px(-0.5) {
            faults.push(format!("{width}: {name} is {:?} into its inset", -inset));
        }
    }
    for name in expected {
        if !shown.iter().any(|(id, _)| id == name) {
            faults.push(format!("{width}: {name} is not shown"));
        }
    }
    for (i, (name, bounds)) in shown.iter().enumerate() {
        if bounds.left() < panel.left() - px(0.5) || bounds.right() > panel.right() + px(0.5) {
            faults.push(format!(
                "{width}: {name} {:?}..{:?} leaves the panel",
                bounds.left(),
                bounds.right()
            ));
        }
        if bounds.size.width < px(20.) {
            faults.push(format!("{width}: {name} is {:?} wide", bounds.size.width));
        }
        for (other, their) in shown.iter().skip(i + 1) {
            let both = bounds.intersect(their);
            if both.size.width > px(0.5) && both.size.height > px(0.5) {
                faults.push(format!("{width}: {name} overlaps {other}"));
            }
        }
    }
    faults
}

const ALWAYS: [&str; 9] = [
    "media-viewer-mute",
    "media-viewer-play",
    "media-viewer-speed",
    "media-viewer-pip",
    "media-viewer-fullscreen",
    "viewer-volume-slider",
    "viewer-elapsed",
    "viewer-timeline",
    "viewer-remaining",
];

#[gpui_kit::test]
fn the_controller_fits_every_window_width(cx: &mut TestAppContext) {
    let mut h = open(cx, false);
    let mut found = Vec::new();
    for width in WIDTHS {
        resize(&mut h, width);
        found.extend(faults(&mut h, width, &ALWAYS));
        let panel = find(&mut h, "media-viewer-player");
        let play = find(&mut h, "media-viewer-play");
        if let (Some(panel), Some(play)) = (panel, play) {
            // Where the row has room, play stays in the middle.
            if width >= 528. && (play.center().x - panel.center().x).abs() > px(0.5) {
                found.push(format!("{width}: play is off center"));
            }
            if panel.size.width != px((width - 48.).min(480.)) {
                found.push(format!("{width}: panel is {:?}", panel.size.width));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// The busiest row: a quality picker, and the panel dragged off its spot,
/// which adds the snap-back button.
#[gpui_kit::test]
fn the_fullest_controller_fits_every_window_width(cx: &mut TestAppContext) {
    let mut h = open(cx, true);
    let quality = h.app.read_with(&h.vcx, |app, _| {
        let item = app.viewer.state.current();
        item.and_then(current_quality).map(|option| option.height)
    });
    assert_eq!(quality, Some(1080), "the quality button reads 1080p");
    let mut expected = ALWAYS.to_vec();
    expected.extend(["media-viewer-quality-button", "media-viewer-snap-back"]);
    let mut found = Vec::new();
    for width in WIDTHS {
        resize(&mut h, width);
        // Drag the panel up by its top left corner.
        let Some(panel) = find(&mut h, "media-viewer-player") else {
            panic!("no controller");
        };
        if find(&mut h, "media-viewer-snap-back").is_none() {
            let grab = point(panel.left().max(px(1.)) + px(3.), panel.top() + px(3.));
            let to = point(grab.x, grab.y - px(120.));
            let none = Modifiers::default();
            wake(&mut h);
            h.vcx.simulate_mouse_down(grab, MouseButton::Left, none);
            h.settle();
            h.vcx.simulate_mouse_move(to, MouseButton::Left, none);
            h.settle();
            h.vcx.simulate_mouse_up(to, MouseButton::Left, none);
            h.settle();
            wake(&mut h);
        }
        found.extend(faults(&mut h, width, &expected));
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[gpui_kit::test]
fn the_narrowest_controllers_buttons_take_clicks(cx: &mut TestAppContext) {
    let mut h = open(cx, false);
    resize(&mut h, WINDOW_MIN_WIDTH);
    let click = |h: &mut Harness, id: &'static str| {
        h.vcx
            .update(|window, cx| window.click(ElementId::from((id, ROW)), cx));
        h.settle();
        wake(h);
    };
    let playing = |h: &mut Harness| h.app.read_with(&h.vcx, |app, _| app.viewer_video_playing());
    let was = playing(&mut h);
    click(&mut h, "media-viewer-play");
    assert_ne!(playing(&mut h), was, "play / pause");
    let level = |h: &mut Harness| h.app.read_with(&h.vcx, |app, _| app.players.volume());
    let was = level(&mut h);
    click(&mut h, "media-viewer-mute");
    assert_ne!(level(&mut h), was, "mute");
    click(&mut h, "media-viewer-pip");
    assert!(
        h.app
            .read_with(&h.vcx, |app, _| !app.viewer.state.is_open()),
        "Picture-in-Picture"
    );
}
