//! Where the reaction button and its column sit on a bubble
//! (`reactionCornerCenter`, `updateExpandDirection`).
#![deny(clippy::indexing_slicing)]

use gpui_kit::{Bounds, Pixels, point, px, size};

/// `reactionCornerSize`, `reactionCornerCenter`, `reactionCornerImage`.
pub(super) const WIDTH: f32 = 36.;
pub(super) const HEIGHT: f32 = 32.;
const CENTER: (f32, f32) = (7., -9.);
/// From one reaction of the column to the next (`reactionCornerSkip` -4).
pub(super) const STEP: f32 = 28.;
/// `reactionCornerAddedHeightMax`.
pub(super) const ADDED_MAX: f32 = 100.;
/// `reactionExpandedSkip`.
pub(super) const EXPANDED_SKIP: f32 = 2.;
/// Half the button with its shadow: its center stays that far inside.
pub(super) const MIN_SKIP: f32 = 22.;

/// Where the button's parts are, in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Geometry {
    /// The collapsed box.
    pub(super) base: Bounds<Pixels>,
    /// The column opens upwards.
    pub(super) up: bool,
    /// Its full added height, and what of it shows when open.
    pub(super) added: f32,
    pub(super) visible: f32,
}

impl Geometry {
    /// `updateExpandDirection` and `reactionButtonParameters`: `right` is a
    /// message on the right, whose button sits on its left.
    pub(super) fn new(
        bubble: Bounds<Pixels>,
        view: Bounds<Pixels>,
        right: bool,
        fast_share: bool,
        count: usize,
    ) -> Self {
        let x = if right {
            f32::from(bubble.left()) - CENTER.0
        } else {
            f32::from(bubble.right()) + if fast_share { 0. } else { CENTER.0 }
        };
        let x = x
            .min(f32::from(view.right()) - MIN_SKIP)
            .max(f32::from(view.left()) + MIN_SKIP);
        let y = f32::from(bubble.bottom()) + CENTER.1;
        let base = Bounds::new(
            point(px(x - WIDTH / 2.), px(y - HEIGHT / 2.)),
            size(px(WIDTH), px(HEIGHT)),
        );
        let added = if count > 1 {
            (count - 1) as f32 * STEP + 2. * EXPANDED_SKIP
        } else {
            0.
        };
        let visible = added.min(ADDED_MAX);
        let up = f32::from(base.top()) - visible >= f32::from(view.top())
            || f32::from(base.bottom()) + visible > f32::from(view.bottom());
        Self {
            base,
            up,
            added,
            visible,
        }
    }

    /// The box with `open` (0 to 1) of the column showing.
    pub(super) fn open_box(&self, open: f32) -> Bounds<Pixels> {
        let extra = px(self.visible * open);
        let mut bounds = self.base;
        if self.up {
            bounds.origin.y -= extra;
        }
        bounds.size.height += extra;
        bounds
    }

    pub(super) fn max_scroll(&self) -> f32 {
        self.added - self.visible
    }
}

#[cfg(test)]
mod tests {
    use super::{ADDED_MAX, Geometry, MIN_SKIP, STEP};
    use gpui_kit::{Bounds, Pixels, point, px, size};

    fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn the_button_sits_on_the_outer_lower_corner() {
        let view = bounds(0., 0., 800., 600.);
        let bubble = bounds(100., 200., 200., 50.);
        let center = |right, fast_share| {
            let base = Geometry::new(bubble, view, right, fast_share, 5).base;
            (f32::from(base.center().x), f32::from(base.center().y))
        };
        assert_eq!(center(false, false), (307., 241.));
        assert_eq!(center(false, true), (300., 241.));
        assert_eq!(center(true, false), (93., 241.));
        let flush = bounds(0., 200., 800., 50.);
        let base = Geometry::new(flush, view, false, false, 5).base;
        assert_eq!(f32::from(base.center().x), 800. - MIN_SKIP);
    }

    #[test]
    fn the_column_opens_up_unless_only_down_has_room() {
        let view = bounds(0., 100., 800., 500.);
        let up = |y, count| Geometry::new(bounds(100., y, 200., 40.), view, false, false, count);
        assert!(up(300., 8).up);
        assert!(!up(110., 8).up);
        assert_eq!(up(300., 8).visible, ADDED_MAX);
        assert_eq!(up(300., 8).max_scroll(), 7. * STEP + 4. - ADDED_MAX);
        assert_eq!(up(300., 1).visible, 0.);
    }
}
