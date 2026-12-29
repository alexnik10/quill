//! The corner buttons beside a bubble exist for the row under the pointer
//! alone, as in tdesktop, where they belong to the one hovered item.

use super::corner_column::{CornerButtons, CornerColumn, CornerPlace};
use crate::ui::chrome::frame::HistoryInsets;
use gpui_kit::*;
use quill::ids::MessageId;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Default)]
pub(in crate::ui) struct RowHover {
    under: Rc<Cell<Option<MessageId>>>,
    /// The row whose reaction button the pointer is at: the button lies
    /// over the row or just off it, and the row stays hovered meanwhile.
    kept: Rc<Cell<Option<MessageId>>>,
    painted: Rc<Cell<Vec<(MessageId, Hitbox)>>>,
}

/// Whether a row has its corner buttons, and where they may go.
pub(in crate::ui) struct CornerActions(Option<CornerPlace>);

impl CornerActions {
    pub(in crate::ui) fn mount(
        self,
        build: impl FnOnce() -> CornerButtons,
    ) -> Option<CornerColumn> {
        self.0.map(|place| CornerColumn::new(build(), place))
    }
}

fn row_under(rows: &[(MessageId, Hitbox)], window: &Window) -> Option<MessageId> {
    if window.last_input_was_touch() {
        return None;
    }
    rows.iter()
        .find(|(_, hitbox)| hitbox.is_hovered(window))
        .map(|(id, _)| *id)
}

impl RowHover {
    pub(in crate::ui) fn corner_actions(
        &self,
        row: Option<MessageId>,
        tree_wanted: bool,
        insets: HistoryInsets,
    ) -> CornerActions {
        let hovered = row.is_some() && self.under() == row;
        CornerActions((hovered || tree_wanted).then(|| CornerPlace {
            row,
            hover: hovered.then(|| self.clone()),
            insets,
        }))
    }

    /// `part` of the window is `row`'s too: its buttons lie there, over
    /// another row.
    pub(super) fn reach(&self, row: MessageId, part: Hitbox) {
        let mut rows = self.painted.take();
        rows.push((row, part));
        self.painted.set(rows);
    }

    /// The hovered row: the one the pointer is on, or whose button it is
    /// at. The corner buttons and the reaction button both follow it.
    pub(in crate::ui) fn under(&self) -> Option<MessageId> {
        self.kept.get().or(self.under.get())
    }

    /// Hold `row` hovered, or let go; `true` when the hovered row changed.
    pub(in crate::ui) fn keep(&self, row: Option<MessageId>) -> bool {
        let before = self.under();
        self.kept.set(row);
        before != self.under()
    }

    pub(in crate::ui) fn area(&self, id: MessageId, row: AnyElement) -> AnyElement {
        let painted = self.painted.clone();
        let hitbox = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, _, _| {
                let mut rows = painted.take();
                rows.push((id, hitbox));
                painted.set(rows);
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        div()
            .relative()
            .flex()
            .flex_col()
            .child(hitbox)
            .child(row)
            .into_any_element()
    }

    pub(in crate::ui) fn rows_painted(&self, window: &mut Window, cx: &mut App) {
        let rows = self.painted.take();
        let view = window.current_view();
        let under = row_under(&rows, window);
        if self.under.replace(under) != under {
            // A notify inside the draw would be lost.
            cx.defer(move |cx| cx.notify(view));
        }
        let hovered = self.under.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                let under = row_under(&rows, window);
                if hovered.replace(under) != under {
                    cx.notify(view);
                }
            }
        });
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "row_hover_tests.rs"]
mod tests;
