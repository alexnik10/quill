//! Which full-size pictures have see-through pixels (tdesktop
//! `IsSemitransparent`), found while they are decoded so no frame scans one.

use gpui_kit::ImageId;
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

/// Ids are never reused, and only see-through full-size decodes are noted:
/// a few bytes each.
static SEE_THROUGH: LazyLock<Mutex<HashSet<ImageId>>> = LazyLock::new(Default::default);

/// Swap decoded RGBA `pixels` to GPUI's BGRA in place, and say whether any
/// is see-through.
pub(in crate::ui) fn to_bgra(pixels: &mut [u8]) -> bool {
    let mut see_through = false;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        see_through |= pixel[3] != 0xff;
    }
    see_through
}

/// The picture decoded as `image` has see-through pixels.
pub(in crate::ui) fn note_see_through(image: ImageId) {
    if let Ok(mut images) = SEE_THROUGH.lock() {
        images.insert(image);
    }
}

pub(in crate::ui) fn is_see_through(image: ImageId) -> bool {
    SEE_THROUGH
        .lock()
        .is_ok_and(|images| images.contains(&image))
}

#[cfg(test)]
mod tests {
    use super::to_bgra;

    #[test]
    fn one_see_through_pixel_is_enough() {
        let mut opaque = [1, 2, 3, 255, 4, 5, 6, 255];
        assert!(!to_bgra(&mut opaque));
        assert_eq!(opaque, [3, 2, 1, 255, 6, 5, 4, 255]);
        assert!(to_bgra(&mut [1, 2, 3, 255, 4, 5, 6, 254]));
        assert!(to_bgra(&mut [0, 0, 0, 0]));
        assert!(!to_bgra(&mut []));
    }
}
