//! Enter in the one-line fields of the poll and checklist boxes goes to the
//! next field (tdesktop `CreatePollBox`, `submits`), not a new line in a
//! question, option or task.
#![deny(clippy::indexing_slicing)]

use gpui_kit::component::input::TextareaState;
use gpui_kit::{Context, Entity, Focusable as _, Window};

use super::app::QuillApp;

impl QuillApp {
    /// The poll box's or checklist box's fields, in order.
    fn box_fields(&self) -> Vec<Entity<TextareaState>> {
        if let Some(poll) = self.chat_ui.poll_dialog.as_ref() {
            return [&poll.question_input, &poll.description_input]
                .into_iter()
                .chain(poll.options.iter().map(|row| &row.input))
                .cloned()
                .collect();
        }
        let Some(checklist) = self.chat_ui.checklist_dialog.as_ref() else {
            return Vec::new();
        };
        std::iter::once(&checklist.title_input)
            .chain(checklist.task_rows.iter().map(|(_, input)| input))
            .cloned()
            .collect()
    }

    /// `true` when a box field had the focus and took this Enter.
    pub(super) fn enter_to_next_field(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let fields = self.box_fields();
        let Some(at) = fields
            .iter()
            .position(|field| field.read(cx).focus_handle(cx).is_focused(window))
        else {
            return false;
        };
        if let Some(next) = fields.get(at + 1) {
            next.clone().update(cx, |input, cx| input.focus(window, cx));
        }
        true
    }
}
