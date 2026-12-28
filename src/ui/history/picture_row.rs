//! A row led by one picture, video or GIF: whether it keeps its bubble, where
//! its time stands, and how wide that makes the picture. The row and the
//! inline player, which decodes for the picture's frame, both ask here.
#![deny(clippy::indexing_slicing)]

use super::around_picture;
use super::bubble_width::{self, BubbleRoom, TimeWidth};
use super::reaction_chip_row::has_reactions;
use crate::ui::history_row::RowChrome;
use crate::ui::message_media::single_media_frame;
use crate::ui::message_text::caption_above_media;
use crate::ui::synthetic::{BubbleLook, MEDIA_PILL_CHROME};
use gpui_kit::{App, Pixels, px};
use quill::state::{HistoryMessage, Session};
use quill::style::{BubbleSizes, ReactionPlace, TimePlace};
use quill::telegram::envelope::{MessageContent, effective_content};

/// What a row draws beside its content that the message alone does not tell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) struct RowParts {
    /// A reply, a forward, "via @bot" or a summary over the content.
    pub(in crate::ui) header: bool,
    /// The sender's name in the bubble.
    pub(in crate::ui) sender_name: bool,
    /// The comments / replies bar.
    pub(in crate::ui) comments_bar: bool,
    /// Where the reactions of a picture stand ([`Self::placed`]).
    pub(in crate::ui) reactions: ReactionPlace,
    /// Where the time of a picture or sticker without a bubble stands.
    pub(in crate::ui) time: TimePlace,
}

impl RowParts {
    pub(in crate::ui) fn of(
        message: &HistoryMessage,
        chrome: &RowChrome,
        session: Option<&Session>,
    ) -> Self {
        Self {
            header: chrome.reply_header.is_some()
                || chrome.forward_header.is_some()
                || chrome.via_bot.is_some()
                || session.is_some_and(|session| {
                    session.shown_summary(message.chat_id, message.id).is_some()
                }),
            sender_name: chrome.sender.is_some(),
            comments_bar: super::row_parts::reply_bar_kind(message, session).is_some(),
            ..Self::default()
        }
    }

    /// The same with what the style moves around the picture, as far as this
    /// picture has room for it.
    pub(in crate::ui) fn placed(
        self,
        cx: &App,
        message: &HistoryMessage,
        look: &BubbleLook,
        room: BubbleRoom,
        time: TimeWidth,
        now_ms: u64,
    ) -> Self {
        let sizes = &look.sizes;
        let mut parts = self;
        if !around_picture::moved(sizes) {
            return parts;
        }
        let least = match message.content {
            MessageContent::Sticker(_) => Some(quill::bubble_layout::MAX_STICKER_SIZE),
            MessageContent::VideoNote(_) => Some(quill::bubble_layout::MAX_VIDEO_MESSAGE_SIZE),
            _ if parts.bubbleless(message, look.plain, now_ms)
                && parts.time_on_picture(message, look.plain, now_ms) =>
            {
                Some(around_picture::LEAST_BESIDE)
            }
            _ => None,
        };
        let widest = room.media(!self.header);
        if least.is_some_and(|least| around_picture::beside(time, sizes, widest, least).is_some())
            && message.date > 0
        {
            parts.time = TimePlace::Beside;
        }
        if sizes.media_reactions == ReactionPlace::OnPicture
            && leads(message)
            && !matches!(message.content, MessageContent::Widget(_))
            && has_reactions(message)
        {
            parts.reactions = ReactionPlace::OnPicture;
            let caption = parts.caption_width(cx, message, look, time, now_ms);
            let shown = effective_content(&message.content, message.ephemeral.as_ref());
            let widest = parts.media_max(room, time, sizes);
            let on = parts.time_taken(message, look, time, now_ms);
            let count = message.reaction_chips().len() + 1;
            let fits = single_media_frame(shown, caption, widest)
                .is_some_and(|frame| around_picture::reactions_fit(count, frame, on));
            if !fits {
                parts.reactions = ReactionPlace::Under;
            }
        }
        parts
    }

    /// The widest the row's picture is drawn: what its bubble leaves it, less
    /// a time beside it.
    pub(in crate::ui) fn media_max(
        self,
        room: BubbleRoom,
        time: TimeWidth,
        sizes: &BubbleSizes,
    ) -> i32 {
        let widest = room.media(!self.header);
        widest - self.beside(time, sizes, widest)
    }

    /// What the time takes beside the picture; 0 where it stands on it.
    pub(in crate::ui) fn beside(self, time: TimeWidth, sizes: &BubbleSizes, widest: i32) -> i32 {
        match self.time {
            TimePlace::OnPicture => 0,
            TimePlace::Beside => around_picture::beside(time, sizes, widest, 0).unwrap_or(0),
        }
    }

    /// What the time's pill takes of the picture's width.
    pub(in crate::ui) fn time_taken(
        self,
        message: &HistoryMessage,
        look: &BubbleLook,
        time: TimeWidth,
        now_ms: u64,
    ) -> Pixels {
        match self.time_on_picture(message, look.plain, now_ms) {
            true => time.drawn + px(MEDIA_PILL_CHROME),
            false => px(0.),
        }
    }

    /// Nothing is drawn after the text or the caption, so the time can share
    /// its last line. Views and a signature take a line of their own.
    pub(in crate::ui) fn nothing_after(self, message: &HistoryMessage, now_ms: u64) -> bool {
        let tail = bubble_width::caption_tail(message, self.comments_bar, self.reactions, now_ms);
        !tail.rows_after
            && !tail.footer_own_line
            && message.extras.fact_check.is_none()
            && !super::suggested_post_block::has_suggestion_buttons(message)
    }

    /// Whether the content stands without a bubble, as in Telegram Desktop
    /// (`quill::media_bubble`). A widget keeps it: its color is its page.
    pub(in crate::ui) fn bubbleless(
        self,
        message: &HistoryMessage,
        plain: bool,
        now_ms: u64,
    ) -> bool {
        !plain
            && !matches!(message.content, MessageContent::Widget(_))
            && leads(message)
            && !quill::media_bubble::MediaSurroundings {
                caption: has_caption(message),
                header: self.header,
                sender_name: self.sender_name,
                comments_bar: self.comments_bar,
                keyboard: bubble_width::has_inline_keyboard(message)
                    || super::suggested_post_block::has_suggestion_buttons(message),
                fact_check: message.extras.fact_check.is_some(),
                countdown: message.self_destruct_badge(now_ms).is_some()
                    || message.auto_delete_chip(now_ms).is_some(),
            }
            .needs_bubble()
    }

    /// Whether the time stands on the picture: nothing is under it. Without a
    /// bubble it stays there also with reactions under the picture.
    pub(in crate::ui) fn time_on_picture(
        self,
        message: &HistoryMessage,
        plain: bool,
        now_ms: u64,
    ) -> bool {
        if matches!(message.content, MessageContent::Widget(_)) {
            return !self.header
                && crate::ui::widget_bubble::time_over_widget(message, self.comments_bar);
        }
        !self.header
            && self.time == TimePlace::OnPicture
            && leads(message)
            && message.date > 0
            && (!has_caption(message) || caption_above_media(&message.content))
            && (self.bubbleless(message, plain, now_ms)
                || (self.nothing_after(message, now_ms) && !ends_rtl(message)))
    }

    /// The caption's width as the picture's frame takes it. A time on a small
    /// picture widens it as a caption would.
    pub(in crate::ui) fn caption_width(
        self,
        cx: &App,
        message: &HistoryMessage,
        look: &BubbleLook,
        time: TimeWidth,
        now_ms: u64,
    ) -> i32 {
        let tail = bubble_width::caption_tail(message, self.comments_bar, self.reactions, now_ms);
        let room = bubble_width::caption_ends_bubble(tail).then_some(time.room);
        let caption = bubble_width::caption_width(cx, &message.content, look, room);
        if self.time_on_picture(message, look.plain, now_ms) {
            time.widening_picture(caption, &look.sizes)
        } else {
            caption
        }
    }
}

fn leads(message: &HistoryMessage) -> bool {
    crate::ui::message_media::leads_with_media(effective_content(
        &message.content,
        message.ephemeral.as_ref(),
    ))
}

pub(in crate::ui) fn has_caption(message: &HistoryMessage) -> bool {
    match &message.content {
        MessageContent::Photo(photo) => !photo.caption.is_empty(),
        MessageContent::Document(doc) => !doc.caption.is_empty(),
        MessageContent::Video(video) => !video.caption.is_empty(),
        MessageContent::Animation(animation) => !animation.caption.is_empty(),
        MessageContent::Widget(widget) => !widget.caption.is_empty(),
        _ => false,
    }
}

/// A message ending in a right-to-left line takes its time on a line of its
/// own (Telegram Desktop): that line ends at the bubble's left.
pub(in crate::ui) fn ends_rtl(message: &HistoryMessage) -> bool {
    let text = match effective_content(&message.content, message.ephemeral.as_ref()) {
        MessageContent::Text(text) => &text.text,
        MessageContent::Photo(photo) => &photo.caption,
        MessageContent::Document(doc) => &doc.caption,
        MessageContent::Animation(animation) => &animation.caption,
        MessageContent::Video(video) => &video.caption,
        MessageContent::VoiceNote(note) => &note.caption,
        MessageContent::Audio(audio) => &audio.caption,
        MessageContent::Widget(widget) => &widget.caption,
        _ => return false,
    };
    quill::text::last_line_is_rtl(text)
}
