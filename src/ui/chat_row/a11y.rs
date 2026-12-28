//! UI adapter mapping [`ChatRowInput`] into [`quill::chat_row_a11y`].
#![deny(clippy::indexing_slicing)]

use super::row_input::ChatRowInput;
use gpui_kit::accesskit::Toggled;
use gpui_kit::{Div, Role, Stateful, StatefulInteractiveElement};
use quill::chat_row_a11y::{ChatRowA11yInput, format_chat_row_label};
use quill::local_time::list_audio_stamp;

/// Apply the normal vs. multi-select AccessKit role and state contract to a
/// rendered chat row:
/// - Normal mode: `Role::ListBoxOption` + `aria_selected(is_open_chat)` (no `aria_toggled`).
/// - Multi-select mode: `Role::CheckBox` + `aria_toggled(True/False)` (no `aria_selected`).
pub(super) fn chat_row_role_and_state(
    row: Stateful<Div>,
    selecting: bool,
    selected: bool,
    checked: bool,
) -> Stateful<Div> {
    if selecting {
        row.role(Role::CheckBox).aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
    } else {
        row.role(Role::ListBoxOption).aria_selected(selected)
    }
}

/// Build the cohesive flat screen-reader label for one rendered chat row.
pub(super) fn chat_row_label(input: &ChatRowInput<'_>) -> String {
    let date_audio = input
        .chat
        .last_message()
        .and_then(|last| list_audio_stamp(last.date));
    format_chat_row_label(&ChatRowA11yInput {
        chat: input.chat,
        title: &input.chat.title,
        self_chat: input.saved,
        archived: input.archived,
        is_bot: input.is_bot,
        online: input.online,
        title_badge: input.title_badge,
        muted: input.muted,
        preview_sender: input.preview_sender.as_deref(),
        caption: input
            .album
            .as_ref()
            .and_then(|album| album.caption.as_ref()),
        forum: input.forum.as_ref().map(|line| &line.forum),
        promotion: input.promotion.as_ref(),
        date_audio: date_audio.as_deref(),
    })
}
