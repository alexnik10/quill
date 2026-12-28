//! The Star chip under a message (tdesktop `InlineList` paid button): a
//! click sends one Star, a right-click opens the amount box.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_theme::{bg_subtle, text_primary, warning};
use super::pressable::PressableDiv;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};
use quill::premium_hub::group_digits;
use quill::state::HistoryMessage;
use quill::telegram::envelope::MessageReaction;

/// The Star reaction as the row shows it. TDLib already folds Stars
/// waiting for their Undo window into the count it sends (and marks the
/// reaction chosen), so nothing is added locally. A message with other
/// reactions in a chat that allows Star reactions gets an empty chip to
/// start from; tdesktop does the same.
pub(super) fn row_paid_reaction(
    message: &HistoryMessage,
    session: Option<&quill::state::Session>,
    has_other_chips: bool,
) -> Option<MessageReaction> {
    if let Some(paid) = message.paid_reaction() {
        return Some(paid.clone());
    }
    let enabled = session.is_some_and(|s| s.paid_reactions_enabled(message.chat_id));
    (has_other_chips && enabled).then(|| MessageReaction {
        reaction_type: quill::telegram::envelope::ReactionType::Paid,
        total_count: 0,
        is_chosen: false,
        recent_senders: Vec::new(),
    })
}

/// The chip for `paid`; mine (the account has sent Stars) is filled.
pub(super) fn paid_reaction_chip(
    message: &HistoryMessage,
    paid: &MessageReaction,
    burst: Option<&super::history::StarBurst>,
    copies: Option<&super::history::ChipCopies>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let (chat_id, message_id) = (message.chat_id, message.id);
    let mine = paid.is_chosen;
    let count = group_digits(i64::from(paid.total_count));
    // Drawn short, with the full number in the tooltip.
    let count_text = quill::lang::format::short_count(i64::from(paid.total_count));
    let mut hint = tr(keys::Q_MONEY_SEND_A_STAR_RIGHT_CLICK).to_string();
    if count_text != paid.total_count.to_string() {
        hint = format!("{hint}\n\u{2b50} {count}");
    }
    let gold = Hsla::from(warning()).opacity(0.25);
    let fill = match (mine, copies.is_some()) {
        (true, false) => gold,
        // Solid on a picture, where nothing else is behind the count.
        (true, true) => cx.theme().background.blend(gold),
        (false, _) => bg_subtle().into(),
    };
    let chip = div()
        .id(("paid-reaction-chip", message_id.0 as u64))
        .debug_selector(move || format!("paid-reaction-chip-{}", message_id.0))
        .map(|this| super::history::chip_box(this, false, false))
        .text_xs()
        .role(gpui_kit::Role::Button)
        .aria_label(tr_with(
            keys::Q_MONEY_STAR_REACTION_STARS_CLICK_TO,
            &[("count", &count.to_string())],
        ))
        .tab_index(0)
        .cursor_pointer()
        .pressable(cx.theme())
        .when(mine, |this| this.bg(fill).border_color(warning()))
        .when(!mine, |this| {
            this.bg(fill).border_color(warning().opacity(0.5))
        })
        .text_color(text_primary())
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.open_paid_box(chat_id, message_id, cx);
            }),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.tap_paid_reaction(chat_id, message_id, cx);
        }))
        .child(super::history::star_chip_glyph(message_id, burst))
        .child(count_text.clone());
    match copies {
        Some(copies) => {
            super::history::star_on_picture(chip, copies, message_id, count_text, (mine, fill), cx)
        }
        None => chip.into_any_element(),
    }
}
