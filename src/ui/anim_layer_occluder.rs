//! What floats over a slice's layered content.
#![deny(clippy::indexing_slicing)]

use super::{Layer, current};
use gpui_kit::*;

/// Something the slice paints over its content (a popover, a floating
/// button): layered items under it are drawn by the slice instead.
pub(in crate::ui) struct Occluder {
    layer: Option<Layer>,
    child: AnyElement,
}

pub(in crate::ui) fn occluder(child: impl IntoElement) -> Occluder {
    Occluder {
        layer: current(),
        child: child.into_any_element(),
    }
}

impl Element for Occluder {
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
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(layer) = &self.layer {
            let covered = bounds.intersect(&window.content_mask().bounds);
            layer.add_occluder(covered);
        }
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
