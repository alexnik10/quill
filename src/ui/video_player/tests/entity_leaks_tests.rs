//! The media viewer playing a clip, and Picture-in-Picture, let go of what
//! they made when they close (the harness is `ui::esc_stack::entity_leaks_tests`).
use super::{Script, queue_backend, script_every_backend};
use crate::ui::esc_stack::entity_leaks_tests::{Harness, Surface, check, check_ignoring, new_app};
use gpui_kit::TestAppContext;
use quill::clock::Instant;
use quill::ids::{ChatId, MessageId};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The demo's clip in chat A.
const CLIP: MessageId = MessageId(204);

/// The viewer open on the clip, played by a fresh scripted backend.
fn open_clip(h: &mut Harness) {
    queue_backend(&Rc::new(RefCell::new(Script {
        ready: true,
        picture: true,
        ..Script::default()
    })));
    h.act(|app, _, cx| app.open_media_viewer(ChatId(11), CLIP, cx));
}

/// The viewer on the clip and Picture-in-Picture of it.
const CLIP_SURFACES: &[Surface] = &[
    Surface {
        name: "media viewer playing a clip",
        open: open_clip,
        close: |h| h.act(|app, _, cx| app.close_media_viewer(cx)),
    },
    Surface {
        name: "Picture-in-Picture",
        open: |h| {
            open_clip(h);
            h.settle();
            h.act(|app, _, cx| app.open_video_pip(cx));
        },
        close: |h| h.act(|app, _, cx| app.close_video_pip(cx)),
    },
];

/// The app with the demo's clip in chat A, its tile autoplaying behind the
/// surfaces or not.
fn app_with_clip(cx: &mut TestAppContext, autoplay: bool) -> Harness {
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
            // Before the first draw, which makes the tile.
            session.settings.media_prefs.autoplay_videos = autoplay;
        }
        cx.notify();
    });
    h.settle();
    h
}

#[gpui_kit::test]
fn closing_a_playing_clip_lets_go_of_what_it_made(cx: &mut TestAppContext) {
    // No clip autoplays in the chat behind: its tile starts again when the
    // viewer closes and, while it plays, holds a sleep or a frame request
    // as the wall clock has it, which is not something the surface kept.
    // (`closing_a_clip_over_an_autoplaying_tile` covers the tile.)
    let mut h = app_with_clip(cx, false);
    let failures = check(&mut h, CLIP_SURFACES);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// With the chat's tile autoplaying, so each close makes it again. Frame
/// sleeps are left out: the live tile holds one or not as the wall clock
/// has it (`closing_a_clip_cancels_its_pending_sleep` counts them).
#[gpui_kit::test]
fn closing_a_clip_over_an_autoplaying_tile_lets_go_of_what_it_made(cx: &mut TestAppContext) {
    script_every_backend();
    let mut h = app_with_clip(cx, true);
    let tile = |h: &mut Harness| {
        h.app.read_with(&h.vcx, |app, _| {
            app.players.inline_videos.player((11, CLIP.0)).is_some()
        })
    };
    assert!(tile(&mut h), "the chat's tile plays");
    let failures = check_ignoring(&mut h, CLIP_SURFACES, |grown| {
        grown.starts_with("task spawned at ") && grown.contains("frame_clips.rs:")
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(tile(&mut h), "the tile is made again after each close");
}

/// A clip whose next picture is an hour away: its frame request stays a
/// pending sleep for as long as the clip is shown.
fn queue_sleeping_clip() {
    queue_backend(&Rc::new(RefCell::new(Script {
        ready: true,
        picture: true,
        next_due: Instant::now().checked_add(Duration::from_secs(3600)),
        ..Script::default()
    })));
}

fn queue_idle_clip() {
    queue_backend(&Rc::new(RefCell::new(Script::default())));
}

/// The frame sleeps still running (`frame_clock::request_video_frame`).
fn pending_sleeps(h: &mut Harness) -> usize {
    h.vcx.update(|_, cx| {
        cx.foreground_executor()
            .live_tasks()
            .into_iter()
            .filter(|(at, _)| at.file().ends_with("frame_clips.rs"))
            .map(|(_, n)| n)
            .sum()
    })
}

/// Closing a clip cancels its pending sleep at once, not when it wakes:
/// in the chat (whose tile stops when the viewer opens over it), in the
/// media viewer and in Picture-in-Picture.
#[gpui_kit::test]
fn closing_a_clip_cancels_its_pending_sleep(cx: &mut TestAppContext) {
    let mut h = new_app(cx, "ready-privacy");
    // Applying the fixture draws the chat's tile for the clip.
    queue_sleeping_clip();
    h.act(|app, window, cx| {
        window.activate_window();
        if let Some(session) = app.demo_session.as_mut() {
            app.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            crate::ui::demos::video_fixtures::apply_ready_video_viewer(
                session,
                &app.demo_ui.sink,
                &app.demo_ui.seq,
            );
        }
        cx.notify();
    });
    h.settle();
    assert_eq!(pending_sleeps(&mut h), 1, "the chat's tile sleeps");

    queue_sleeping_clip();
    h.act(|app, _, cx| app.open_media_viewer(ChatId(11), CLIP, cx));
    h.settle();
    assert_eq!(pending_sleeps(&mut h), 1, "only the viewer's clip sleeps");

    // The tile made behind a closing viewer never gets ready, so it asks
    // for no frames.
    queue_idle_clip();
    h.act(|app, _, cx| app.close_media_viewer(cx));
    h.settle();
    assert_eq!(pending_sleeps(&mut h), 0, "media viewer");

    queue_sleeping_clip();
    h.act(|app, _, cx| app.open_media_viewer(ChatId(11), CLIP, cx));
    h.settle();
    // Picture-in-Picture takes the viewer's player; the tile comes back.
    queue_idle_clip();
    h.act(|app, _, cx| app.open_video_pip(cx));
    h.settle();
    assert_eq!(pending_sleeps(&mut h), 1, "Picture-in-Picture sleeps");
    h.act(|app, _, cx| app.close_video_pip(cx));
    h.settle();
    assert_eq!(pending_sleeps(&mut h), 0, "Picture-in-Picture");
}
