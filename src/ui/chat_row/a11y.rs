//! UI adapter mapping [`ChatRowInput`] into [`quill::chat_row_a11y`].
#![deny(clippy::indexing_slicing)]

use super::row_input::ChatRowInput;
use quill::chat_row_a11y::{ChatRowA11yInput, format_chat_row_label};
use quill::local_time::list_audio_stamp;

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
        forum: input.forum.as_ref().map(|line| &line.forum),
        promotion: input.promotion.as_ref(),
        date_audio: date_audio.as_deref(),
    })
}
