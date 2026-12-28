//! What a style moves around a picture: its time beside it
//! (`message.media.time`), and its reactions onto it
//! (`message.media.reactions`).
#![deny(clippy::indexing_slicing)]

use super::bubble_width::TimeWidth;
use super::chip_copy::ChipCopies;
use crate::ui::anim_layer::mirror_above;
use crate::ui::synthetic::{MEDIA_PILL_INSET, MEDIA_PILL_PAD_X, time_pill};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::style::{BubbleSizes, ReactionPlace, TimePlace};

/// Between a picture and the time beside it.
const GAP: f32 = 6.;
/// The least width a picture keeps beside its time; with less room the time
/// stays on the picture.
pub(super) const LEAST_BESIDE: i32 = 120;
/// The least room for reactions on a picture.
const LEAST_CHIPS: f32 = 80.;
/// The widest usual reaction with the gap after it: its emoji and three
/// people.
const CHIP: f32 = 80.;
/// A line of reactions with the gap over it.
const CHIP_LINE: f32 = 26.;
/// How much of a picture's height reactions may take.
const CHIP_SHARE: f32 = 0.5;
/// What a clip's length takes at its bottom left.
const CLIP_BADGE: f32 = 24.;

/// Whether the style moves anything around a picture.
pub(in crate::ui) fn moved(sizes: &BubbleSizes) -> bool {
    (sizes.media_time, sizes.media_reactions) != (TimePlace::OnPicture, ReactionPlace::Under)
}

/// What `time` takes beside a picture for which `widest` is left, `None`
/// where the style or the room has it on the picture.
pub(in crate::ui) fn beside(
    time: TimeWidth,
    sizes: &BubbleSizes,
    widest: i32,
    least: i32,
) -> Option<i32> {
    if sizes.media_time == TimePlace::OnPicture {
        return None;
    }
    let takes = (f32::from(time.drawn) + 2. * MEDIA_PILL_PAD_X + GAP).ceil() as i32;
    (widest - takes >= least).then_some(takes)
}

/// `picture` with its time at its lower end, on the side the message does not
/// hang on.
pub(in crate::ui) fn with_time_beside(
    picture: AnyElement,
    footer: Option<AnyElement>,
    right: bool,
) -> AnyElement {
    div()
        .flex()
        .when(right, |row| row.flex_row_reverse())
        .items_end()
        .gap(px(GAP))
        .child(div().flex_none().child(picture))
        .children(footer.map(|footer| {
            time_pill(footer)
                .debug_selector(|| "media-time".into())
                .flex_none()
        }))
        .into_any_element()
}

/// Whether `count` reactions have room on a picture `frame` large, `time`
/// wide of which is taken by its time.
pub(in crate::ui) fn reactions_fit(count: usize, frame: (Pixels, Pixels), time: Pixels) -> bool {
    let across = f32::from(frame.0 - time) - 2. * MEDIA_PILL_INSET;
    if across < LEAST_CHIPS {
        return false;
    }
    let in_line = (across / CHIP).floor().max(1.);
    let lines = (count as f32 / in_line).ceil();
    lines * CHIP_LINE + CLIP_BADGE <= f32::from(frame.1) * CHIP_SHARE
}

/// `picture`, `width` wide, with `chips` in its lower left corner, over a
/// clip's length and beside the `time` in the other corner. Between them the
/// pointer is on the picture. `copies` stand above a clip that plays.
pub(in crate::ui) fn with_reactions_on(
    picture: AnyElement,
    chips: impl IntoElement,
    copies: ChipCopies,
    width: Pixels,
    time: Pixels,
    clip: bool,
) -> AnyElement {
    let above = MEDIA_PILL_INSET + if clip { CLIP_BADGE } else { 0. };
    div()
        .relative()
        .child(picture)
        .child(
            div()
                .debug_selector(|| "reactions-on-picture".into())
                .absolute()
                .left(px(MEDIA_PILL_INSET))
                .bottom(px(above))
                .max_w(width - time - px(2. * MEDIA_PILL_INSET))
                .child(mirror_above(chips, move || copies.draw())),
        )
        .into_any_element()
}
