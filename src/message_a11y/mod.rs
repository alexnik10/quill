//! What a screen reader says for one message or album row in the history
//! (`ListItem` `aria_label` during `↑`/`↓` navigation):
//!
//! 1. Start: `[Failed | Sending]` `[Not seen]` `[Sender / lifted Saved origin]`
//! 2. Headers: `[via @bot]` → `[Short reply]` → `[Forwarded from ...]`
//! 3. Content: `[Translated | AI summary]` → `[Media / Album / Card]`
//!    → `[Transcript]` → `[Formatted text / Caption / RichMessage]`
//!    → `[Fact check]` → `[Pinned]`
//! 4. Status: `[Sent | Received]` `[edited]` `[at HH:MM]` `[Seen]`
//!    `[N Views]` `[author_signature]` `[N replies]`
//! 5. Reactions: `[Reactions: ...]`
#![deny(clippy::indexing_slicing)]

mod media;
mod text;

use crate::ids::FileId;
use crate::lang::{keys, tr, tr_with, trn};
use crate::state::{DownloadStatusView, HistoryMessage, OutboxReceiptView, replies_link_label};
use crate::telegram::envelope::{
    MessageContent, ReactionType, SpeechRecognition, effective_content,
};
use crate::text::{Revealed, TextEntity};
use std::borrow::Cow;

/// Which kind of chat hosts the row (drives sender & read-receipt rules).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatA11yKind {
    #[default]
    DirectOrGroup,
    Channel,
    SavedMessages,
}

/// Active text transformation applied to the row in the main history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextTransform {
    #[default]
    Original,
    Translated,
    AiSummary,
}

/// Short reply header state for screen-reader announcements (name only, without
/// repeating the replied message text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplyA11yView {
    /// Reply to a message; `Some(name)` is `header.name_line()` (`"{name} › {chat}"`
    /// for cross-chat replies), `None` falls back to `"Reply"`.
    Message(Option<String>),
    /// Reply to a story; `Some(name)` is the poster's name when known.
    Story(Option<String>),
    /// Reply to a deleted or unavailable message.
    Deleted,
    /// Replied message is still loading.
    Loading,
}

/// Forward/import origin metadata resolved for the row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForwardA11y {
    /// Display name including channel author signature (`header.display_name()`),
    /// or empty when the origin is unknown.
    pub name: String,
    /// Whether the message was imported from another app (`header.imported`).
    pub imported: bool,
    /// Lift the origin into the sender slot in Saved Messages (outside a
    /// sublist) instead of repeating `"Forwarded from ..."`.
    pub lift_as_sender: bool,
}

/// Speech transcript override for a voice or video note.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TranscriptA11yView {
    /// Use the message's own `SpeechRecognition`, if any.
    #[default]
    FromMessage,
    /// The user closed the transcript.
    Closed,
    /// AI-cleaned transcript with formatting entities (never in secret chats).
    Cleaned {
        text: String,
        entities: Vec<TextEntity>,
    },
}

/// What the accessible name needs beyond the message(s), resolved by the caller.
#[derive(Clone, Debug)]
pub struct MessageA11yContext {
    pub chat_kind: ChatA11yKind,
    /// Incoming sender name (Direct / Group only).
    pub sender_name: Option<String>,
    /// Outgoing read receipt state (`DirectOrGroup` only).
    pub receipt: OutboxReceiptView,
    /// Inline bot username, with or without leading `@`.
    pub via_bot: Option<String>,
    /// Short reply header.
    pub reply: Option<ReplyA11yView>,
    /// Forward/import header.
    pub forward: Option<ForwardA11y>,
    /// Active chat translation or AI summary indicator.
    pub text_transform: TextTransform,
    /// Speech transcript state for voice/video notes.
    pub transcript: TranscriptA11yView,
    /// Local message time (`HH:MM`).
    pub time: Option<String>,
    /// Group thread reply count (`ReplyBarKind::Replies`, `> 0`; omitted for
    /// channel comments and inside an open thread).
    pub reply_count: Option<i32>,
}

impl Default for MessageA11yContext {
    fn default() -> Self {
        Self {
            chat_kind: ChatA11yKind::default(),
            sender_name: None,
            receipt: OutboxReceiptView::None,
            via_bot: None,
            reply: None,
            forward: None,
            text_transform: TextTransform::default(),
            transcript: TranscriptA11yView::default(),
            time: None,
            reply_count: None,
        }
    }
}

/// Per-item album metadata carried into interactive media controls (`Tab`).
///
/// Callers sanitize `caption` via `quill::text::plain_accessible_text` so
/// hidden spoilers and custom-emoji placeholders never leak into button labels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaItemA11y {
    /// 1-based `(index, total)` position inside an album, if applicable.
    pub position: Option<(usize, usize)>,
    /// Sanitized per-item caption appended to the item's primary button label.
    pub caption: Option<String>,
}

impl MediaItemA11y {
    /// Localized `"N of M"` label when `position` is set.
    pub fn position_label(&self) -> Option<String> {
        let (index, total) = self.position?;
        Some(tr_with(
            keys::Q_MEDIA_A11Y_ITEM_OF,
            &[("index", &index.to_string()), ("total", &total.to_string())],
        ))
    }

    /// Trimmed non-empty per-item caption, if any.
    pub fn caption_text(&self) -> Option<&str> {
        self.caption
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
    }
}

pub use media::{album_tile_a11y_label, link_preview_a11y_label, media_spoiler_a11y_label};

/// The album item whose reactions represent the group (matches
/// `reaction_chip_row::album_reactions_owner`: first item carrying any reaction
/// chip or paid reaction).
pub fn album_reactions_owner(messages: &[HistoryMessage]) -> Option<&HistoryMessage> {
    messages
        .iter()
        .find(|message| !message.reaction_chips().is_empty() || message.paid_reaction().is_some())
}

/// Returns the sole captioned item of an album when **strictly one** item
/// carries a non-empty caption; `None` for 0 or 2+ captions.
pub fn single_album_caption(
    messages: &[HistoryMessage],
) -> Option<(&HistoryMessage, &str, &[TextEntity])> {
    let mut found: Option<(&HistoryMessage, &str, &[TextEntity])> = None;
    for message in messages {
        if let Some((caption, entities)) = album_item_caption(message) {
            if found.is_some() {
                return None;
            }
            found = Some((message, caption, entities));
        }
    }
    found
}

fn album_item_caption(message: &HistoryMessage) -> Option<(&str, &[TextEntity])> {
    let (caption, entities) = match effective_content(&message.content, message.ephemeral.as_ref())
    {
        MessageContent::Photo(photo) => (photo.caption.as_str(), photo.caption_entities.as_slice()),
        MessageContent::Video(video) => (video.caption.as_str(), video.caption_entities.as_slice()),
        MessageContent::Document(doc) => (doc.caption.as_str(), doc.caption_entities.as_slice()),
        MessageContent::Audio(audio) => (audio.caption.as_str(), audio.caption_entities.as_slice()),
        _ => return None,
    };
    (!caption.is_empty()).then_some((caption, entities))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutboxDeliveryView {
    Delivered,
    Sending,
    Failed,
}

fn message_delivery(message: &HistoryMessage) -> OutboxDeliveryView {
    if !message.is_outgoing {
        OutboxDeliveryView::Delivered
    } else if message.failed() {
        OutboxDeliveryView::Failed
    } else if message.pending() {
        OutboxDeliveryView::Sending
    } else {
        OutboxDeliveryView::Delivered
    }
}

fn album_delivery(messages: &[HistoryMessage]) -> OutboxDeliveryView {
    if messages.iter().any(|m| m.is_outgoing && m.failed()) {
        OutboxDeliveryView::Failed
    } else if messages.iter().any(|m| m.is_outgoing && m.pending()) {
        OutboxDeliveryView::Sending
    } else {
        OutboxDeliveryView::Delivered
    }
}

/// Accessible name for a single message row.
///
/// `file_status` returns `(DownloadStatusView, size_in_bytes)` for any
/// [`FileId`] referenced by the message.
pub fn message_accessibility_name(
    message: &HistoryMessage,
    context: &MessageA11yContext,
    revealed: &Revealed,
    file_status: &dyn Fn(FileId) -> (DownloadStatusView, Option<i64>),
) -> String {
    let content = effective_content(&message.content, message.ephemeral.as_ref());
    if let Some(text) = service_text(content) {
        return text;
    }
    let delivery = message_delivery(message);
    let mut lines: Vec<String> = Vec::new();
    push_start_lines(message, delivery, context, &mut lines);
    push_header_lines(context, &mut lines);

    let msg_key = (message.chat_id.0, message.id.0 as u64);
    let (media_parts, body_lines) = media::content_parts(message, content, revealed, file_status);
    if !body_lines.is_empty() {
        push_transform_line(context.text_transform, &mut lines);
    }
    if !media_parts.is_empty() {
        lines.push(media_parts.join(", "));
    }
    if let Some(transcript) = transcript_line(content, msg_key, &context.transcript) {
        lines.push(transcript);
    }
    lines.extend(body_lines);
    push_fact_check_lines(message, revealed, &mut lines);
    if message.is_pinned {
        lines.push(tr(keys::SR_CHAT_PINNED).to_string());
    }
    if let Some(status) = status_line(message, delivery, message.extras.edit_date > 0, context) {
        lines.push(status);
    }
    if let Some(reactions) = reactions_line(message) {
        lines.push(reactions);
    }
    lines.join("\n")
}

/// Accessible name for an album row (`HistoryRow::Album`).
///
/// Falls back to [`message_accessibility_name`] when `messages.len() == 1`.
pub fn album_accessibility_name(
    messages: &[HistoryMessage],
    context: &MessageA11yContext,
    revealed: &Revealed,
    file_status: &dyn Fn(FileId) -> (DownloadStatusView, Option<i64>),
) -> String {
    let Some(first) = messages.first() else {
        return String::new();
    };
    if messages.len() == 1 {
        return message_accessibility_name(first, context, revealed, file_status);
    }
    let delivery = album_delivery(messages);
    let mut lines: Vec<String> = Vec::new();
    push_start_lines(first, delivery, context, &mut lines);
    push_header_lines(context, &mut lines);

    let single_caption = single_album_caption(messages);
    let summary = album_summary(messages);
    let caption_lines = single_caption
        .map(|(captioned, caption, entities)| {
            text::format_formatted_text(
                caption,
                entities,
                0,
                (captioned.chat_id.0, captioned.id.0 as u64),
                true,
                revealed,
            )
        })
        .unwrap_or_default();
    if !caption_lines.is_empty() {
        push_transform_line(context.text_transform, &mut lines);
    }
    match (summary.is_empty(), caption_lines.as_slice()) {
        (false, [single]) if !single.contains('\n') => {
            lines.push(format!("{summary}, {single}"));
        }
        (false, _) => {
            lines.push(summary);
            lines.extend(caption_lines);
        }
        (true, _) => {
            lines.extend(caption_lines);
        }
    }

    if let Some(checked) = messages.iter().find(|message| {
        message
            .extras
            .fact_check
            .as_ref()
            .is_some_and(|check| !check.text.is_empty())
    }) {
        push_fact_check_lines(checked, revealed, &mut lines);
    }
    if messages.iter().any(|message| message.is_pinned) {
        lines.push(tr(keys::SR_CHAT_PINNED).to_string());
    }
    let edited = messages.iter().any(|message| message.extras.edit_date > 0);
    if let Some(status) = status_line(first, delivery, edited, context) {
        lines.push(status);
    }
    if let Some(owner) = album_reactions_owner(messages)
        && let Some(reactions) = reactions_line(owner)
    {
        lines.push(reactions);
    }
    lines.join("\n")
}

fn push_fact_check_lines(message: &HistoryMessage, revealed: &Revealed, lines: &mut Vec<String>) {
    let Some(check) = &message.extras.fact_check else {
        return;
    };
    if check.text.is_empty() {
        return;
    }
    let (first_run, is_caption) = crate::text::fact_check_run_scope();
    let msg_key = (message.chat_id.0, message.id.0 as u64);
    let formatted = text::format_formatted_text(
        &check.text,
        &check.entities,
        first_run,
        msg_key,
        is_caption,
        revealed,
    );
    if !formatted.is_empty() {
        lines.push(tr(keys::Q_MEDIA_FACT_CHECK).to_string());
        lines.extend(formatted);
    }
}

fn album_summary(messages: &[HistoryMessage]) -> String {
    let (mut photos, mut videos, mut files, mut audio) = (0i32, 0i32, 0i32, 0i32);
    for message in messages {
        match effective_content(&message.content, message.ephemeral.as_ref()) {
            MessageContent::Photo(_) => photos += 1,
            MessageContent::Video(_) => videos += 1,
            MessageContent::Document(_) => files += 1,
            MessageContent::Audio(_) => audio += 1,
            _ => {}
        }
    }
    let mut parts = Vec::new();
    if photos > 0 {
        parts.push(trn(keys::Q_MEDIA_COUNT_PHOTOS, photos));
    }
    if videos > 0 {
        parts.push(trn(keys::Q_MEDIA_COUNT_VIDEOS, videos));
    }
    if files > 0 {
        parts.push(trn(keys::Q_MEDIA_COUNT_FILES, files));
    }
    if audio > 0 {
        parts.push(trn(keys::Q_MEDIA_COUNT_AUDIO, audio));
    }
    parts.join(", ")
}

/// Block 1: `[Failed | Sending]` `[Not seen]` `[Sender / lifted Saved origin]`.
fn push_start_lines(
    message: &HistoryMessage,
    delivery: OutboxDeliveryView,
    context: &MessageA11yContext,
    lines: &mut Vec<String>,
) {
    if message.is_outgoing {
        match delivery {
            OutboxDeliveryView::Failed => lines.push(tr(keys::SR_CHAT_FAILED).to_string()),
            OutboxDeliveryView::Sending => lines.push(tr(keys::SR_CHAT_SENDING).to_string()),
            OutboxDeliveryView::Delivered => {
                if context.chat_kind == ChatA11yKind::DirectOrGroup
                    && context.receipt == OutboxReceiptView::Sent
                {
                    lines.push(tr(keys::SR_MESSAGE_NOT_SEEN).to_string());
                }
            }
        }
    }
    match context.chat_kind {
        ChatA11yKind::DirectOrGroup => {
            if !message.is_outgoing
                && let Some(name) = context.sender_name.as_deref().filter(|s| !s.is_empty())
            {
                lines.push(name.to_string());
            }
        }
        ChatA11yKind::Channel => {}
        ChatA11yKind::SavedMessages => {
            if let Some(forward) = context
                .forward
                .as_ref()
                .filter(|fwd| fwd.lift_as_sender && !fwd.name.is_empty())
            {
                if forward.imported {
                    lines.push(format!("{}, {}", forward.name, tr(keys::IMPORTED)));
                } else {
                    lines.push(forward.name.clone());
                }
            }
        }
    }
}

/// Block 2: `[via @bot]` → `[Short reply]` → `[Forwarded from ...]`.
fn push_header_lines(context: &MessageA11yContext, lines: &mut Vec<String>) {
    if let Some(bot) = context
        .via_bot
        .as_deref()
        .map(str::trim)
        .filter(|bot| !bot.is_empty())
    {
        let normalized = if bot.starts_with('@') {
            Cow::Borrowed(bot)
        } else {
            Cow::Owned(format!("@{bot}"))
        };
        lines.push(tr_with(
            keys::INLINE_BOT_VIA,
            &[("inline_bot", normalized.as_ref())],
        ));
    }
    if let Some(reply) = &context.reply {
        lines.push(reply_line(reply));
    }
    if let Some(forward) = &context.forward {
        let lifted = context.chat_kind == ChatA11yKind::SavedMessages
            && forward.lift_as_sender
            && !forward.name.is_empty();
        if !lifted {
            let base = if forward.name.is_empty() {
                tr(keys::Q_MISC_FORWARDED_MESSAGE).to_string()
            } else {
                tr_with(keys::FORWARDED, &[("user", &forward.name)])
            };
            if forward.imported {
                lines.push(format!("{base}, {}", tr(keys::IMPORTED)));
            } else {
                lines.push(base);
            }
        }
    }
}

fn reply_line(reply: &ReplyA11yView) -> String {
    match reply {
        ReplyA11yView::Message(Some(name)) if !name.is_empty() => {
            tr_with(keys::Q_MEDIA_A11Y_REPLY_TO, &[("name", name)])
        }
        ReplyA11yView::Message(_) | ReplyA11yView::Loading => tr(keys::Q_MISC_REPLY).to_string(),
        ReplyA11yView::Story(Some(name)) if !name.is_empty() => {
            tr_with(keys::Q_MEDIA_A11Y_REPLY_TO_STORY_FROM, &[("name", name)])
        }
        ReplyA11yView::Story(_) => tr(keys::Q_MEDIA_A11Y_REPLY_TO_STORY).to_string(),
        ReplyA11yView::Deleted => tr(keys::Q_MEDIA_A11Y_REPLY_TO_DELETED).to_string(),
    }
}

fn push_transform_line(transform: TextTransform, lines: &mut Vec<String>) {
    match transform {
        TextTransform::Original => {}
        TextTransform::Translated => lines.push(tr(keys::NEWS_TRANSLATED).to_string()),
        TextTransform::AiSummary => lines.push(tr(keys::SUMMARIZE_HEADER_TITLE).to_string()),
    }
}

/// Service messages read as their notification text.
fn service_text(content: &MessageContent) -> Option<String> {
    match content {
        MessageContent::Action(_)
        | MessageContent::ChatTtlChanged { .. }
        | MessageContent::ScreenshotTaken
        | MessageContent::ChatAddedToCommunity { .. }
        | MessageContent::ChatRemovedFromCommunity
        | MessageContent::ChatJoinFromCommunity { .. }
        | MessageContent::PaymentSuccessful(_)
        | MessageContent::PaymentReceived(_) => Some(content.preview()),
        _ => None,
    }
}

/// Block 4: `[Sent | Received]` `[edited]` `[at HH:MM]` `[Seen]`
/// `[N Views]` `[author_signature]` `[N replies]`.
fn status_line(
    message: &HistoryMessage,
    delivery: OutboxDeliveryView,
    edited: bool,
    context: &MessageA11yContext,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let in_flight_or_failed = delivery != OutboxDeliveryView::Delivered;
    if !in_flight_or_failed {
        parts.push(
            if message.is_outgoing {
                tr(keys::SR_CHAT_SENT)
            } else {
                tr(keys::SR_CHAT_RECEIVED)
            }
            .to_string(),
        );
    }
    if edited {
        parts.push(tr(keys::Q_MEDIA_EDITED).to_string());
    }
    if let Some(time) = context.time.as_deref().filter(|time| !time.is_empty()) {
        parts.push(tr_with(keys::Q_MEDIA_A11Y_AT_TIME, &[("time", time)]));
    }
    if message.is_outgoing
        && !in_flight_or_failed
        && context.chat_kind == ChatA11yKind::DirectOrGroup
        && context.receipt == OutboxReceiptView::Read
    {
        parts.push(tr(keys::SR_MESSAGE_SEEN).to_string());
    }
    if let Some(info) = &message.interaction_info
        && info.view_count > 0
    {
        parts.push(trn(keys::Q_MEDIA_A11Y_VIEWS, info.view_count));
    }
    // Forwarded channel posts name their author in the forward header instead.
    if message.forward_info.is_none()
        && let Some(signature) = message.author_signature.as_ref().filter(|s| !s.is_empty())
    {
        parts.push(signature.clone());
    }
    if let Some(count) = context.reply_count.filter(|&count| count > 0) {
        parts.push(replies_link_label(count));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// Block 5: `"Reactions: 👍 2, ❤️"`. Custom and paid reactions stay deferred to
/// Stage 5.
fn reactions_line(message: &HistoryMessage) -> Option<String> {
    let reactions = message.interaction_info.as_ref()?.reactions.as_ref()?;
    let parts: Vec<String> = reactions
        .reactions
        .iter()
        .filter_map(|reaction| match &reaction.reaction_type {
            ReactionType::Emoji { emoji } if !emoji.is_empty() => {
                Some(if reaction.total_count > 1 {
                    format!("{emoji} {}", reaction.total_count)
                } else {
                    emoji.clone()
                })
            }
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then(|| {
        tr_with(
            keys::SR_CHAT_MESSAGE_REACTIONS,
            &[("reactions", &parts.join(", "))],
        )
    })
}

/// Speech transcript line for a voice or video note, placed right after the
/// media line and before any caption.
fn transcript_line(
    content: &MessageContent,
    msg_key: (i64, u64),
    override_view: &TranscriptA11yView,
) -> Option<String> {
    let recognition = match content {
        MessageContent::VoiceNote(note) => note.transcription.as_ref(),
        MessageContent::VideoNote(note) => note.transcription.as_ref(),
        _ => None,
    }?;
    if matches!(override_view, TranscriptA11yView::Closed)
        && matches!(recognition, SpeechRecognition::Text { .. })
    {
        return None;
    }
    match recognition {
        SpeechRecognition::Pending { partial_text } => Some(if partial_text.is_empty() {
            tr(keys::Q_AV_TRANSCRIBING).to_string()
        } else {
            tr_with(keys::Q_AV_TRANSCRIBING_2, &[("partial_text", partial_text)])
        }),
        SpeechRecognition::Error { message } => Some(tr_with(
            keys::Q_AV_TRANSCRIPTION_FAILED,
            &[("message", message)],
        )),
        SpeechRecognition::Text { text: raw } => {
            let spoken = match override_view {
                TranscriptA11yView::Cleaned {
                    text: cleaned,
                    entities,
                } => {
                    if entities.is_empty() {
                        cleaned.clone()
                    } else {
                        text::format_formatted_text(
                            cleaned,
                            entities,
                            0,
                            msg_key,
                            false,
                            &Revealed::default(),
                        )
                        .join("\n")
                    }
                }
                TranscriptA11yView::FromMessage | TranscriptA11yView::Closed => raw.clone(),
            };
            (!spoken.trim().is_empty())
                .then(|| tr_with(keys::Q_MEDIA_A11Y_TRANSCRIPT, &[("text", &spoken)]))
        }
    }
}

/// tdesktop `Ui::FormatDurationText`: "00:07", "12:34", "1:02:03".
pub fn format_duration_text(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (hours, minutes, secs) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

#[cfg(test)]
#[path = "../message_a11y_tests.rs"]
mod tests;
