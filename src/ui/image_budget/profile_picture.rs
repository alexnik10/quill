//! Profile pictures decoded for exactly the device pixels they cover. A
//! picture decoded even one pixel larger is scaled again as it is drawn,
//! and looks soft.
#![deny(clippy::indexing_slicing)]

use super::{Sharpness, SizedSource, sized_image_with};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{ImageSource, Pixels, px};
use std::path::Path;
use std::sync::Arc;

/// What stands between a profile picture's box and its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum PictureEdge {
    /// The picture fills the box.
    Bare,
    /// The line the kit's `Avatar` draws inside its box.
    Avatar,
}

/// The picture in a box `size` wide and high.
pub(in crate::ui) fn profile_picture(path: &Path, size: Pixels, edge: PictureEdge) -> ImageSource {
    sized_image_with(
        SizedSource::Path(Arc::from(path)),
        Sharpness::Exact,
        move |scale, cx| {
            let line = match edge {
                PictureEdge::Bare => px(0.),
                PictureEdge::Avatar => cx.theme().shape.avatar_line(),
            };
            drawn_edge(size, line, scale)
        },
    )
}

/// The device pixels a picture covers in a box of `size` with a `line`
/// around it, by GPUI's own rounding: halves go down, and a line never
/// becomes nothing.
fn drawn_edge(size: Pixels, line: Pixels, scale: f32) -> u32 {
    let whole = |length: Pixels| ((length / px(1.)) * scale - 0.5).ceil().max(0.);
    let line = match line > px(0.) {
        true => whole(line).max(1.),
        false => 0.,
    };
    (whole(size) - 2. * line).clamp(1., 4096.) as u32
}

#[cfg(test)]
#[path = "profile_picture_tests.rs"]
mod tests;
