//! Composer send policy. IME composition must never send.
#![deny(clippy::indexing_slicing)]

use crate::ids::{ChatId, MessageId, TopicId, ViewGeneration};
use crate::local_path::{is_explicit_send_path, pick_send_path};
use crate::telegram::envelope::{BotCommand, MessageContent};
use crate::telegram::requests::SelfDestructSend;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

mod actions;
mod attachments;
mod bar_click;
mod commands;
mod deferred_caption;
mod draft_content;
mod draft_topic;
mod edit;
mod edit_media_tools;
mod markup;
pub(crate) mod markup_boundary;
pub use markup_boundary::strip_barrier;
#[cfg(test)]
mod markup_boundary_tests;
mod markup_parser;
mod media_options;
mod media_prep;
mod placeholder;
mod render_job;
mod reply;
pub mod reply_item;
pub(crate) mod scan_work;
mod send;
mod shortcuts;

pub use actions::{DeleteConfirm, ForwardDraft, cancel_forward_draft};
pub use attachments::{
    AttachmentId, AttachmentKind, ComposerAttachment, clipboard_image_attachment,
    direct_media_kind_for, media_dimensions_valid, media_kind_for, photo_needs_jpeg,
    without_sound_track,
};
pub use bar_click::{BarAction, BarClick, BarKind, bar_click_action};
pub use commands::{
    CommandBot, CommandMenuItem, TriggerToken, command_menu_trigger, commands_with_username,
    complete_command_at, complete_mention, filter_command_menu_items, group_command_menu_items,
    inline_query_trigger, insert_bot_command_text, insert_switch_inline_text, mention_trigger,
    merge_command_menu_items,
};
pub use deferred_caption::{DeferredCaption, has_editable_caption, set_caption};
mod edit_markdown;
mod edit_marks;
mod formatted;
pub use draft_content::{DraftContent, same_draft_message};
pub use draft_topic::{DraftKey, DraftTopic};
pub use edit::{
    ComposerEdit, ComposerEditKind, EDIT_MEDIA_ALBUM_ERROR, EDIT_MEDIA_INVALID_FILE, EditMediaKind,
    EditMediaReplacement, EditRender, EditableMedia, LinkPreviewChoice, MediaEdit,
    ReplacementProbe, begin_edit_draft, begin_edit_keeping_reply, cancel_edit_draft,
    cancel_edit_keeping_reply,
};
pub use edit_markdown::apply_typed_markdown;
pub use edit_marks::MessageMarks;
pub use edit_media_tools::{
    CLEAR_COVER_LABEL, EditImageFetch, EditMediaTool, ExistingVideo, cover_peer_allows,
    cover_send_path, session_allows_cover,
};
pub use formatted::FormattedText;
pub use markup::{
    ComposerEntity, FormatAction, FormatKind, apply_format_markup, clear_format_markup,
    custom_emoji_markup, date_link, date_link_time, entities_to_markup, find_urls, mention_user_id,
};
pub use markup_parser::parse_format_markup;
pub use media_options::{
    AttachmentExtras, FILE_THUMBNAIL_SIDE, FileThumbnail, GifMode, HeldGif, MediaSendOptions,
    PAID_MEDIA_MAX_STARS, PHOTO_SIDE_LARGE, PHOTO_SIDE_STANDARD, PhotoPrep, PhotoScaleTimedOut,
    PriceInput, VideoEdit, VideoPrep, can_use_high_quality, file_thumbnail_upload_required,
    fitted_photo_size, is_gif_path, paid_media_fits, parse_paid_price, photo_for_send,
    photo_scale_args, photo_side_limit, photo_size_of, scaled_photo_for_send,
    session_allows_paid_media,
};
pub use media_prep::{
    AnimationSize, PREP_BUDGET, PrepareError, PreparedFile, PreparedMedia, PreparedNote,
    send_path_for,
};
pub use placeholder::{
    ComposerPlaceholder, PlaceholderFacts, TopicPlaceholder, edit_text_changed, inline_bot_hint,
};
pub use render_job::{RenderJob, RenderToken};
pub use reply::ReplyItem;
pub use reply::{ComposerReplyTo, QuoteSelection, cancel_reply_draft, quote_position};
pub use send::{
    ComposerScheduling, EnterEvent, PreviewMediaSize, SendKeyMode, SendOptions,
    enter_event_from_kit, send_started_note, send_text_on_enter, should_send_on_enter,
};
pub use shortcuts::{
    COMPOSER_SHORTCUTS, ComposerShortcut, ComposerShortcutSpec, LinkChord, composer_shortcut_for,
    link_chord_target, normalize_link_url,
};

/// tdesktop `ComposeControls::kSaveDraftTimeout` — quiet period before a local draft write.
pub const DRAFT_SAVE_TIMEOUT_MS: u64 = 1_000;
/// tdesktop `kSaveDraftAnywayTimeout` — keep resetting the 1s timer only inside this window.
pub const DRAFT_SAVE_ANYWAY_MS: u64 = 5_000;

/// Clock for tdesktop `saveDraft(delayed)`: first edit arms 1s; further edits
/// reset that 1s until 5s from the first edit, then the write happens immediately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftSaveClock {
    Idle,
    /// A draft write is waiting; `first_edit_ms` is when its first edit
    /// came.
    Armed {
        first_edit_ms: u64,
    },
}

impl DraftSaveClock {
    pub fn idle() -> Self {
        DraftSaveClock::Idle
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftSaveStep {
    /// Arm or reset the quiet timer. `delay_ms` is `kSaveDraftTimeout`.
    Wait { delay_ms: u64, started_ms: u64 },
    /// `writeDrafts` — quiet window elapsed, the 5s cap fired, or the caller forced a flush.
    Write,
}

/// `delayed == false` is Unigram `SaveDraft(force: true)` on leaving the chat
/// (and tdesktop's non-delayed `saveDraft`). `delayed == true` is tdesktop's
/// field-changed path.
pub fn schedule_draft_save(clock: DraftSaveClock, now_ms: u64, delayed: bool) -> DraftSaveStep {
    if !delayed {
        return DraftSaveStep::Write;
    }
    match clock {
        DraftSaveClock::Idle => DraftSaveStep::Wait {
            delay_ms: DRAFT_SAVE_TIMEOUT_MS,
            started_ms: now_ms,
        },
        DraftSaveClock::Armed {
            first_edit_ms: started,
        } if now_ms.saturating_sub(started) < DRAFT_SAVE_ANYWAY_MS => DraftSaveStep::Wait {
            delay_ms: DRAFT_SAVE_TIMEOUT_MS,
            started_ms: started,
        },
        DraftSaveClock::Armed { .. } => DraftSaveStep::Write,
    }
}

/// Text TDLib should store. Unigram saves when the field is non-whitespace or a reply is set.
pub fn draft_text_to_store(text: &str, has_reply: bool) -> Option<&str> {
    if text.trim().is_empty() && !has_reply {
        None
    } else {
        Some(text)
    }
}

/// What a send carries besides its text: one value, so a single attachment
/// and an album can never both be set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SendContent {
    #[default]
    Text,
    Single(Box<ComposerAttachment>),
    /// 2–10 photos and/or videos, or files.
    Album(Vec<ComposerAttachment>),
}

impl SendContent {
    /// One attachment, or an album from `list` (none when it is empty).
    pub fn album(list: Vec<ComposerAttachment>) -> Self {
        if list.is_empty() {
            Self::Text
        } else {
            Self::Album(list)
        }
    }

    /// Every attachment, in order.
    pub fn attachments(&self) -> &[ComposerAttachment] {
        match self {
            Self::Text => &[],
            Self::Single(attachment) => std::slice::from_ref(&**attachment),
            Self::Album(list) => list,
        }
    }
}

/// Snapshot of a send attempt: destination is frozen at submit time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerSnapshot {
    pub chat_id: i64,
    pub view_generation: u64,
    pub text: String,
    /// What goes with the text: nothing, one attachment, or an album.
    pub content: SendContent,
    pub reply_to: Option<ComposerReplyTo>,
    /// Phase B3: self-destruct choice for photo/video sends
    /// (`inputMessagePhoto`/`inputMessageVideo` `self_destruct_type`,
    /// TDLib 1.8.67 lines 6117/6128 — "private chats only"). Set from the
    /// composer's timer picker; the driver strips it for non-private chats.
    pub self_destruct: Option<SelfDestructSend>,
    /// M1: silent / scheduled / when-online / link-preview send options.
    pub send_options: SendOptions,
    /// MED4: `show_caption_above_media` for photo/video sends (TDLib
    /// 1.8.67, `schema/td_api.tl:6117/6128`). Toggled from the composer;
    /// the driver also enforces it on album items (schema: all album
    /// contents must share the same value).
    pub caption_above_media: bool,
    /// Send-box choices for the whole message: "High Quality" photos and
    /// the price of paid media.
    pub media: MediaSendOptions,
    /// The files read ahead of the send, off the UI thread
    /// ([`PreparedMedia::prepare`]); `None` makes the driver read them.
    pub prepared: Option<std::sync::Arc<PreparedMedia>>,
}

impl ComposerSnapshot {
    /// Freeze destination + text at submit time (chat switches must not redirect).
    pub fn capture(
        chat_id: ChatId,
        view_generation: ViewGeneration,
        text: impl Into<String>,
    ) -> Self {
        Self::capture_with_attachment(chat_id, view_generation, text, None)
    }

    pub fn capture_with_attachment(
        chat_id: ChatId,
        view_generation: ViewGeneration,
        text: impl Into<String>,
        attachment: Option<ComposerAttachment>,
    ) -> Self {
        Self {
            chat_id: chat_id.0,
            view_generation: view_generation.0,
            text: text.into(),
            content: attachment.map_or(SendContent::Text, |attachment| {
                SendContent::Single(Box::new(attachment))
            }),
            reply_to: None,
            self_destruct: None,
            send_options: SendOptions::default(),
            caption_above_media: false,
            media: MediaSendOptions::default(),
            prepared: None,
        }
    }

    /// Freeze a 2–10 photo/video or file album. Caption is the composer text.
    pub fn capture_album(
        chat_id: ChatId,
        view_generation: ViewGeneration,
        text: impl Into<String>,
        album: Vec<ComposerAttachment>,
    ) -> Self {
        Self {
            chat_id: chat_id.0,
            view_generation: view_generation.0,
            text: text.into(),
            content: SendContent::album(album),
            reply_to: None,
            self_destruct: None,
            send_options: SendOptions::default(),
            caption_above_media: false,
            media: MediaSendOptions::default(),
            prepared: None,
        }
    }

    pub fn with_reply(mut self, reply_to: Option<ComposerReplyTo>) -> Self {
        self.reply_to = reply_to;
        self
    }

    /// Phase B3: attach the composer's self-destruct choice (photo/video
    /// sends only; the driver enforces the private-chat gate).
    pub fn with_self_destruct(mut self, choice: Option<SelfDestructSend>) -> Self {
        self.self_destruct = choice;
        self
    }

    /// M1: attach the composer's send options (silent / scheduled /
    /// when-online / link-preview toggle).
    pub fn with_send_options(mut self, options: SendOptions) -> Self {
        self.send_options = options;
        self
    }

    /// The send box's high quality and paid media choices.
    pub fn with_media_options(mut self, media: MediaSendOptions) -> Self {
        self.media = media;
        self
    }

    /// MED4: caption-above-media toggle state from the composer.
    pub fn with_caption_above_media(mut self, above: bool) -> Self {
        self.caption_above_media = above;
        self
    }

    /// The replied-to message id for a send into this snapshot's chat:
    /// same-chat replies and replies aimed here from another chat.
    pub fn send_reply_to(&self) -> Option<MessageId> {
        self.send_reply().map(|reply| reply.message_id)
    }

    /// Slice G1: the full reply (message id plus validated partial
    /// quote) for the send builders.
    pub fn send_reply(&self) -> Option<crate::telegram::SendReply> {
        self.reply_to
            .as_ref()
            .and_then(|reply| reply.send_target(ChatId(self.chat_id)))
    }

    pub fn chat_id(&self) -> ChatId {
        ChatId(self.chat_id)
    }

    /// The one attachment of a single send.
    pub fn attachment(&self) -> Option<&ComposerAttachment> {
        match &self.content {
            SendContent::Single(attachment) => Some(attachment),
            SendContent::Text | SendContent::Album(_) => None,
        }
    }

    /// The attachments of an album send; empty for any other send.
    pub fn album(&self) -> &[ComposerAttachment] {
        match &self.content {
            SendContent::Album(list) => list,
            SendContent::Text | SendContent::Single(_) => &[],
        }
    }

    /// 2–10 photos and videos, or 2–10 files.
    pub fn is_album(&self) -> bool {
        let album = self.album();
        album.len() <= crate::album::ALBUM_MAX_ITEMS && ComposerAttachment::albumable(album)
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.content == SendContent::Text
    }

    pub fn caption(&self) -> &str {
        self.text.trim()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_freezes_destination() {
        let snap = ComposerSnapshot::capture(ChatId(7), ViewGeneration(3), "  hi  ");
        assert_eq!(snap.chat_id(), ChatId(7));
        assert_eq!(snap.view_generation, 3);
        assert!(!snap.is_empty());
        assert!(ComposerSnapshot::capture(ChatId(1), ViewGeneration(1), "   ").is_empty());
    }

    #[test]
    fn snapshot_reply_is_same_chat_unless_aimed_there() {
        let same = ComposerSnapshot::capture(ChatId(11), ViewGeneration(1), "hi")
            .with_reply(Some(ComposerReplyTo::new(ChatId(11), MessageId(101))));
        assert_eq!(same.send_reply_to(), Some(MessageId(101)));
        assert_eq!(same.send_reply().unwrap().source_chat, None);
        // A reply from chat 12 that was never aimed at chat 11 is dropped.
        let other = same
            .clone()
            .with_reply(Some(ComposerReplyTo::new(ChatId(12), MessageId(40))));
        assert_eq!(other.send_reply_to(), None);
        // Aimed at chat 11, it goes out as a reply to chat 12's message.
        let aimed = same.with_reply(Some(
            ComposerReplyTo::with_quote(
                ChatId(12),
                MessageId(40),
                QuoteSelection::plain("part", 3),
            )
            .into_chat(ChatId(11)),
        ));
        let reply = aimed.send_reply().unwrap();
        assert_eq!(reply.message_id, MessageId(40));
        assert_eq!(reply.source_chat, Some(ChatId(12)));
        assert_eq!(reply.quote, Some(QuoteSelection::plain("part", 3)));
    }

    #[test]
    fn draft_save_matches_tdesktop_quiet_and_anyway_windows() {
        let idle = DraftSaveClock::idle();
        assert_eq!(
            schedule_draft_save(idle, 10_000, true),
            DraftSaveStep::Wait {
                delay_ms: DRAFT_SAVE_TIMEOUT_MS,
                started_ms: 10_000,
            }
        );
        let armed = DraftSaveClock::Armed {
            first_edit_ms: 10_000,
        };
        assert_eq!(
            schedule_draft_save(armed, 11_500, true),
            DraftSaveStep::Wait {
                delay_ms: DRAFT_SAVE_TIMEOUT_MS,
                started_ms: 10_000,
            }
        );
        assert_eq!(
            schedule_draft_save(armed, 15_000, true),
            DraftSaveStep::Write
        );
        assert_eq!(
            schedule_draft_save(armed, 10_100, false),
            DraftSaveStep::Write
        );
        assert_eq!(draft_text_to_store("  ", false), None);
        assert_eq!(draft_text_to_store("  ", true), Some("  "));
        assert_eq!(draft_text_to_store("hi", false), Some("hi"));
    }
}
