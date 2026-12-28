//! The checkerboard under a picture with see-through pixels, as tdesktop
//! paints it (`_staticContentTransparent`, `TransparentPlaceholder`):
//! `mediaviewTransparentBg` and `mediaviewTransparentFg` squares of
//! `transparentPlaceholderSize`, under the picture only.
//!
//! Picture files and turned pictures get it: their decode says whether
//! they are see-through (`image_budget::see_through`). A photo is drawn
//! from its file by GPUI and gets none (Telegram's photos are JPEG, so
//! opaque), and neither does a picture file's HDR rendition.

use crate::ui::image_budget::is_see_through;
use gpui_kit::*;
use std::sync::Arc;

const LIGHT: u32 = 0xffffff;
const DARK: u32 = 0xcccccc;
/// tdesktop `transparentPlaceholderSize`, in logical pixels.
const SQUARE: f32 = 4.;

fn decoded(source: &ImageSource, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    match source {
        ImageSource::Custom(load) => load(window, cx)?.ok(),
        ImageSource::Render(image) => Some(image.clone()),
        ImageSource::Resource(_) | ImageSource::Image(_) => None,
    }
}

/// The layer under a picture drawn `ObjectFit::Contain` in the same box:
/// nothing until the picture is decoded, and nothing for an opaque one.
pub(in crate::ui) fn checkerboard_under(source: ImageSource) -> impl IntoElement {
    canvas(
        move |_, window, cx| {
            decoded(&source, window, cx)
                .filter(|image| is_see_through(image.id))
                .map(|image| image.size(0))
        },
        |bounds, size, window, _| {
            let Some(size) = size else {
                return;
            };
            let under = ObjectFit::Contain.get_bounds(bounds, size);
            // The shader counts device pixels.
            let square = SQUARE * window.scale_factor();
            window.paint_quad(fill(under, rgb(LIGHT)));
            window.paint_quad(fill(under, checkerboard(rgb(DARK), square)));
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "transparency_tests.rs"]
mod tests;
