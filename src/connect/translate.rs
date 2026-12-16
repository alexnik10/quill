//! Connect driver: translation (`translateMessageText`, `translateText`,
//! `translateMessageRichMessage`, `translateRichMessage`).
use super::*;
use crate::ids::{ChatId, MessageId, RequestId};
use crate::rich::RichBlock;
use crate::state::{RequestPurpose, RequestRollback};
use crate::state::{TranslateTarget, Translation};
use crate::telegram::envelope::ChatKind;
use crate::telegram::requests::{
    toggle_chat_is_translatable, toggle_supergroup_has_automatic_translation,
    translate_message_rich_message, translate_message_text, translate_rich_message, translate_text,
};
use crate::translate::TranslationTone;

impl<S: JsonSender> ConnectDriver<S> {
    fn translate_guard(&self, chat_id: ChatId, to_language: &str) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() || to_language.trim().is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let is_secret = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }));
        if is_secret {
            return Err(ConnectSendError::InvalidRequest);
        }
        Ok(())
    }

    /// Translate a whole message into `to_language` (the message menu's
    /// Translate and the translated chat view). Does nothing when the
    /// message already has a pending or finished translation into that
    /// language; a failed one is asked for again. Secret chats are refused
    /// (TDLib: "must not be used in secret chats").
    pub fn translate_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        to_language: &str,
    ) -> Result<(), ConnectSendError> {
        if message_id.0 <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.translate_guard(chat_id, to_language)?;
        match self
            .session
            .message_translation(chat_id, message_id, to_language)
        {
            Some(
                Translation::Pending { .. } | Translation::Done { .. } | Translation::DoneRich(_),
            ) => return Ok(()),
            Some(Translation::Failed { .. }) | None => {}
        }
        let extra = self.session.begin_translation(
            TranslateTarget::Message {
                chat_id: chat_id.0,
                message_id: message_id.0,
            },
            to_language,
            Some(chat_id),
        );
        let json = translate_message_text(extra, chat_id, message_id, to_language);
        if let Err(err) = self.sender.send_json(&json) {
            self.session.abandon_translation(extra);
            return Err(err);
        }
        Ok(())
    }

    /// Translate a rich message in history (`translateMessageRichMessage`).
    /// `Neutral` uses the shared `(chat_id, message_id, to_language)` cache
    /// (returns `Ok(None)` when already pending or done); non-neutral tones
    /// return `Ok(Some(request))` and land in `Session::text_translation`.
    pub fn translate_message_rich_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        to_language: &str,
        tone: TranslationTone,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if message_id.0 <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.translate_guard(chat_id, to_language)?;
        if tone == TranslationTone::Neutral {
            match self
                .session
                .message_translation(chat_id, message_id, to_language)
            {
                Some(
                    Translation::Pending { .. }
                    | Translation::Done { .. }
                    | Translation::DoneRich(_),
                ) => return Ok(None),
                Some(Translation::Failed { .. }) | None => {}
            }
        }
        let extra = self.session.begin_translation(
            TranslateTarget::RichMessage {
                chat_id: chat_id.0,
                message_id: message_id.0,
                tone,
            },
            to_language,
            Some(chat_id),
        );
        let json = translate_message_rich_message(extra, chat_id, message_id, to_language, tone);
        if let Err(err) = self.sender.send_json(&json) {
            self.session.abandon_translation(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Translate rich message blocks (`translateRichMessage`) into
    /// `to_language` with `tone`. The returned `RequestId` reads the
    /// `Translation::DoneRich` answer from `Session::text_translation`.
    pub fn translate_rich_message(
        &mut self,
        chat_id: ChatId,
        blocks: &[RichBlock],
        to_language: &str,
        tone: TranslationTone,
    ) -> Result<RequestId, ConnectSendError> {
        self.translate_guard(chat_id, to_language)?;
        let message =
            crate::rich::input_rich_message(blocks).ok_or(ConnectSendError::InvalidRequest)?;
        let extra =
            self.session
                .begin_translation(TranslateTarget::RichDraft, to_language, Some(chat_id));
        let json = translate_rich_message(extra, &message, to_language, tone);
        if let Err(err) = self.sender.send_json(&json) {
            self.session.abandon_translation(extra);
            return Err(err);
        }
        Ok(extra)
    }

    /// Translate a piece of text (a selection) into `to_language`. The
    /// returned request id reads the answer from
    /// `Session::text_translation`.
    pub fn translate_selection(
        &mut self,
        text: &str,
        to_language: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || text.trim().is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .begin_translation(TranslateTarget::Text, to_language, None);
        let json = translate_text(extra, text, to_language);
        if let Err(err) = self.sender.send_json(&json) {
            self.session.abandon_translation(extra);
            return Err(err);
        }
        Ok(extra)
    }
}

impl<S: JsonSender> ConnectDriver<S> {
    /// `toggleChatIsTranslatable`: tdesktop's bar-menu Hide (`false`) and
    /// the toast's Undo (`true`). TDLib answers with
    /// `updateChatIsTranslatable`, which drives the bar; the local flag is
    /// set at once and put back when TDLib refuses. The request is
    /// returned so a surface can settle on its own answer
    /// (`RequestAcks`).
    pub fn toggle_chat_is_translatable(
        &mut self,
        chat_id: ChatId,
        is_translatable: bool,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::ToggleChatIsTranslatable, Some(chat_id));
        if let Err(err) = self.sender.send_json(&toggle_chat_is_translatable(
            extra,
            chat_id,
            is_translatable,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        let previous = self.session.chat_is_translatable(chat_id);
        self.session
            .set_chat_translatable(chat_id.0, is_translatable);
        if let Some(pending) = self.session.requests.pending_mut(extra) {
            pending.rollback = Some(RequestRollback::ChatIsTranslatable {
                chat_id: chat_id.0,
                previous,
                shown: is_translatable,
            });
        }
        Ok(extra)
    }

    /// `toggleSupergroupHasAutomaticTranslation` for a channel; needs
    /// `can_change_info`. Optimistic; a TDLib error (for example a missing
    /// boost level) restores the flag.
    pub fn toggle_auto_translate(
        &mut self,
        chat_id: ChatId,
        enabled: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(supergroup_id) = self.session.chat_supergroup(chat_id) else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if !self.session.chat_can_change_info(chat_id) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::ToggleSupergroupAutoTranslate;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self
            .sender
            .send_json(&toggle_supergroup_has_automatic_translation(
                extra,
                supergroup_id,
                enabled,
            ))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        let previous = self.session.chat_auto_translate(chat_id);
        self.session
            .set_supergroup_auto_translate(supergroup_id, enabled);
        if let Some(pending) = self.session.requests.pending_mut(extra) {
            pending.rollback = Some(RequestRollback::AutoTranslate {
                supergroup_id,
                previous,
                shown: enabled,
            });
        }
        Ok(Some(extra))
    }
}
