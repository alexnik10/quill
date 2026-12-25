//! Per-chat AI text composition parameters (`chat.text_composition_parameters`,
//! `setChatTextCompositionParameters`, `updateChatTextCompositionParameters`)
//! and speech-recognition AI transcript cleanup (`fixRecognizedTextWithAi`).
//! Every in-flight stage carries its `RequestId` directly and settles strictly
//! when that request answers or fails.
use super::ai_compose::AiComposeState;
use crate::ai_compose::{AiBoxError, TextCompositionParameters};
use crate::ids::{ChatId, ChatMessage, MessageId, RequestId};
use crate::telegram::envelope::{MessageContent, SpeechRecognition};
use crate::text::TextEntity;

const TRANSCRIPT_NOTICES_KEPT: usize = 8;

/// An active or pending write of per-chat default AI composition parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ChatParamsWrite {
    #[default]
    Idle,
    /// Optimistically showing `target` while `setChatTextCompositionParameters`
    /// is out as `request`.
    Saving {
        request: RequestId,
        target: Option<TextCompositionParameters>,
    },
}

/// Server-confirmed per-chat parameters alongside any pending write.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatParamsEntry {
    pub active: Option<TextCompositionParameters>,
    pub write: ChatParamsWrite,
}

impl ChatParamsEntry {
    pub fn effective(&self) -> Option<&TextCompositionParameters> {
        match &self.write {
            ChatParamsWrite::Saving { target, .. } => target.as_ref(),
            ChatParamsWrite::Idle => self.active.as_ref(),
        }
    }
}

/// Outcome of a `setChatTextCompositionParameters` request, settled strictly by
/// its `RequestId`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatParamsOutcome {
    Saved(Option<TextCompositionParameters>),
    Failed(AiBoxError),
}

/// Which version of a fixed transcript is currently shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptView {
    Cleaned,
    Original,
}

/// Per-message state of `fixRecognizedTextWithAi` on a voice/video note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscriptFixStage {
    Fixing {
        request: RequestId,
        original: String,
    },
    Fixed {
        original: String,
        cleaned: String,
        entities: Vec<TextEntity>,
        view: TranscriptView,
    },
    Failed {
        original: String,
        error: AiBoxError,
    },
}

impl TranscriptFixStage {
    pub fn is_fixing(&self) -> bool {
        matches!(self, Self::Fixing { .. })
    }

    pub fn request_id(&self) -> Option<RequestId> {
        match self {
            Self::Fixing { request, .. } => Some(*request),
            Self::Fixed { .. } | Self::Failed { .. } => None,
        }
    }

    pub fn original(&self) -> &str {
        match self {
            Self::Fixing { original, .. }
            | Self::Fixed { original, .. }
            | Self::Failed { original, .. } => original,
        }
    }
}

/// Notice emitted when `fixRecognizedTextWithAi` fails for a message so the UI
/// can open a toast (including the `FloodPremium` toast) without corrupting the
/// transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptFixNotice {
    pub chat_id: ChatId,
    pub message_id: MessageId,
    pub error: AiBoxError,
}

impl AiComposeState {
    /// Effective AI composition parameters for `chat_id` (optimistic target
    /// while a write is in flight, else server-confirmed).
    pub fn chat_text_composition_parameters(
        &self,
        chat_id: ChatId,
    ) -> Option<&TextCompositionParameters> {
        self.chat_params
            .get(&chat_id.0)
            .and_then(ChatParamsEntry::effective)
    }

    /// Server pushed `chat.text_composition_parameters` or
    /// `updateChatTextCompositionParameters`.
    pub fn apply_chat_params_update(
        &mut self,
        chat_id: i64,
        params: Option<TextCompositionParameters>,
    ) {
        let normalized = params.and_then(|p| p.normalized());
        let entry = self.chat_params.entry(chat_id).or_default();
        if entry.active != normalized {
            entry.active = normalized;
            self.chat_params_revision = self.chat_params_revision.wrapping_add(1);
        }
    }

    /// Record an in-flight `setChatTextCompositionParameters` write.
    pub(crate) fn begin_chat_params_write(
        &mut self,
        chat_id: ChatId,
        request: RequestId,
        target: Option<TextCompositionParameters>,
    ) {
        let target = target.and_then(|p| p.normalized());
        let entry = self.chat_params.entry(chat_id.0).or_default();
        entry.write = ChatParamsWrite::Saving { request, target };
        self.chat_params_revision = self.chat_params_revision.wrapping_add(1);
    }

    /// Server acknowledged `setChatTextCompositionParameters` for `request`.
    pub(crate) fn finish_chat_params_ok(&mut self, chat_id: ChatId, request: RequestId) {
        let Some(entry) = self.chat_params.get_mut(&chat_id.0) else {
            return;
        };
        let ChatParamsWrite::Saving {
            request: asked,
            target,
        } = &entry.write
        else {
            return;
        };
        if *asked != request {
            return;
        }
        let saved = target.clone();
        entry.active = saved.clone();
        entry.write = ChatParamsWrite::Idle;
        self.chat_params_answers
            .push(request, ChatParamsOutcome::Saved(saved));
        self.chat_params_revision = self.chat_params_revision.wrapping_add(1);
    }

    /// Server rejected `setChatTextCompositionParameters` for `request`.
    pub(crate) fn fail_chat_params(
        &mut self,
        chat_id: ChatId,
        request: RequestId,
        error: AiBoxError,
    ) {
        let Some(entry) = self.chat_params.get_mut(&chat_id.0) else {
            return;
        };
        let ChatParamsWrite::Saving { request: asked, .. } = entry.write else {
            return;
        };
        if asked != request {
            return;
        }
        entry.write = ChatParamsWrite::Idle;
        self.chat_params_answers
            .push(request, ChatParamsOutcome::Failed(error));
        self.chat_params_revision = self.chat_params_revision.wrapping_add(1);
    }

    /// Current speech-cleanup stage for `(chat_id, message_id)`, if any.
    pub fn transcript_fix(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Option<&TranscriptFixStage> {
        self.transcript_fixes
            .get(&ChatMessage::new(chat_id, message_id))
    }

    /// Record an in-flight `fixRecognizedTextWithAi` request.
    pub fn begin_transcript_fix(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        request: RequestId,
        original: String,
    ) {
        self.transcript_fixes.insert(
            ChatMessage::new(chat_id, message_id),
            TranscriptFixStage::Fixing { request, original },
        );
        self.transcript_revision = self.transcript_revision.wrapping_add(1);
    }

    /// Settle `fixRecognizedTextWithAi` with formatted text, strictly matched
    /// on `request`.
    pub fn finish_transcript_fix(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        request: RequestId,
        cleaned: String,
        entities: Vec<TextEntity>,
    ) {
        let key = ChatMessage::new(chat_id, message_id);
        let Some(TranscriptFixStage::Fixing {
            request: asked,
            original,
        }) = self.transcript_fixes.get(&key)
        else {
            return;
        };
        if asked != &request {
            return;
        }
        let original = original.clone();
        if cleaned.trim().is_empty() {
            let error = AiBoxError::Other(String::new());
            self.transcript_fixes.insert(
                key,
                TranscriptFixStage::Failed {
                    original,
                    error: error.clone(),
                },
            );
            self.push_transcript_notice(TranscriptFixNotice {
                chat_id,
                message_id,
                error,
            });
        } else {
            self.transcript_fixes.insert(
                key,
                TranscriptFixStage::Fixed {
                    original,
                    cleaned,
                    entities,
                    view: TranscriptView::Cleaned,
                },
            );
        }
        self.transcript_revision = self.transcript_revision.wrapping_add(1);
    }

    /// Record failure of `fixRecognizedTextWithAi`, preserving `original` and
    /// queuing a notice (including `FloodPremium`).
    pub fn fail_transcript_fix(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        request: RequestId,
        error: AiBoxError,
    ) {
        let key = ChatMessage::new(chat_id, message_id);
        let Some(TranscriptFixStage::Fixing {
            request: asked,
            original,
        }) = self.transcript_fixes.get(&key)
        else {
            return;
        };
        if asked != &request {
            return;
        }
        let original = original.clone();
        self.transcript_fixes.insert(
            key,
            TranscriptFixStage::Failed {
                original,
                error: error.clone(),
            },
        );
        self.push_transcript_notice(TranscriptFixNotice {
            chat_id,
            message_id,
            error,
        });
        self.transcript_revision = self.transcript_revision.wrapping_add(1);
    }

    /// Flip between cleaned and original speech transcript on a fixed message.
    pub fn toggle_transcript_fix_view(&mut self, chat_id: ChatId, message_id: MessageId) {
        let key = ChatMessage::new(chat_id, message_id);
        if let Some(TranscriptFixStage::Fixed { view, .. }) = self.transcript_fixes.get_mut(&key) {
            *view = match *view {
                TranscriptView::Cleaned => TranscriptView::Original,
                TranscriptView::Original => TranscriptView::Cleaned,
            };
            self.transcript_revision = self.transcript_revision.wrapping_add(1);
        }
    }

    /// The transcribe button on a note that has its transcript closes it,
    /// and opens it again (tdesktop `Transcribes::toggle`).
    pub fn toggle_transcript(&mut self, chat_id: ChatId, message_id: MessageId) {
        let key = ChatMessage::new(chat_id, message_id);
        if !self.transcripts_closed.remove(&key) {
            self.transcripts_closed.insert(key);
        }
        self.transcript_revision = self.transcript_revision.wrapping_add(1);
    }

    pub fn transcript_closed(&self, chat_id: ChatId, message_id: MessageId) -> bool {
        self.transcripts_closed
            .contains(&ChatMessage::new(chat_id, message_id))
    }

    /// Drop stale transcript cleanup state if a voice/video note's recognized
    /// text changed or disappeared.
    pub(crate) fn forget_transcript_fix_if_text_changed(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        content: &MessageContent,
    ) {
        let key = ChatMessage::new(chat_id, message_id);
        let Some(existing) = self.transcript_fixes.get(&key) else {
            return;
        };
        let transcription = match content {
            MessageContent::VoiceNote(note) => note.transcription.as_ref(),
            MessageContent::VideoNote(note) => note.transcription.as_ref(),
            _ => None,
        };
        let keep = matches!(
            transcription,
            Some(SpeechRecognition::Text { text }) if text == existing.original()
        );
        if !keep {
            self.transcript_fixes.remove(&key);
            self.transcript_revision = self.transcript_revision.wrapping_add(1);
        }
    }

    /// Prune transcript cleanup entries for deleted messages.
    pub(crate) fn forget_transcript_fixes(&mut self, chat_id: ChatId, message_ids: &[MessageId]) {
        let before = self.transcript_fixes.len();
        for id in message_ids {
            self.transcript_fixes
                .remove(&ChatMessage::new(chat_id, *id));
        }
        if self.transcript_fixes.len() != before {
            self.transcript_revision = self.transcript_revision.wrapping_add(1);
        }
    }

    /// Drain pending transcript AI notices.
    pub fn take_transcript_notices(&mut self) -> Vec<TranscriptFixNotice> {
        std::mem::take(&mut self.transcript_notices)
    }

    fn push_transcript_notice(&mut self, notice: TranscriptFixNotice) {
        self.transcript_notices.push(notice);
        let extra = self
            .transcript_notices
            .len()
            .saturating_sub(TRANSCRIPT_NOTICES_KEPT);
        self.transcript_notices.drain(..extra);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telegram::envelope::VoiceNoteContent;

    fn sample_params(style: &str) -> TextCompositionParameters {
        TextCompositionParameters {
            translate_to_language_code: "es".into(),
            style_name: style.into(),
            add_emojis: false,
            fix_text: false,
        }
    }

    #[test]
    fn chat_params_write_settles_by_request_id_and_rolls_back_on_error() {
        let mut state = AiComposeState::default();
        let chat = ChatId(10);
        let initial = sample_params("formal");
        state.apply_chat_params_update(chat.0, Some(initial.clone()));
        assert_eq!(state.chat_text_composition_parameters(chat), Some(&initial));

        let next = sample_params("pirate");
        state.begin_chat_params_write(chat, RequestId(5), Some(next.clone()));
        assert_eq!(state.chat_text_composition_parameters(chat), Some(&next));

        // Stale request is ignored.
        state.finish_chat_params_ok(chat, RequestId(4));
        assert!(state.chat_params_answers.take(RequestId(4)).is_none());
        assert_eq!(state.chat_text_composition_parameters(chat), Some(&next));

        // Matching failure reverts to confirmed active value.
        state.fail_chat_params(chat, RequestId(5), AiBoxError::FloodPremium);
        assert_eq!(state.chat_text_composition_parameters(chat), Some(&initial));
        assert_eq!(
            state.chat_params_answers.take(RequestId(5)),
            Some(ChatParamsOutcome::Failed(AiBoxError::FloodPremium))
        );

        // Matching ok commits target.
        state.begin_chat_params_write(chat, RequestId(6), None);
        assert_eq!(state.chat_text_composition_parameters(chat), None);
        state.finish_chat_params_ok(chat, RequestId(6));
        assert_eq!(state.chat_text_composition_parameters(chat), None);
        assert_eq!(
            state.chat_params_answers.take(RequestId(6)),
            Some(ChatParamsOutcome::Saved(None))
        );
    }

    #[test]
    fn transcript_fix_preserves_original_and_prunes_on_content_change() {
        let mut state = AiComposeState::default();
        let chat = ChatId(20);
        let msg = MessageId(300);

        state.begin_transcript_fix(chat, msg, RequestId(1), "uh raw speech".into());
        // Stale request answer does nothing.
        state.finish_transcript_fix(chat, msg, RequestId(99), "Wrong".into(), Vec::new());
        assert!(matches!(
            state.transcript_fix(chat, msg),
            Some(TranscriptFixStage::Fixing {
                request: RequestId(1),
                ..
            })
        ));

        // FloodPremium preserves original and emits a notice.
        state.fail_transcript_fix(chat, msg, RequestId(1), AiBoxError::FloodPremium);
        assert_eq!(
            state.transcript_fix(chat, msg),
            Some(&TranscriptFixStage::Failed {
                original: "uh raw speech".into(),
                error: AiBoxError::FloodPremium,
            })
        );
        assert_eq!(
            state.take_transcript_notices(),
            vec![TranscriptFixNotice {
                chat_id: chat,
                message_id: msg,
                error: AiBoxError::FloodPremium,
            }]
        );

        // Retry and succeed.
        state.begin_transcript_fix(chat, msg, RequestId(2), "uh raw speech".into());
        state.finish_transcript_fix(
            chat,
            msg,
            RequestId(2),
            "Raw speech, cleaned.".into(),
            Vec::new(),
        );
        assert_eq!(
            state.transcript_fix(chat, msg),
            Some(&TranscriptFixStage::Fixed {
                original: "uh raw speech".into(),
                cleaned: "Raw speech, cleaned.".into(),
                entities: Vec::new(),
                view: TranscriptView::Cleaned,
            })
        );
        state.toggle_transcript_fix_view(chat, msg);
        assert!(matches!(
            state.transcript_fix(chat, msg),
            Some(TranscriptFixStage::Fixed {
                view: TranscriptView::Original,
                ..
            })
        ));

        // Content update with different speech text forgets the stale cleanup.
        let changed = MessageContent::VoiceNote(VoiceNoteContent {
            duration: 3,
            waveform: Vec::new(),
            mime_type: String::new(),
            file_id: crate::ids::FileId(1),
            is_listened: false,
            transcription: Some(SpeechRecognition::Text {
                text: "updated raw speech".into(),
            }),
            caption: String::new(),
            caption_entities: Vec::new(),
        });
        state.forget_transcript_fix_if_text_changed(chat, msg, &changed);
        assert!(state.transcript_fix(chat, msg).is_none());
    }
}
