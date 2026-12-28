//! Copies of what a row paints over content the layer draws.
#![deny(clippy::indexing_slicing)]

use super::{Content, Item, Layer, Layered};
use gpui_kit::*;
use std::rc::Rc;

/// What the row does with its own while the layer draws the copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum RowCopy {
    /// Does not paint it: a translucent pill would darken twice.
    Left,
    /// Paints it all the same: it takes clicks, the wheel and the focus,
    /// which only something painted does. What it holds itself was registered
    /// from `holds` on, and is not something it stands over.
    Kept { holds: usize },
}

impl RowCopy {
    pub(super) fn holds_from(&mut self, first: usize) {
        if let Self::Kept { holds } = self {
            *holds = first;
        }
    }

    /// Whether the mirror stands over the item registered as number `at`.
    pub(super) fn is_over(self, at: usize) -> bool {
        match self {
            Self::Left => true,
            Self::Kept { holds } => at < holds,
        }
    }
}

impl Layer {
    /// How many items the slice registered so far.
    pub(super) fn registered(&self) -> usize {
        self.read(|frame| frame.items().len()).unwrap_or_default()
    }
}

/// `child`, which the slice paints over layered content: the layer redraws
/// a copy (`build`) above whatever it draws under it.
pub(in crate::ui) fn mirror(
    child: impl IntoElement,
    build: impl Fn() -> AnyElement + 'static,
) -> Layered {
    mirrored(child, build, RowCopy::Left)
}

/// [`mirror`] for something that is used, not only looked at. `child` may
/// hold layered content itself, which the layer draws above the copy.
pub(in crate::ui) fn mirror_above(
    child: impl IntoElement,
    build: impl Fn() -> AnyElement + 'static,
) -> Layered {
    mirrored(child, build, RowCopy::Kept { holds: 0 })
}

fn mirrored(
    child: impl IntoElement,
    build: impl Fn() -> AnyElement + 'static,
    row: RowCopy,
) -> Layered {
    Layered::new(
        Content::Mirror {
            build: Rc::new(move |_| Some(build())),
            row,
        },
        Some(child.into_any_element()),
    )
}

/// The copies in `order` that wait. The row paints a [`RowCopy::Kept`] one
/// itself, so a copy over it would darken it until something is between the
/// two. A layer without such a copy asks nothing of its items.
pub(super) fn waiting_copies(
    items: &[Item],
    order: &[(usize, u64, f32)],
    built: impl Fn(usize) -> bool,
) -> Vec<usize> {
    let kept = |item: &Item| matches!(item.content.mirrors(), Some(RowCopy::Kept { .. }));
    let mut waiting = Vec::new();
    if !items.iter().any(kept) {
        return waiting;
    }
    // What of the row is under something by now.
    let mut covered: Vec<Bounds<Pixels>> = Vec::new();
    for &(ix, _, _) in order {
        let Some((item, visible)) = items.get(ix).and_then(|item| Some((item, item.visible()?)))
        else {
            continue;
        };
        if kept(item) && !covered.iter().any(|under| under.intersects(&visible)) {
            waiting.push(ix);
        } else if item.content.covers(built(ix)) {
            covered.push(visible);
        }
    }
    waiting
}

#[cfg(test)]
mod tests {
    use super::super::{Content, Layer, Reach, TileContent};
    use super::{RowCopy, waiting_copies};
    use gpui_kit::{AnyElement, Bounds, ContentMask, point, px, size};
    use std::cell::Cell;
    use std::rc::Rc;

    /// Counts how often it is asked whether it covers.
    struct Asked(Rc<Cell<usize>>);

    impl TileContent for Asked {
        fn build(&self, _: bool) -> Option<AnyElement> {
            None
        }

        fn covers(&self) -> bool {
            self.0.set(self.0.get() + 1);
            true
        }
    }

    #[test]
    fn only_a_kept_copy_has_the_layer_ask_what_covers() {
        for (row, asks) in [(RowCopy::Left, 0), (RowCopy::Kept { holds: 0 }, 1)] {
            let asked = Rc::new(Cell::new(0));
            let layer = Layer::default();
            layer.begin_frame();
            let copy = Content::Mirror {
                build: Rc::new(|_| None),
                row,
            };
            let clip = Content::Tile {
                content: Rc::new(Asked(asked.clone())),
                fps: 30,
            };
            for content in [clip, copy] {
                let at = Bounds::new(point(px(0.), px(0.)), size(px(20.), px(20.)));
                layer.register(content, at, ContentMask::rect(at), None, None, Reach::Row);
            }
            let order = [(0, 1, 1.), (1, 2, 1.)];
            let none: [usize; 0] = [];
            assert_eq!(waiting_copies(&layer.snapshot(), &order, |_| true), none);
            assert_eq!(asked.get(), asks, "{row:?}");
        }
    }
}
