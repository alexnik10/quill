//! The buttons beside the hovered bubble, laid out where they fit
//! (`quill::corner_buttons::place`): a column by the bubble, inside what a
//! reader sees of the history and clear of its scrollbar. The bubble's own
//! bounds decide it, so it is worked out when the row is placed, not when it
//! is built. docs/decisions/quick-action-column.md.
#![deny(clippy::indexing_slicing)]

use super::row_hover::RowHover;
use crate::ui::anim_layer;
use crate::ui::chrome::frame::HistoryInsets;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use quill::corner_buttons::{Area, Beside, Placement, SIZE, Side, place};
use quill::ids::MessageId;
use std::cell::Cell;
use std::rc::Rc;

/// The size and shape every button beside a bubble has.
pub(in crate::ui) fn round(button: Button) -> Button {
    button.rounded_full().size(px(SIZE))
}

/// What stands beside one bubble.
pub(in crate::ui) struct CornerButtons {
    /// In the order they read.
    pub shown: Vec<AnyElement>,
    /// For screen readers alone: over the last one, taking no room.
    pub unseen: Option<AnyElement>,
    /// The bubble has the reaction button on its lower corner.
    pub reaction: Option<ReactionCorner>,
}

/// The message's reaction button (`hover_reaction`).
#[derive(Clone, Copy)]
pub(in crate::ui) struct ReactionCorner {
    pub fast_share: bool,
}

/// Whose buttons they are and what they keep clear of.
pub(super) struct CornerPlace {
    pub row: Option<MessageId>,
    /// `None` when only a reader of the accessibility tree has the buttons.
    pub hover: Option<RowHover>,
    pub insets: HistoryInsets,
}

/// [`CornerButtons`] with their place, for the bubble to hold.
pub(in crate::ui) struct CornerColumn {
    buttons: CornerButtons,
    place: CornerPlace,
    /// The bubble's surface in this frame.
    surface: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl CornerColumn {
    pub(super) fn new(buttons: CornerButtons, place: CornerPlace) -> Self {
        Self {
            buttons,
            place,
            surface: Rc::default(),
        }
    }

    /// Goes into the bubble's surface, to know its bounds: around a bubble
    /// with no fill the kit's box is as wide as the row.
    pub(in crate::ui) fn surface_probe(&self) -> impl IntoElement + use<> {
        let surface = self.surface.clone();
        canvas(
            move |bounds, _, _| surface.set(Some(bounds)),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full()
    }

    /// The buttons, for a place after the surface that does not clip them.
    /// `right`: the bubble is on the right, so they stand on its left.
    pub(in crate::ui) fn beside(self, right: bool) -> CornerElement {
        let on = match right {
            true => Side::Left,
            false => Side::Right,
        };
        let seen = self.place.hover.is_some();
        let shown = self.buttons.shown.into_iter();
        CornerElement {
            buttons: shown.map(|button| untabbed(button, seen)).collect(),
            unseen: self.buttons.unseen.map(|button| untabbed(button, false)),
            reaction: self.buttons.reaction,
            layer: anim_layer::current().filter(|_| seen),
            place: self.place,
            surface: self.surface,
            on,
        }
    }
}

/// Keeps a button that only the pointer brings out of the Tab cycle.
fn untabbed(button: AnyElement, seen: bool) -> AnyElement {
    div()
        .skip_tab_stops(true)
        .when(!seen, |this| this.invisible())
        .child(button)
        .into_any_element()
}

pub(in crate::ui) struct CornerElement {
    buttons: Vec<AnyElement>,
    unseen: Option<AnyElement>,
    reaction: Option<ReactionCorner>,
    /// Draws the videos and animated stickers the buttons may lie over.
    layer: Option<anim_layer::Layer>,
    place: CornerPlace,
    surface: Rc<Cell<Option<Bounds<Pixels>>>>,
    on: Side,
}

fn area(bounds: Bounds<Pixels>) -> Area {
    Area {
        left: bounds.left().into(),
        top: bounds.top().into(),
        right: bounds.right().into(),
        bottom: bounds.bottom().into(),
    }
}

fn bounds(area: Area) -> Bounds<Pixels> {
    Bounds::from_corners(
        point(px(area.left), px(area.top)),
        point(px(area.right), px(area.bottom)),
    )
}

/// The strip at the history's right edge that its scrollbar takes the
/// pointer in.
fn scrollbar_room(cx: &App) -> Pixels {
    let thumb = cx.theme().shape.scrollbar;
    // Under the pointer the thumb grows by 2, from 6 to 8 by default, and
    // it stands 4 from the edge.
    let width = thumb.width.map_or(px(8.), |width| width + px(2.));
    (width + thumb.inset.unwrap_or(px(4.))).max(gpui_kit::base::Scrollbar::width())
}

impl CornerElement {
    fn placement(&self, bubble: Bounds<Pixels>, window: &Window, cx: &App) -> Placement {
        let list = window.content_mask().bounds;
        let readable = self.place.insets.inside(list);
        let mut safe = area(readable);
        safe.right = safe.right.min((list.right() - scrollbar_room(cx)).into());
        let reaction = self.reaction.map(|corner| {
            area(crate::ui::hover_reaction::resting_box(
                bubble,
                readable,
                self.on == Side::Left,
                corner.fast_share,
            ))
        });
        place(
            self.buttons.len(),
            Beside {
                bubble: area(bubble),
                safe,
                side: self.on,
                reaction,
            },
        )
    }
}

impl Element for CornerElement {
    type RequestLayoutState = ();
    /// Where the buttons lie over other rows.
    type PrepaintState = Vec<Hitbox>;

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
        let style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<Hitbox> {
        let Some(bubble) = self.surface.get() else {
            return Vec::new();
        };
        let placed = self.placement(bubble, window, cx);
        // Over another row the buttons take the pointer from it, and theirs
        // stays the hovered row (`RowHover`).
        let over = match self.place.hover {
            Some(_) => placed.over_rows(bubble.top().into(), bubble.bottom().into()),
            None => [None, None],
        };
        // Beside the bubble nothing moves under them, and the layer draws on.
        if let Some(layer) = &self.layer
            && (over.iter().any(Option::is_some) || placed.area.overlaps(&area(bubble)))
        {
            layer.add_occluder(bounds(placed.area));
        }
        let over = over
            .into_iter()
            .flatten()
            .map(|part| window.insert_hitbox(bounds(part), HitboxBehavior::BlockMouseExceptScroll))
            .collect();
        let last = self.buttons.len().saturating_sub(1);
        // The unseen one first: the last one lies over it.
        let unseen = self.unseen.iter_mut().map(|button| (last, button));
        for (ix, button) in unseen.chain(self.buttons.iter_mut().enumerate()) {
            let (x, y) = placed.button(ix);
            let room = size(px(SIZE), px(SIZE)).map(AvailableSpace::Definite);
            button.prepaint_as_root(point(px(x), px(y)), room, window, cx);
        }
        over
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        over: &mut Vec<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.surface.get().is_none() {
            return;
        }
        if let (Some(hover), Some(row)) = (&self.place.hover, self.place.row) {
            for part in over.drain(..) {
                hover.reach(row, part);
            }
        }
        for button in self.unseen.iter_mut().chain(&mut self.buttons) {
            button.paint(window, cx);
        }
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "corner_column_tests.rs"]
mod tests;
