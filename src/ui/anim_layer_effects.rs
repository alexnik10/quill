//! Effects that draw past what holds them: a reaction's burst is cut at the
//! edge of the message list, not at its bubble.
//!
//! Telegram Desktop collects the effects while its messages paint and draws
//! them after all of them, userpics and the floating date
//! (`HistoryInner::paintEvent`, history_inner_widget.cpp:
//! `_reactionsManager->paint` is its last call), clipped only to the list
//! widget. Here the list says where it is ([`effect_area`]) and an effect
//! takes that mask instead of its row's.
#![deny(clippy::indexing_slicing)]

use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;

/// How far layered content may draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Reach {
    /// Inside whatever its row clips it to.
    #[default]
    Row,
    /// Anywhere in the message list: over bubbles, userpics and other rows,
    /// and under what floats over the list.
    List,
}

thread_local! {
    /// Each window's message list being prepainted.
    static AREA: RefCell<HashMap<WindowId, ContentMask<Pixels>>> =
        RefCell::new(HashMap::new());
}

/// The mask of `window`'s message list, while its rows are built inside it.
pub(super) fn area(window: &Window) -> Option<ContentMask<Pixels>> {
    let id = window.window_handle().window_id();
    AREA.with(|area| {
        area.try_borrow()
            .ok()
            .and_then(|area| area.get(&id).copied())
    })
}

/// Set `id`'s list mask, or take it away; returns the one it replaces.
fn set_area(id: WindowId, mask: Option<ContentMask<Pixels>>) -> Option<ContentMask<Pixels>> {
    AREA.with(|area| {
        let mut area = area.try_borrow_mut().ok()?;
        match mask {
            Some(mask) => area.insert(id, mask),
            None => area.remove(&id),
        }
    })
}

/// `list`, whose bounds hold the effects of its rows.
pub(in crate::ui) fn effect_area(list: impl IntoElement) -> EffectArea {
    EffectArea(list.into_any_element())
}

pub(in crate::ui) struct EffectArea(AnyElement);

impl EffectArea {
    fn within<R>(
        bounds: Bounds<Pixels>,
        window: &mut Window,
        f: impl FnOnce(&mut Window) -> R,
    ) -> R {
        let mut mask = window.content_mask();
        mask.bounds = mask.bounds.intersect(&bounds);
        let id = window.window_handle().window_id();
        let outer = set_area(id, Some(mask));
        let result = f(window);
        set_area(id, outer);
        result
    }
}

impl Element for EffectArea {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::within(bounds, window, |window| self.0.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::within(bounds, window, |window| self.0.paint(window, cx));
    }
}

/// `area` less `covered`, as rectangles: where an effect still shows when
/// something floats over the list.
pub(super) fn uncovered(area: Bounds<Pixels>, covered: &[Bounds<Pixels>]) -> Vec<Bounds<Pixels>> {
    let mut left = vec![area];
    for cover in covered {
        left = left
            .into_iter()
            .flat_map(|piece| without(piece, *cover))
            .collect();
    }
    left
}

fn without(piece: Bounds<Pixels>, cover: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
    let cut = piece.intersect(&cover);
    if cut.size.width <= Pixels::ZERO || cut.size.height <= Pixels::ZERO {
        return vec![piece];
    }
    let rect =
        |left, top, right, bottom| Bounds::from_corners(point(left, top), point(right, bottom));
    [
        rect(piece.left(), piece.top(), piece.right(), cut.top()),
        rect(piece.left(), cut.bottom(), piece.right(), piece.bottom()),
        rect(piece.left(), cut.top(), cut.left(), cut.bottom()),
        rect(cut.right(), cut.top(), piece.right(), cut.bottom()),
    ]
    .into_iter()
    .filter(|part| part.size.width > Pixels::ZERO && part.size.height > Pixels::ZERO)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::uncovered;
    use gpui_kit::{Bounds, Pixels, point, px, size};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn what_floats_over_the_list_is_left_out() {
        let list = rect(0., 0., 100., 100.);
        assert_eq!(uncovered(list, &[]), [list]);
        assert_eq!(uncovered(list, &[rect(200., 0., 10., 10.)]), [list]);
        let around = uncovered(list, &[rect(40., 40., 20., 20.)]);
        let area: f32 = around
            .iter()
            .map(|r| f32::from(r.size.width) * f32::from(r.size.height))
            .sum();
        assert_eq!(area, 100. * 100. - 20. * 20.);
        assert!(around.iter().all(
            |r| r.intersect(&rect(40., 40., 20., 20.)).size.width <= px(0.)
                || r.intersect(&rect(40., 40., 20., 20.)).size.height <= px(0.)
        ));
    }
}
