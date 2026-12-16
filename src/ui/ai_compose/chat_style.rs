//! Per-chat AI composition parameters ("Always use in this chat"), Find
//! Style lookup (`searchTextCompositionStyle`), and voice/video note
//! speech-recognition AI cleanup handlers.
use super::pill_radius;
use crate::ui::ai_compose_state::AiComposeView;
use crate::ui::app::QuillApp;
use crate::ui::shell::DialogKind;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ai_compose::{AiBoxError, AiComposeBox, TextCompositionParameters};
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr, tr_with};
use quill::state::{ChatParamsOutcome, Session};
use quill::telegram::envelope::ChatKind;

/// Extracts a style slug from either a bare slug (`pirate`), a
/// `t.me/addstyle/<slug>` URL, or `tg://addstyle?slug=<slug>`.
pub(super) fn parse_style_query(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((_, query)) = trimmed.split_once("tg://addstyle?") {
        for pair in query.split('&') {
            if let Some(slug) = pair.strip_prefix("slug=") {
                let slug = slug.split('#').next().unwrap_or_default().trim();
                if !slug.is_empty() && !slug.contains(char::is_whitespace) {
                    return Some(slug.to_string());
                }
            }
        }
        return None;
    }
    if let Some((_, rest)) = trimmed.split_once("addstyle/") {
        let slug = rest
            .split(['?', '#', '/'])
            .next()
            .unwrap_or_default()
            .trim();
        return (!slug.is_empty() && !slug.contains(char::is_whitespace)).then(|| slug.to_string());
    }
    (!trimmed.contains(char::is_whitespace) && !trimmed.contains('/')).then(|| trimmed.to_string())
}

fn chat_is_secret(session: &Session, chat_id: ChatId) -> bool {
    session
        .chats
        .get(&chat_id.0)
        .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }))
}

impl QuillApp {
    /// "Always use in this chat" switch inside the AI Editor card (tdesktop
    /// `ComposeAiChatStyle`). Strictly hidden in Secret Chats.
    pub(super) fn ai_compose_chat_style_row(
        &self,
        ai: &AiComposeBox,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.ai_compose.open.as_ref()?;
        let chat_id = open.conversation.chat_id;
        let session = self.session()?;
        if chat_is_secret(session, chat_id) {
            return None;
        }
        let active = session
            .messages
            .ai_compose
            .chat_text_composition_parameters(chat_id)
            .cloned();
        let box_params = TextCompositionParameters::from_box(ai);
        let displayed = box_params.as_ref().or(active.as_ref())?;
        let checked = active.is_some();
        let styles = &session.messages.ai_compose.styles;
        let summary = displayed.summary_label(styles);
        let subtitle = tr_with(keys::AI_COMPOSE_CHAT_STYLE_SUBTITLE, &[("style", &summary)]);
        let toggle_target = if checked { None } else { box_params };
        let theme = cx.theme();
        let (surface, border, muted, fg) = (
            theme.secondary,
            theme.border,
            theme.muted_foreground,
            theme.foreground,
        );

        Some(
            v_flex()
                .gap_1p5()
                .child(
                    h_flex()
                        .id("ai-compose-chat-style")
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .border_1()
                        .border_color(border)
                        .bg(surface.opacity(0.45))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_medium()
                                        .text_color(fg)
                                        .child(tr(keys::AI_COMPOSE_CHAT_STYLE_TITLE)),
                                )
                                .child(div().text_xs().text_color(muted).child(subtitle)),
                        )
                        .child(
                            Switch::new("ai-chat-style-switch")
                                .checked(checked)
                                .accessibility_label(tr(keys::AI_COMPOSE_CHAT_STYLE_TITLE))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let is_premium =
                                        this.session().is_some_and(Session::my_is_premium);
                                    if toggle_target.is_some() && !is_premium {
                                        this.close_ai_compose(cx);
                                        this.close_kit_dialog_if_done(
                                            DialogKind::AiCompose,
                                            window,
                                            cx,
                                        );
                                        this.open_premium_at(
                                            quill::premium_hub::PremiumFeature::TextComposition,
                                            cx,
                                        );
                                        return;
                                    }
                                    this.save_chat_ai_style(chat_id, toggle_target.as_ref(), cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .px_1()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::AI_COMPOSE_CHAT_STYLE_ABOUT)),
                )
                .into_any_element(),
        )
    }

    /// Saves or clears (`None`) `textCompositionParameters` for `chat_id`.
    pub(in crate::ui) fn save_chat_ai_style(
        &mut self,
        chat_id: ChatId,
        params: Option<&TextCompositionParameters>,
        cx: &mut Context<Self>,
    ) {
        if self
            .session()
            .is_some_and(|session| chat_is_secret(session, chat_id))
        {
            self.set_note(StatusNote::info(tr(keys::Q_CHAT_AI_TOOLS_UNAVAILABLE_HERE)));
            cx.notify();
            return;
        }
        let normalized = params.and_then(TextCompositionParameters::normalized);
        if let Some(live) = self.live.as_mut() {
            match live
                .driver
                .set_chat_text_composition_parameters(chat_id, normalized.as_ref())
            {
                Ok(request) => {
                    self.ai_compose.chat_params_write = Some(request);
                }
                Err(_) => {
                    self.set_note(StatusNote::error(tr(keys::AI_COMPOSE_ERROR)));
                }
            }
        } else if let Some(demo) = self.demo_session.as_mut() {
            demo.messages
                .ai_compose
                .apply_chat_params_update(chat_id.0, normalized);
        }
        cx.notify();
    }

    /// When "Always use in this chat" is already ON and the user switches
    /// tabs, style, language, or emojify in the AI Editor, push the updated
    /// parameters to TDLib automatically (matching tdesktop).
    pub(super) fn sync_active_chat_ai_style(&mut self, cx: &mut Context<Self>) {
        let Some((chat_id, next)) = self.ai_compose.open.as_ref().and_then(|open| {
            let chat_id = open.conversation.chat_id;
            let current = self
                .session()?
                .messages
                .ai_compose
                .chat_text_composition_parameters(chat_id)?;
            let next = TextCompositionParameters::from_box(&open.ai)?;
            (&next != current).then_some((chat_id, next))
        }) else {
            return;
        };
        self.save_chat_ai_style(chat_id, Some(&next), cx);
    }

    /// Drains settled `setChatTextCompositionParameters` responses matching our
    /// in-flight request id.
    pub(super) fn ai_chat_params_upkeep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self.ai_compose.chat_params_write else {
            return;
        };
        let answer = super::session_mut(self).and_then(|session| {
            session
                .messages
                .ai_compose
                .chat_params_answers
                .take(request)
        });
        let Some(outcome) = answer else {
            let lost = self
                .session()
                .is_some_and(|session| session.requests.get(request).is_none());
            if lost {
                self.ai_compose.chat_params_write = None;
            }
            return;
        };
        self.ai_compose.chat_params_write = None;
        if let ChatParamsOutcome::Failed(error) = outcome {
            self.ai_compose_error_toast(&error, window, cx);
        }
        cx.notify();
    }

    /// Drains queued `fixRecognizedTextWithAi` notices (e.g. `FloodPremium`)
    /// so the user gets an informative Premium toast without losing text.
    pub(super) fn ai_transcript_notices_upkeep(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let notices = super::session_mut(self)
            .map(|session| session.messages.ai_compose.take_transcript_notices())
            .unwrap_or_default();
        for notice in notices {
            if notice.error == AiBoxError::FloodPremium {
                self.ai_compose_error_toast(&AiBoxError::FloodPremium, window, cx);
                self.set_note(StatusNote::info(tr(
                    keys::Q_AI_COMPOSE_SPEECH_FLOOD_PREMIUM,
                )));
            }
        }
    }

    /// Sub-view of the AI Editor for searching a custom style by slug or
    /// `t.me/addstyle/<slug>` link (`searchTextCompositionStyle`).
    pub(super) fn ai_compose_find_style_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(tr(keys::Q_AI_COMPOSE_FIND_STYLE)),
            )
            .child(
                Textarea::new(&self.ai_compose.style_search)
                    .aria_label(tr(keys::Q_AI_COMPOSE_FIND_STYLE_PLACEHOLDER))
                    .h(px(38.)),
            )
            .into_any_element()
    }

    pub(super) fn ai_compose_find_style_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let valid = parse_style_query(&self.ai_compose.style_search.read(cx).value()).is_some();
        h_flex()
            .w_full()
            .justify_between()
            .gap_2()
            .child(
                Button::new("ai-style-find-cancel")
                    .ghost()
                    .label(tr(keys::CANCEL))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_ai_compose_view(AiComposeView::card(), cx);
                    })),
            )
            .child(
                Button::new("ai-style-find-submit")
                    .primary()
                    .rounded(pill_radius())
                    .label(tr(keys::Q_MISC_SEARCH))
                    .disabled(!valid)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let raw = this.ai_compose.style_search.read(cx).value().to_string();
                        let Some(slug) = parse_style_query(&raw) else {
                            return;
                        };
                        this.close_ai_compose(cx);
                        this.close_kit_dialog_if_done(DialogKind::AiCompose, window, cx);
                        this.open_ai_style_preview(slug, window, cx);
                    })),
            )
            .into_any_element()
    }

    /// Composer option chip showing the active per-chat AI rewrite style.
    #[inline(never)]
    pub(in crate::ui) fn ai_chat_style_option_chip(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.chat_ui.is_editing() || self.chat_ui.rich.editor_open() {
            return None;
        }
        let chat_id = self.open_chat_id()?;
        let session = self.session()?;
        if chat_is_secret(session, chat_id) {
            return None;
        }
        let params = session
            .messages
            .ai_compose
            .chat_text_composition_parameters(chat_id)?;
        let label = params.summary_label(&session.messages.ai_compose.styles);
        Some(
            crate::ui::composer::option_chip("chip-ai-style", label.clone(), cx)
                .role(gpui_kit::Role::Button)
                .aria_label(label)
                .debug_selector(|| "chip-ai-style".into())
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_ai_compose(window, cx);
                }))
                .child(
                    Button::new("chip-ai-style-clear")
                        .icon(IconName::X)
                        .xsmall()
                        .ghost()
                        .accessibility_label(tr(keys::AI_COMPOSE_AUTO_REWRITE_TURN_OFF))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.clear_chat_ai_style(chat_id, cx);
                        })),
                )
                .into_any_element(),
        )
    }

    pub(in crate::ui) fn clear_chat_ai_style(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        self.save_chat_ai_style(chat_id, None, cx);
        self.set_note(StatusNote::info(tr(keys::AI_COMPOSE_AUTO_REWRITE_OFF)));
        cx.notify();
    }

    /// Sends `fixRecognizedTextWithAi` for a voice/video note transcript.
    /// Strictly refused in Secret Chats.
    pub(in crate::ui) fn request_transcript_ai_fix(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        original: String,
        cx: &mut Context<Self>,
    ) {
        if self
            .session()
            .is_some_and(|session| chat_is_secret(session, chat_id))
        {
            self.set_note(StatusNote::info(tr(keys::Q_CHAT_AI_TOOLS_UNAVAILABLE_HERE)));
            cx.notify();
            return;
        }
        if let Some(live) = self.live.as_mut() {
            match live
                .driver
                .fix_recognized_text_with_ai(chat_id, message_id, &original)
            {
                Ok(_) => {
                    self.set_note(StatusNote::silent(tr(keys::Q_AI_COMPOSE_SPEECH_CLEANING)));
                }
                Err(_) => {
                    self.set_note(StatusNote::error(tr(
                        keys::Q_AI_COMPOSE_SPEECH_CLEANUP_FAILED,
                    )));
                }
            }
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_CHAT_NO_LIVE_CONNECTION)));
        }
        cx.notify();
    }

    /// Toggles a cleaned voice/video transcript between AI-cleaned and original.
    pub(in crate::ui) fn toggle_transcript_ai_view(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = super::session_mut(self) {
            session
                .messages
                .ai_compose
                .toggle_transcript_fix_view(chat_id, message_id);
        }
        cx.notify();
    }

    /// Convenience helper for toast rendering from non-`ai_compose` callers.
    pub(in crate::ui) fn push_ai_compose_flood_toast(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let toast = self.ai_compose_flood_toast(cx);
        cx.defer_in(window, move |_, window, cx| {
            window.push_notification(toast, cx);
        });
    }
}
