//! AI summaries of long posts in the history (tdesktop
//! `HistoryView::TranscribeButton` with `summarize`, `SummaryHeader`): the
//! round button beside a post TDLib can summarize, and the "AI summary"
//! strip at the top of a bubble that shows its summary. Both flip between
//! the summary and the original text.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_theme::{accent, text_muted, text_on_fill};
use super::pressable::PressableDiv;
use super::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::state::{HistoryMessage, MessageSummary, Session, SummaryPress};
use quill::telegram::envelope::ChatKind;

/// The summary button's look, from where the summary stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ButtonLook {
    /// Nothing asked yet, a failure or the original shown: "Summarize".
    Summarize,
    /// The request is out: a spinner.
    Spinner,
    /// The summary is shown: "Show Original".
    ShowOriginal,
}

/// Whether `message` gets the summary button: TDLib offers a summary
/// (`summary_language_code`), the message is on the server, and the chat
/// is not secret.
pub(in crate::ui) fn offers_summary(message: &HistoryMessage, session: Option<&Session>) -> bool {
    message.extras.summary_language.is_some()
        && !message.pending()
        && message.id.0 > 0
        && session.is_some_and(|session| {
            session
                .chats
                .get(&message.chat_id.0)
                .is_some_and(|chat| !matches!(chat.kind, ChatKind::Secret { .. }))
        })
}

fn button_look(session: Option<&Session>, chat_id: ChatId, message_id: MessageId) -> ButtonLook {
    match session.and_then(|s| s.message_summary(chat_id, message_id)) {
        Some(MessageSummary::Asking { .. }) => ButtonLook::Spinner,
        Some(MessageSummary::Shown(_)) => ButtonLook::ShowOriginal,
        Some(
            MessageSummary::Hidden(_) | MessageSummary::Failed | MessageSummary::PremiumRequired,
        )
        | None => ButtonLook::Summarize,
    }
}

/// The round summary button beside the bubble, first of the corner buttons.
pub(in crate::ui) fn summary_button(
    chat_id: ChatId,
    message_id: MessageId,
    session: Option<&Session>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let look = button_look(session, chat_id, message_id);
    let (icon, label) = match look {
        ButtonLook::Summarize | ButtonLook::Spinner => (
            gpui_kit::assets::IconName::Sparkles,
            tr(keys::Q_SUMMARIZE_POST),
        ),
        ButtonLook::ShowOriginal => (
            gpui_kit::assets::IconName::ChevronsUpDown,
            tr(keys::TRANSLATE_SHOW_ORIGINAL),
        ),
    };
    let asking = look == ButtonLook::Spinner;
    Button::new(format!("message-summary-{}", message_id.0))
        .icon(if asking {
            gpui_kit::assets::IconName::LoaderCircle
        } else {
            icon
        })
        .loading(asking)
        .xsmall()
        .rounded_full()
        .custom(
            ButtonCustomVariant::new(cx)
                .color(cx.theme().background.opacity(0.85))
                .foreground(cx.theme().primary)
                .hover(cx.theme().background),
        )
        .tooltip(label)
        .accessibility_label(label)
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.press_message_summary(chat_id, message_id, cx);
        }))
        .into_any_element()
}

/// The strip at the top of a bubble whose summary is shown (tdesktop
/// `SummaryHeader`): "AI summary" over "Click to see original text", drawn
/// like a reply quote; a click shows the original.
pub(in crate::ui) fn summary_header(
    message: &HistoryMessage,
    on_fill: bool,
    session: Option<&Session>,
    cx: &mut Context<QuillApp>,
) -> Option<AnyElement> {
    session?.shown_summary(message.chat_id, message.id)?;
    let (chat_id, message_id) = (message.chat_id, message.id);
    let color: Hsla = if on_fill {
        text_on_fill().into()
    } else {
        accent().into()
    };
    let muted: Hsla = if on_fill {
        Hsla::from(text_on_fill()).opacity(0.75)
    } else {
        text_muted().into()
    };
    let title = tr(keys::SUMMARIZE_HEADER_TITLE);
    let about = tr(keys::SUMMARIZE_HEADER_ABOUT);
    Some(
        div()
            .id(("summary-header", message_id.0 as u64))
            .debug_selector(move || format!("summary-header-{}", message_id.0))
            .role(Role::Button)
            .aria_label(format!("{title}. {about}"))
            .tab_index(0)
            .mt_1()
            .mb_1()
            .px_2()
            .py_1()
            .gap_2()
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded_md()
            .border_l_2()
            .border_color(color)
            .bg(color.opacity(0.1))
            .cursor_pointer()
            .pressable(cx.theme())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.press_message_summary(chat_id, message_id, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .text_color(color)
                            .child(title),
                    )
                    .child(div().truncate().text_sm().text_color(muted).child(about)),
            )
            .child(
                Icon::new(gpui_kit::assets::IconName::Sparkles)
                    .size(px(18.))
                    .text_color(color)
                    .flex_none(),
            )
            .into_any_element(),
    )
}

impl QuillApp {
    /// Context-menu row for AI post summary ("Summarize Post" / "Show Original"),
    /// offered strictly under the same condition as the corner button (`offers_summary`).
    pub(in crate::ui) fn summary_menu_row(
        &self,
        message: &HistoryMessage,
        cx: &mut Context<Self>,
    ) -> Option<super::message_menu_ui::MenuRow> {
        let session = self.session();
        if !offers_summary(message, session) {
            return None;
        }
        let (chat_id, message_id) = (message.chat_id, message.id);
        let look = button_look(session, chat_id, message_id);
        match look {
            ButtonLook::Spinner => Some(super::message_menu_ui::info_row(
                self.menu_look(),
                quill::message_menu::order::SUMMARIZE,
                "menu-summarize-loading",
                Some(gpui_kit::assets::IconName::LoaderCircle),
                tr(keys::Q_SUMMARIZE_POST),
            )),
            ButtonLook::Summarize | ButtonLook::ShowOriginal => {
                let (icon, label) = match look {
                    ButtonLook::ShowOriginal => (
                        gpui_kit::assets::IconName::ChevronsUpDown,
                        tr(keys::TRANSLATE_SHOW_ORIGINAL),
                    ),
                    _ => (
                        gpui_kit::assets::IconName::Sparkles,
                        tr(keys::Q_SUMMARIZE_POST),
                    ),
                };
                Some(super::message_menu_ui::menu_row(
                    quill::message_menu::order::SUMMARIZE,
                    icon,
                    "menu-summarize",
                    label,
                    false,
                    &self.frame.menu.items,
                    cx,
                    move |this, _, cx| {
                        this.press_message_summary(chat_id, message_id, cx);
                        this.close_message_menu();
                        cx.notify();
                    },
                ))
            }
        }
    }

    /// The summary button or the summary strip was pressed.
    pub(in crate::ui) fn press_message_summary(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        let press = match self.live.as_mut() {
            Some(live) => live.driver.press_message_summary(chat_id, message_id),
            None => match self.demo_session.as_deref_mut() {
                Some(session) => Ok(demo_press(session, chat_id, message_id)),
                None => return,
            },
        };
        match press {
            Ok(SummaryPress::NeedsPremium) => self.open_premium_from("summary", cx),
            Ok(SummaryPress::Asked(_) | SummaryPress::Flipped | SummaryPress::StillAsking) => {}
            Err(_) => self.set_note(StatusNote::error(tr(keys::Q_SUMMARIZE_FAILED))),
        }
        cx.notify();
    }

    /// Per tick: summaries whose request is gone fail (their button asks
    /// again), and the open chat's shown summaries follow its translation
    /// language. True when a row may have changed.
    pub(in crate::ui) fn pump_summaries(&mut self) -> bool {
        let Some(live) = self.live.as_mut() else {
            return false;
        };
        let before = live.driver.session.messages.summaries.revision;
        live.driver.session.fail_orphaned_summaries();
        if let Some(chat_id) = live.driver.session.open_chat_id() {
            live.driver.follow_summary_language(chat_id);
        }
        live.driver.session.messages.summaries.revision != before
    }
}

/// The demo session has no TDLib: the first press shows the post's first
/// sentences as its summary, later presses flip as in a live session.
fn demo_press(session: &mut Session, chat_id: ChatId, message_id: MessageId) -> SummaryPress {
    if let Some(press) = session.press_summary(chat_id, message_id, None) {
        return press;
    }
    let text = session
        .loaded_message(chat_id, message_id)
        .and_then(|message| quill::translate::translatable_content(&message.content))
        .map(|(text, _)| demo_summary(text))
        .unwrap_or_default();
    let request = session.begin_summary(chat_id, message_id, None);
    session.finish_summary(request, text, Vec::new());
    SummaryPress::Asked(request)
}

/// A stand-in summary for the demo: each paragraph's first sentence, as a
/// list.
fn demo_summary(text: &str) -> String {
    text.split("\n\n")
        .filter_map(|paragraph| {
            let paragraph = paragraph.trim();
            let end = paragraph
                .find(". ")
                .map_or(paragraph.len(), |at| at.saturating_add(1));
            paragraph.get(..end).filter(|first| !first.is_empty())
        })
        .map(|first| format!("• {first}"))
        .collect::<Vec<_>>()
        .join("\n")
}
