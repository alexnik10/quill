//! What the viewer paints behind a video: see-through in the window, as
//! tdesktop's `mediaviewBg`, and opaque black in full screen.

use super::Script;
use super::viewer::{open_scripted, open_scripted_gif, settle};
use crate::ui::app::QuillApp;
use crate::ui::frame_clock::frames_over;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Hsla, TestAppContext, VisualTestContext, black, rgba};
use std::cell::RefCell;
use std::rc::Rc;

/// The fills of the quads covering the whole window, bottom to top.
pub(super) fn window_fills(vcx: &mut VisualTestContext) -> Vec<Hsla> {
    vcx.update(|window, cx| {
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
    })
}

fn fill_behind_the_viewer(vcx: &mut VisualTestContext) -> Option<Hsla> {
    window_fills(vcx).pop()
}

fn set_fullscreen(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update_in(vcx, |app, window, cx| {
        app.viewer_toggle_fullscreen(window, cx)
    });
    settle(vcx);
}

#[gpui_kit::test]
fn a_video_shows_the_window_through_except_in_full_screen(cx: &mut TestAppContext) {
    let script = Rc::new(RefCell::new(Script {
        ready: true,
        ..Script::default()
    }));
    let (app, mut vcx) = open_scripted(cx, &script);
    let vcx = &mut vcx;
    // The fade runs by the wall clock: take it at its end.
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    app.update_in(vcx, |app, _, cx| {
        app.close_settings();
        cx.notify();
    });
    settle(vcx);
    assert_eq!(
        fill_behind_the_viewer(vcx),
        Some(rgba(0x222222eb).into()),
        "in the window"
    );
    set_fullscreen(&app, vcx);
    assert_eq!(fill_behind_the_viewer(vcx), Some(black()), "full screen");
    set_fullscreen(&app, vcx);
    assert_eq!(
        fill_behind_the_viewer(vcx),
        Some(rgba(0x222222eb).into()),
        "back in the window"
    );
}

/// Pictures the player is asked for over two seconds of the test clock,
/// well after the viewer has faded in.
fn pulls(vcx: &mut VisualTestContext, script: &Rc<RefCell<Script>>) -> usize {
    let _ = frames_over(vcx, 20);
    let before = script.borrow().presents.len();
    let _ = frames_over(vcx, 2);
    script.borrow().presents.len() - before
}

#[gpui_kit::test]
fn the_viewers_video_and_gif_keep_moving(cx: &mut TestAppContext) {
    for gif in [false, true] {
        let script = Rc::new(RefCell::new(Script {
            ready: true,
            ..Script::default()
        }));
        let (app, mut vcx) = if gif {
            open_scripted_gif(cx, &script)
        } else {
            open_scripted(cx, &script)
        };
        let vcx = &mut vcx;
        assert!(script.borrow().running, "playing (gif {gif})");
        assert!(pulls(vcx, &script) > 10, "it moves (gif {gif})");
        app.update(vcx, |app, cx| app.close_media_viewer(cx));
    }
}
