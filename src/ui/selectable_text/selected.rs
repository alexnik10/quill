//! Reading the window's selection for a copy or a quote.
#![deny(clippy::indexing_slicing)]

use super::copy_order::ORDER_BITS;
use super::selection_record::{WindowSelected, with_selected};
use super::with_emoji_fallbacks;
use gpui_kit::base::TextSelection;
use gpui_kit::*;

/// The window's selected message text and the message it belongs to.
/// Footer padding (em spaces reserving room for the time) is stripped.
pub(in crate::ui) fn selected_message_text(
    window: &mut Window,
    cx: &mut App,
) -> Option<((i64, u64), String)> {
    if !TextSelection::has_selection(window, cx) {
        // Nothing is selected: what the last selection left is dropped, so
        // texts that are no longer painted do not hold it.
        with_selected(window, cx, |selected| *selected = WindowSelected::default());
        return None;
    }
    let selected = TextSelection::selected_text(window, cx);
    let (message, fallbacks) = with_selected(window, cx, |selected| {
        let message = selected.messages.values().next().copied()?;
        let fallbacks: Vec<String> = selected
            .emoji
            .iter()
            .filter(|((order, _), _)| order >> ORDER_BITS == message.1)
            .map(|(_, fallback)| fallback.clone())
            .collect();
        Some((message, fallbacks))
    })?;
    let text = with_emoji_fallbacks(&selected, &fallbacks);
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Some((message, text.to_string()))
}

/// Whether the window's selection lies wholly in the own text of the message
/// that starts at `order`'s key, so a quote of it can point there (tdesktop
/// `FindSelectedQuote` makes none for a selection reaching past the text).
pub(in crate::ui) fn selection_is_quotable(
    window: &mut Window,
    cx: &mut App,
    message: u64,
) -> bool {
    with_selected(window, cx, |selected| {
        !selected
            .beside
            .iter()
            .any(|order| order >> ORDER_BITS == message)
    })
}
