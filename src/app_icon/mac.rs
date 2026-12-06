//! macOS: the Dock icon of the running app
//! (`NSApplication.applicationIconImage`). Nil shows the bundle's icon.
#![deny(clippy::indexing_slicing)]

use super::Artwork;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::NSData;

/// Show `icon` in the Dock. False off the main thread or when the picture
/// does not decode.
pub(super) fn apply(artwork: &Artwork) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let app = NSApplication::sharedApplication(mtm);
    let image = match artwork.macos_png() {
        None => None,
        Some(png) => {
            let data = NSData::with_bytes(png);
            let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
                return false;
            };
            Some(image)
        }
    };
    // SAFETY: on the main thread (`mtm`), with a valid image or nil, which
    // AppKit documents as restoring the bundle's icon.
    unsafe { app.setApplicationIconImage(image.as_deref()) };
    true
}
