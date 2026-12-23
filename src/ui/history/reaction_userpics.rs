//! The photos in a reaction chip (Telegram Desktop `reactionInlineUserpics`
//! and `GenerateUserpicsInRow`).
#![deny(clippy::indexing_slicing)]

use crate::ui::image_budget::{SizedSource, sized_image};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;

/// `reactionInlineUserpics`: 20px photos, each 7px under the one before.
const SIZE: f32 = 20.;
const STEP: f32 = 13.;
const STROKE: f32 = 1.;

/// The photos, the first on top. Where one lies over the next, a ring in
/// the chip's `fill` sets them apart (tdesktop cuts the ring out, which
/// shows the chip); a photo with nothing under it has none.
pub(super) fn userpics(name: String, reactors: &[(String, Option<PathBuf>)], fill: Hsla) -> Div {
    let count = reactors.len();
    let width = SIZE + STEP * count.saturating_sub(1) as f32;
    let selector = name.clone();
    div()
        .debug_selector(move || selector)
        .flex_none()
        .relative()
        .w(px(width))
        .h(px(SIZE))
        .overflow_hidden()
        .children(reactors.iter().enumerate().rev().map(|(ix, (who, photo))| {
            let ringed = ix + 1 < count;
            let inset = if ringed { STROKE } else { 0. };
            let ring = format!("{name}-ring-{ix}");
            div()
                .absolute()
                .top(px(-inset))
                .left(px(STEP * ix as f32 - inset))
                .rounded_full()
                .when(ringed, |this| {
                    this.debug_selector(move || ring)
                        .border(px(STROKE))
                        .border_color(fill)
                })
                .child(face(format!("{name}-face-{ix}"), who, photo.as_deref()))
        }))
}

/// One round photo, initials without one. Not the kit's `Avatar`: that
/// draws a border of its own around the picture, a second ring here.
fn face(selector: String, name: &str, photo: Option<&std::path::Path>) -> AnyElement {
    let initials = {
        let name = name.to_string();
        move || crate::ui::message_text::kit_avatar_element(&name, None, px(SIZE))
    };
    let Some(path) = photo else {
        return initials();
    };
    div()
        .debug_selector(move || selector)
        .size(px(SIZE))
        .child(
            img(sized_image(
                SizedSource::Path(std::sync::Arc::from(path)),
                px(SIZE),
            ))
            .size(px(SIZE))
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .with_fallback(initials),
        )
        .into_any_element()
}
