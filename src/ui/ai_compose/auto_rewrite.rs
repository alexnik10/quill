//! Send-time auto-rewrite for chats with active `TextCompositionParameters`.
//! Modeled as an explicit per-chat stage (`AutoRewriteStage`) held by `ChatUi`,
//! settled strictly by `RequestId` so switching chats or losing a request
//! never leaves a stuck composer or sends stale text.
use super::session_mut;
use crate::ui::app::QuillApp;
use crate::ui::composer_sends::SendOnce;
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::ai_compose::AiBoxError;
use quill::composer::entities_to_markup;
use quill::ids::{ChatId, RequestId};
use quill::lang::{keys, tr};
use quill::telegram::envelope::ChatKind;

/// Auto-rewrite lifecycle for the open composer slot (`ChatUi::ai_auto_rewrite`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::ui) enum AutoRewriteStage {
    #[default]
    Idle,
    Rewriting {
        request: RequestId,
        chat_id: ChatId,
        original_markup: String,
        once: SendOnce,
        agreed: Option<(i64, i64)>,
    },
}

impl QuillApp {
    /// Intercepts plain-text sends when `chat_id` has active per-chat AI
    /// composition parameters (excluding secret chats and `/bot` commands).
    /// Returns `true` when the send is now awaiting rewrite.
    pub(in crate::ui) fn maybe_start_ai_auto_rewrite(
        &mut self,
        chat_id: ChatId,
        markup: &str,
        once: SendOnce,
        agreed: Option<(i64, i64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(
            once.rewrite,
            crate::ui::composer_sends::RewritePolicy::Bypass
        ) || markup.trim().is_empty()
        {
            return false;
        }
        let plain = quill::composer::parse_format_markup(markup).0;
        if plain.trim_start().starts_with('/') {
            return false;
        }
        if matches!(
            self.chat_ui.ai_auto_rewrite,
            AutoRewriteStage::Rewriting { .. }
        ) {
            return true;
        }
        let Some(request_spec) = self.session().and_then(|session| {
            let is_secret = session
                .chats
                .get(&chat_id.0)
                .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }));
            if is_secret {
                return None;
            }
            session
                .messages
                .ai_compose
                .chat_text_composition_parameters(chat_id)?
                .to_ai_request(markup)
        }) else {
            return false;
        };
        let sent = match self.live.as_mut() {
            Some(live) => live
                .driver
                .ai_auto_rewrite_request(chat_id, &request_spec)
                .ok(),
            None => self.demo_session.as_mut().map(|session| {
                session.request(
                    quill::state::RequestPurpose::Messages(
                        quill::state::MessagesPurpose::AiCompose(
                            quill::state::AiComposePurpose::AutoRewrite { chat_id },
                        ),
                    ),
                    Some(chat_id),
                )
            }),
        };
        let Some(request) = sent else {
            self.ai_compose_error_toast(&AiBoxError::Other(String::new()), window, cx);
            return false;
        };
        self.chat_ui.ai_auto_rewrite = AutoRewriteStage::Rewriting {
            request,
            chat_id,
            original_markup: markup.to_string(),
            once,
            agreed,
        };
        self.set_note(StatusNote::silent(tr(keys::Q_AI_COMPOSE_AUTO_REWRITING)));
        cx.notify();
        true
    }

    /// Polls `auto_rewrite_answers` in window upkeep and finishes the pending
    /// send when its `RequestId` settles (or preserves draft on failure).
    pub(super) fn settle_ai_auto_rewrite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let AutoRewriteStage::Rewriting {
            request,
            chat_id,
            original_markup,
            once,
            agreed,
        } = self.chat_ui.ai_auto_rewrite.clone()
        else {
            return;
        };
        let answer = session_mut(self).and_then(|session| {
            session
                .messages
                .ai_compose
                .auto_rewrite_answers
                .take(request)
        });
        let Some(outcome) = answer else {
            let lost = self
                .session()
                .is_some_and(|session| session.requests.get(request).is_none());
            if lost {
                self.chat_ui.ai_auto_rewrite = AutoRewriteStage::Idle;
                self.ai_compose_error_toast(&AiBoxError::Other(String::new()), window, cx);
                cx.notify();
            }
            return;
        };
        self.chat_ui.ai_auto_rewrite = AutoRewriteStage::Idle;
        if self.open_chat_id() != Some(chat_id) {
            return;
        }
        match outcome {
            Ok(result) if !result.text.trim().is_empty() => {
                if self.composer_markup(cx) != original_markup {
                    return;
                }
                let rewritten = entities_to_markup(&result.text, &result.entities);
                self.submit_composer_agreed(
                    rewritten,
                    SendOnce {
                        rewrite: crate::ui::composer_sends::RewritePolicy::Bypass,
                        ..once
                    },
                    agreed,
                    window,
                    cx,
                );
            }
            Ok(_) => {
                self.ai_compose_error_toast(&AiBoxError::Other(String::new()), window, cx);
            }
            Err(error) => {
                self.ai_compose_error_toast(&error, window, cx);
            }
        }
        cx.notify();
    }
}
