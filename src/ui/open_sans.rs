//! Open Sans, the font Quill brings along (`assets/fonts/open-sans`): for the
//! font setting and for a style that names it. It is part of the program and
//! is handed to the text system the first time something draws in it, so it
//! costs neither time at the start nor memory for anyone else. Letters it does
//! not have come from the system's fonts, as with every font.
#![deny(clippy::indexing_slicing)]

use gpui_kit::component::theme::installed_font_names;
use gpui_kit::{App, Global};
pub(in crate::ui) use quill::font_choice::OPEN_SANS as NAME;
use std::borrow::Cow;

/// The weights a style can ask for, and the two slants a message can have.
/// The website's demo has none of them: they would make its download larger.
#[cfg(not(target_family = "wasm"))]
const FILES: [&[u8]; 7] = [
    include_bytes!("../../assets/fonts/open-sans/OpenSans-Light.ttf"),
    include_bytes!("../../assets/fonts/open-sans/OpenSans-Regular.ttf"),
    include_bytes!("../../assets/fonts/open-sans/OpenSans-Italic.ttf"),
    include_bytes!("../../assets/fonts/open-sans/OpenSans-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/open-sans/OpenSans-Bold.ttf"),
    include_bytes!("../../assets/fonts/open-sans/OpenSans-BoldItalic.ttf"),
    include_bytes!("../../assets/fonts/open-sans/OpenSans-ExtraBold.ttf"),
];
#[cfg(target_family = "wasm")]
const FILES: [&[u8]; 0] = [];

/// Whether this build has the font in it.
pub(in crate::ui) const SHIPPED: bool = !FILES.is_empty();

/// The text system has the font by now.
struct HandedOver;

impl Global for HandedOver {}

/// Before anything is drawn in `family`: sees to it that the text system has
/// it, if it is this font. One that is installed is left as it is.
pub(in crate::ui) fn have(family: &str, cx: &mut App) {
    if !SHIPPED || family != NAME || cx.has_global::<HandedOver>() {
        return;
    }
    cx.set_global(HandedOver);
    if installed_font_names(cx).iter().any(|name| name == NAME) {
        return;
    }
    let files = FILES.into_iter().map(Cow::Borrowed).collect();
    if let Err(error) = cx.text_system().add_fonts(files) {
        eprintln!("quill: {NAME} could not be used: {error:#}");
    }
}
