//! Painting the small copies of a custom emoji reaction out from its chip
//! (`quill::reaction_copies`).
#![deny(clippy::indexing_slicing)]

use super::reaction_chip_art::{CUSTOM_SIDE, GLYPH_BOX, Playing};
use crate::ui::sticker_player::StickerView;
use gpui_kit::*;
use quill::reaction_copies::{AREA, COPIES_FOR, mini_copies};
use std::cell::Cell;
use std::rc::Rc;

/// The rate asked for, at least: the emoji itself may be slower, or still.
const FPS: u32 = 30;

// How many copies the painter last drew (tests can't read the scene's
// sprites).
#[cfg(test)]
thread_local! {
    pub(super) static COPIES_DRAWN: Cell<usize> = const { Cell::new(0) };
}

/// The copies over `name`'s chip, from the play's first paint until the last
/// one is gone.
pub(super) fn copies_around(name: String, view: StickerView, playing: Playing, seed: u64) -> Div {
    let done = Rc::new(Cell::new(false));
    let fps_done = done.clone();
    div()
        .debug_selector(move || format!("{name}-copies"))
        .absolute()
        // All they reach, so what floats over the history covers them.
        .top(px((GLYPH_BOX - AREA) / 2.))
        .left(px((GLYPH_BOX - AREA) / 2.))
        .size(px(AREA))
        .child(
            crate::ui::anim_layer::driven_painter(
                move || if fps_done.get() { 0 } else { FPS },
                move |bounds, window, cx| {
                    let now = cx.background_executor().now();
                    if playing.stopped(cx) {
                        done.set(true);
                    }
                    let progress = playing
                        .mark
                        .started()
                        .map(|start| start.age(now).as_secs_f32() / COPIES_FOR.as_secs_f32());
                    let mut drawn = 0;
                    match progress {
                        Some(progress) if progress < 1. && !done.get() => {
                            for (x, y, scale) in
                                mini_copies(seed).iter().filter_map(|c| c.at(progress))
                            {
                                let side = px(CUSTOM_SIDE * scale);
                                let middle = bounds.center() + point(px(x), px(y));
                                let dest = Bounds::new(
                                    middle - point(side / 2., side / 2.),
                                    size(side, side),
                                );
                                view.paint_sized(dest, px(CUSTOM_SIDE), window);
                                drawn += 1;
                            }
                        }
                        Some(_) => done.set(true),
                        None => {}
                    }
                    #[cfg(test)]
                    COPIES_DRAWN.set(drawn);
                    let _ = drawn;
                },
            )
            .size_full(),
        )
}
