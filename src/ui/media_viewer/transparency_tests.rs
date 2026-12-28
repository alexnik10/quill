//! A picture file decodes in the background and, when see-through, gets the
//! squares at the display's scale.

use super::checkerboard_under;
use crate::ui::image_budget::full_picture;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, checkerboard, div, px, rgb, size,
};
use std::path::PathBuf;

struct Under(PathBuf);

impl Render for Under {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .child(checkerboard_under(full_picture(&self.0)))
    }
}

/// Whether a picture of `alpha` gets squares of 4 logical pixels.
fn squares(cx: &mut TestAppContext, alpha: u8) -> bool {
    let dir = quill::scratch::process_dir("quill-checkerboard");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("alpha-{alpha}.png"));
    let saved = image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 40, 60, alpha])).save(&path);
    assert!(saved.is_ok(), "{saved:?}");
    let handle = cx.open_window(size(px(100.), px(100.)), |_, _| Under(path));
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.render_frame(cx);
        let wanted = checkerboard(rgb(0xcccccc), 4. * window.scale_factor());
        window
            .painted_quads()
            .iter()
            .any(|quad| quad.background == wanted)
    })
}

#[gpui_kit::test]
fn only_a_see_through_picture_gets_squares(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    assert!(squares(cx, 128));
    assert!(!squares(cx, 255));
}
