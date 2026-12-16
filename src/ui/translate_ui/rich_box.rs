//! Translate dialog body & rich message translation helpers
//! (`translateRichMessage`, `translateMessageRichMessage`) with tone switching
//! (`Neutral` / `Formal` / `Casual`). Moved out of `translate_ui/mod.rs` to
//! keep every file under 1000 lines.
use super::dialog_state::{TranslateAsk, TranslateBox, TranslateStage};
use super::{LONG_ORIGINAL, ORIGINAL_LINES, TranslateSource};
use crate::ui::app::QuillApp;
use crate::ui::message_text::{message_rich_block, rich_text_line};
use crate::ui::shell::DialogKind;
use crate::ui::status_note::StatusNote;
use crate::ui::user_error::user_error_for;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::rich::RichDraft;
use quill::state::{HistoryMessage, Translation};
use quill::telegram::envelope::{ChatKind, MessageContent, RichMessageContent, effective_content};
use quill::text::TextEntity;
use quill::translate::{
    TranslationTone, language_name, translatable_content, translatable_message_text,
};
use std::collections::HashMap;

fn tone_label(tone: TranslationTone) -> &'static str {
    match tone {
        TranslationTone::Neutral => tr(keys::AI_COMPOSE_STYLE_NEUTRAL),
        TranslationTone::Formal => tr(keys::Q_TRANSLATE_TONE_FORMAL),
        TranslationTone::Casual => tr(keys::Q_TRANSLATE_TONE_CASUAL),
    }
}

impl QuillApp {
    /// Whether the message context menu should offer Translate for `message`
    /// (supports both text/caption and `MessageContent::RichMessage`).
    pub(in crate::ui) fn message_can_translate(
        &self,
        chat_id: ChatId,
        message: &HistoryMessage,
    ) -> bool {
        if message.id.0 <= 0 {
            return false;
        }
        let already_translated = self.session().is_some_and(|s| {
            s.chat_translated_to(chat_id).is_some_and(|to| {
                matches!(
                    s.message_translation(chat_id, message.id, to),
                    Some(Translation::Done { .. } | Translation::DoneRich(_))
                )
            })
        });
        if already_translated {
            return false;
        }
        translatable_message_text(effective_content(
            &message.content,
            message.ephemeral.as_ref(),
        ))
        .is_some_and(|text| self.translate_menu_offered(chat_id, &text))
    }

    /// Rich editor "Translate" button (`translateRichMessage`).
    pub(in crate::ui) fn open_translate_rich_draft(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat_id) = self.open_chat_id() else {
            return;
        };
        let secret = self.session().is_some_and(|s| {
            s.chats
                .get(&chat_id.0)
                .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }))
        });
        if secret {
            self.set_note(StatusNote::info(tr(keys::Q_CHAT_AI_TOOLS_UNAVAILABLE_HERE)));
            cx.notify();
            return;
        }
        let markup = self.composer_markup(cx);
        let blocks = quill::rich::preview_blocks(&markup);
        if quill::rich::input_rich_message(&blocks).is_none() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_CHAT_TYPE_SOMETHING_FIRST_THE_AI,
            )));
            cx.notify();
            return;
        }
        let rich = RichMessageContent {
            blocks,
            is_full: true,
            quote_texts: Default::default(),
        };
        let to = self.translate_target(chat_id);
        self.new_translate_dialog(
            TranslateStage::Box(TranslateBox::new(TranslateSource::RichDraft {
                chat_id,
                rich,
            })),
            to,
            window,
            cx,
        );
        self.request_dialog_translation(cx);
        cx.notify();
    }

    /// Ask TDLib to translate what the box shows into its language (and tone
    /// for rich messages/drafts).
    pub(super) fn request_dialog_translation(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.screen.translate.dialog.as_mut() else {
            return;
        };
        let to = dialog.to;
        let Some(shown) = dialog.current_box_mut() else {
            return;
        };
        let tone = shown.tone;
        match shown.source.clone() {
            TranslateSource::Message {
                chat_id,
                message_id,
                ..
            } => {
                shown.ask = TranslateAsk::Idle;
                if let Some(live) = self.live.as_mut()
                    && let Err(err) = live.driver.translate_message(chat_id, message_id, to)
                {
                    shown.ask = TranslateAsk::Refused;
                    self.set_note(StatusNote::error(user_error_for(
                        keys::Q_NOTES_FAILED_TRANSLATE,
                        &err,
                    )));
                }
            }
            TranslateSource::Selection { text, .. } => {
                if let Some(live) = self.live.as_mut() {
                    if let TranslateAsk::Job(old) = shown.ask {
                        live.driver.session.drop_text_translation(old);
                    }
                    match live.driver.translate_selection(&text, to) {
                        Ok(job) => shown.ask = TranslateAsk::Job(job),
                        Err(err) => {
                            shown.ask = TranslateAsk::Refused;
                            self.set_note(StatusNote::error(user_error_for(
                                keys::Q_NOTES_FAILED_TRANSLATE,
                                &err,
                            )));
                        }
                    }
                }
            }
            TranslateSource::RichMessage {
                chat_id,
                message_id,
                ..
            } => {
                if let Some(live) = self.live.as_mut() {
                    if let TranslateAsk::Job(old) = shown.ask {
                        live.driver.session.drop_text_translation(old);
                    }
                    shown.ask = TranslateAsk::Idle;
                    match live
                        .driver
                        .translate_message_rich_message(chat_id, message_id, to, tone)
                    {
                        Ok(Some(job)) if tone != TranslationTone::Neutral => {
                            shown.ask = TranslateAsk::Job(job);
                        }
                        Ok(_) => {}
                        Err(err) => {
                            shown.ask = TranslateAsk::Refused;
                            self.set_note(StatusNote::error(user_error_for(
                                keys::Q_NOTES_FAILED_TRANSLATE,
                                &err,
                            )));
                        }
                    }
                }
            }
            TranslateSource::RichDraft { chat_id, rich } => {
                if let Some(live) = self.live.as_mut() {
                    if let TranslateAsk::Job(old) = shown.ask {
                        live.driver.session.drop_text_translation(old);
                    }
                    match live
                        .driver
                        .translate_rich_message(chat_id, &rich.blocks, to, tone)
                    {
                        Ok(job) => shown.ask = TranslateAsk::Job(job),
                        Err(err) => {
                            shown.ask = TranslateAsk::Refused;
                            self.set_note(StatusNote::error(user_error_for(
                                keys::Q_NOTES_FAILED_TRANSLATE,
                                &err,
                            )));
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    pub(super) fn set_translate_tone(&mut self, tone: TranslationTone, cx: &mut Context<Self>) {
        let Some(dialog) = self.translate.dialog.as_mut() else {
            return;
        };
        let Some(shown) = dialog.current_box_mut() else {
            return;
        };
        if shown.tone == tone {
            return;
        }
        shown.tone = tone;
        self.request_dialog_translation(cx);
    }

    /// The translation the box shows right now.
    pub(super) fn dialog_translation(&self) -> Option<Translation> {
        let dialog = self.translate.dialog.as_ref()?;
        let session = self.session()?;
        let shown = dialog.current_box()?;
        if shown.ask == TranslateAsk::Refused {
            return Some(Translation::failed(String::new()));
        }
        match &shown.source {
            TranslateSource::Message {
                chat_id,
                message_id,
                ..
            } => session
                .message_translation(*chat_id, *message_id, dialog.to)
                .cloned(),
            TranslateSource::Selection { .. } | TranslateSource::RichDraft { .. } => {
                match shown.ask {
                    TranslateAsk::Job(job) => session.text_translation(job).cloned(),
                    TranslateAsk::Idle | TranslateAsk::Refused => None,
                }
            }
            TranslateSource::RichMessage {
                chat_id,
                message_id,
                ..
            } => {
                if shown.tone == TranslationTone::Neutral {
                    session
                        .message_translation(*chat_id, *message_id, dialog.to)
                        .cloned()
                } else {
                    match shown.ask {
                        TranslateAsk::Job(job) => session.text_translation(job).cloned(),
                        TranslateAsk::Idle | TranslateAsk::Refused => None,
                    }
                }
            }
        }
    }

    pub(super) fn apply_translated_rich_draft(
        &mut self,
        source_chat_id: ChatId,
        translated: &RichMessageContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let markup = RichDraft::from_message(&translated.blocks)
            .map(|draft| draft.markup())
            .unwrap_or_else(|| translated.copy_text());
        if self.chat_ui.rich.editor_open() && self.open_chat_id() == Some(source_chat_id) {
            self.set_composer_markup(&markup, window, cx);
            self.set_note(StatusNote::info(tr(keys::Q_TRANSLATE_RICH_UPDATED)));
        }
        self.close_translate_dialog(cx);
        self.close_kit_dialog_if_done(DialogKind::Translate, window, cx);
        cx.notify();
    }

    pub(in crate::ui) fn open_translate_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self
            .session()
            .and_then(|s| s.histories.get(&chat_id.0))
            .and_then(|h| h.messages.get(&message_id.0))
            .and_then(|m| {
                let effective = effective_content(&m.content, m.ephemeral.as_ref());
                match effective {
                    MessageContent::RichMessage(rich) => {
                        let text = rich.copy_text();
                        (!text.trim().is_empty()).then(|| TranslateSource::RichMessage {
                            chat_id,
                            message_id,
                            rich: rich.clone(),
                        })
                    }
                    _ => translatable_content(effective).map(|(text, entities)| {
                        TranslateSource::Message {
                            chat_id,
                            message_id,
                            text: text.to_string(),
                            entities: entities.to_vec(),
                        }
                    }),
                }
            });
        let Some(source) = source else {
            return;
        };
        let to = self.translate_target(chat_id);
        self.new_translate_dialog(
            TranslateStage::Box(TranslateBox::new(source)),
            to,
            window,
            cx,
        );
        self.request_dialog_translation(cx);
        cx.notify();
    }

    pub(super) fn translate_box_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = self.translate.dialog.as_ref() else {
            return div().into_any_element();
        };
        let TranslateStage::Box(shown) = &dialog.stage else {
            return div().into_any_element();
        };
        match &shown.source {
            TranslateSource::Message {
                chat_id,
                text,
                entities,
                ..
            } => self.translate_text_box_body(
                *chat_id,
                text,
                entities,
                dialog.to,
                shown.expanded,
                cx,
            ),
            TranslateSource::Selection { chat_id, text } => {
                self.translate_text_box_body(*chat_id, text, &[], dialog.to, shown.expanded, cx)
            }
            TranslateSource::RichMessage {
                chat_id,
                message_id,
                rich,
            } => self.translate_rich_box_body(
                *chat_id,
                Some(*message_id),
                rich,
                false,
                dialog.to,
                shown.tone,
                shown.expanded,
                cx,
            ),
            TranslateSource::RichDraft { chat_id, rich } => self.translate_rich_box_body(
                *chat_id,
                None,
                rich,
                true,
                dialog.to,
                shown.tone,
                shown.expanded,
                cx,
            ),
        }
    }

    fn translate_text_box_body(
        &self,
        chat_id: ChatId,
        original: &str,
        entities: &[TextEntity],
        to: &'static str,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let font = self.msg_font();
        let theme = cx.theme();
        let (muted, border, primary) = (theme.muted_foreground, theme.border, theme.primary);
        let copy_blocked = self
            .session()
            .is_some_and(|s| s.chat_has_protected_content(chat_id));
        let long = original.chars().count() > LONG_ORIGINAL || original.contains('\n');
        let collapsed = long && !expanded;
        let seen = crate::ui::message_text::revealed::Revealed::default();
        let no_emoji = HashMap::new();

        let mut original_box =
            div()
                .id("translate-original")
                .w_full()
                .min_w_0()
                .child(rich_text_line(
                    original,
                    entities,
                    (0, 1),
                    false,
                    &seen,
                    font,
                    &no_emoji,
                    cx,
                ));
        if collapsed {
            original_box = original_box
                .max_h(font * (ORIGINAL_LINES * 1.5))
                .overflow_hidden();
        }
        let original_row = self.translate_original_wrapper(original_box, collapsed, primary, cx);
        let translation = self.dialog_translation();
        let copy_text = match &translation {
            Some(Translation::Done { text, .. }) if !copy_blocked => Some(text.clone()),
            _ => None,
        };
        let heading = self.translate_heading(to, copy_text, None, primary, cx);
        let result = match translation {
            Some(Translation::Done { text, entities }) => div()
                .id("translate-result")
                .w_full()
                .min_w_0()
                .child(rich_text_line(
                    &text,
                    &entities,
                    (0, 2),
                    false,
                    &seen,
                    font,
                    &no_emoji,
                    cx,
                ))
                .into_any_element(),
            Some(Translation::Failed { .. }) => div()
                .id("translate-failed")
                .italic()
                .text_sm()
                .text_color(muted)
                .child(tr(keys::TRANSLATE_BOX_ERROR))
                .into_any_element(),
            _ => translate_skeleton(original.chars().count(), border),
        };
        v_flex()
            .gap_3()
            .child(original_row)
            .child(div().h(px(1.)).w_full().bg(border))
            .child(heading)
            .child(result)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn translate_rich_box_body(
        &self,
        chat_id: ChatId,
        message_id: Option<MessageId>,
        original: &RichMessageContent,
        is_draft: bool,
        to: &'static str,
        tone: TranslationTone,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let font = self.msg_font();
        let theme = cx.theme();
        let (muted, border, primary) = (theme.muted_foreground, theme.border, theme.primary);
        let copy_blocked = self
            .session()
            .is_some_and(|s| s.chat_has_protected_content(chat_id));
        let plain = original.copy_text();
        let long = plain.chars().count() > LONG_ORIGINAL
            || plain.contains('\n')
            || original.blocks.len() > 2;
        let collapsed = long && !expanded;
        let seen = crate::ui::message_text::revealed::Revealed::default();
        let msg_id = message_id.unwrap_or(MessageId(0));

        let mut original_box =
            div()
                .id("translate-original")
                .w_full()
                .min_w_0()
                .child(message_rich_block(
                    (chat_id.0, 1),
                    chat_id,
                    msg_id,
                    original,
                    &seen,
                    false,
                    font,
                    cx,
                ));
        if collapsed {
            original_box = original_box
                .max_h(font * (ORIGINAL_LINES * 1.8))
                .overflow_hidden();
        }
        let original_row = self.translate_original_wrapper(original_box, collapsed, primary, cx);

        let translation = self.dialog_translation();
        let done_rich = match &translation {
            Some(Translation::DoneRich(rich)) => Some(rich.clone()),
            _ => None,
        };
        let copy_text = done_rich
            .as_ref()
            .filter(|_| !copy_blocked)
            .map(RichMessageContent::copy_text)
            .filter(|t| !t.trim().is_empty());
        let apply_rich = if is_draft {
            done_rich.clone().map(|rich| (chat_id, rich))
        } else {
            None
        };
        let heading = self.translate_heading(to, copy_text, apply_rich, primary, cx);
        let tone_row = h_flex()
            .id("translate-rich-tones")
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(TranslationTone::ALL.into_iter().map(|candidate| {
                let selected = tone == candidate;
                let tag = candidate.as_tdlib();
                Button::new(SharedString::from(format!("translate-tone-{tag}")))
                    .small()
                    .rounded(px(999.))
                    .map(|btn| {
                        if selected {
                            btn.primary()
                        } else {
                            btn.outline()
                        }
                    })
                    .label(tone_label(candidate))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_translate_tone(candidate, cx);
                    }))
            }));

        let result: AnyElement = match translation {
            Some(Translation::DoneRich(translated)) => div()
                .id("translate-result")
                .debug_selector(|| "translate-result".into())
                .w_full()
                .min_w_0()
                .child(message_rich_block(
                    (chat_id.0, 2),
                    chat_id,
                    msg_id,
                    &translated,
                    &seen,
                    false,
                    font,
                    cx,
                ))
                .into_any_element(),
            Some(Translation::Done { text, entities }) => {
                let no_emoji = HashMap::new();
                div()
                    .id("translate-result")
                    .debug_selector(|| "translate-result".into())
                    .w_full()
                    .min_w_0()
                    .child(rich_text_line(
                        &text,
                        &entities,
                        (0, 2),
                        false,
                        &seen,
                        font,
                        &no_emoji,
                        cx,
                    ))
                    .into_any_element()
            }
            Some(Translation::Failed { .. }) => div()
                .id("translate-failed")
                .italic()
                .text_sm()
                .text_color(muted)
                .child(tr(keys::TRANSLATE_BOX_ERROR))
                .into_any_element(),
            Some(Translation::Pending { .. }) | None => {
                translate_skeleton(plain.chars().count(), border)
            }
        };
        v_flex()
            .gap_3()
            .child(original_row)
            .child(div().h(px(1.)).w_full().bg(border))
            .child(heading)
            .child(tone_row)
            .child(result)
            .into_any_element()
    }

    fn translate_original_wrapper(
        &self,
        original_box: Stateful<Div>,
        collapsed: bool,
        primary: Hsla,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .items_start()
            .gap_2()
            .child(div().flex_1().min_w_0().child(original_box))
            .when(collapsed, |row| {
                row.child(
                    Button::new("translate-show-original")
                        .label(tr(keys::Q_MISC_SHOW))
                        .ghost()
                        .small()
                        .text_color(primary)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(dialog) = this.translate.dialog.as_mut()
                                && let TranslateStage::Box(shown) = &mut dialog.stage
                            {
                                shown.expanded = true;
                            }
                            cx.notify();
                        })),
                )
            })
    }

    fn translate_heading(
        &self,
        to: &'static str,
        copy_text: Option<String>,
        apply_rich: Option<(ChatId, RichMessageContent)>,
        primary: Hsla,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .font_semibold()
                    .text_sm()
                    .text_color(primary)
                    .child(language_name(to)),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .when_some(apply_rich, |row, (source_chat_id, translated)| {
                        row.child(
                            Button::new("translate-apply-rich")
                                .label(tr(keys::AI_COMPOSE_APPLY))
                                .primary()
                                .small()
                                .rounded(px(999.))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_translated_rich_draft(
                                        source_chat_id,
                                        &translated,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    })
                    .when_some(copy_text, |row, text| {
                        row.child(
                            Button::new("translate-copy")
                                .icon(IconName::Copy)
                                .ghost()
                                .small()
                                .accessibility_label(tr(keys::Q_MISC_COPY_TRANSLATION))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                                    this.set_note(StatusNote::info(tr(
                                        keys::Q_MISC_TRANSLATION_COPIED,
                                    )));
                                    cx.notify();
                                })),
                        )
                    }),
            )
    }
}

fn translate_skeleton(chars: usize, border: Hsla) -> AnyElement {
    let lines = (chars / 40 + 1).clamp(1, 3);
    div()
        .id("translate-loading")
        .flex()
        .flex_col()
        .gap_1p5()
        .children((0..lines).map(|line| {
            div()
                .h(px(10.))
                .w(relative(if line + 1 == lines && lines > 1 {
                    0.55
                } else {
                    1.
                }))
                .rounded_md()
                .bg(border)
        }))
        .into_any_element()
}
