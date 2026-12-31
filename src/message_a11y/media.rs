//! Media attachment and card formatting for `message_a11y`.
#![deny(clippy::indexing_slicing)]

use super::{MediaItemA11y, format_duration_text, text};
use crate::ids::FileId;
use crate::lang::{keys, tr, trn};
use crate::media_spoiler::media_key;
use crate::state::{DownloadStatusView, HistoryMessage};
use crate::telegram::envelope::{LinkPreview, MessageContent, PollType, format_size_text};
use crate::text::{Revealed, TextEntity};

/// Spoken download status for non-ready files (`Done` is omitted uniformly).
fn download_status_label(status: DownloadStatusView) -> Option<&'static str> {
    match status {
        DownloadStatusView::Done => None,
        DownloadStatusView::Downloading => Some(tr(keys::SR_MESSAGE_DOWNLOADING)),
        DownloadStatusView::Paused => Some(tr(keys::Q_OPS_DOWNLOAD_PAUSED)),
        DownloadStatusView::Failed => Some(tr(keys::Q_OPS_DOWNLOAD_FAILED)),
        DownloadStatusView::Idle => Some(tr(keys::SR_MESSAGE_NOT_DOWNLOADED)),
    }
}

/// The media header line parts and the formatted body/caption lines.
pub(super) fn content_parts(
    message: &HistoryMessage,
    content: &MessageContent,
    revealed: &Revealed,
    file_status: &dyn Fn(FileId) -> (DownloadStatusView, Option<i64>),
) -> (Vec<String>, Vec<String>) {
    let msg_key = (message.chat_id.0, message.id.0 as u64);
    let media_spoiler_covered = |has_spoiler: bool| {
        has_spoiler && !revealed.spoiler_shown(&media_key(message.chat_id, message.id))
    };
    let mut parts: Vec<String> = Vec::new();
    let format_caption = |caption: &str, entities: &[TextEntity]| -> Vec<String> {
        if caption.is_empty() {
            Vec::new()
        } else {
            text::format_formatted_text(caption, entities, 0, msg_key, true, revealed)
        }
    };

    #[allow(clippy::too_many_arguments)]
    let attachment = |kind: &str,
                      view_once: bool,
                      spoiler: bool,
                      file_id: FileId,
                      not_played: bool,
                      song: Option<(&str, &str)>,
                      name: Option<&str>,
                      duration: i32| {
        let mut out = vec![kind.to_string()];
        if view_once {
            out.push(tr(keys::Q_MEDIA_VIEW_ONCE).to_string());
        }
        if spoiler {
            out.push(tr(keys::SR_MESSAGE_SPOILER).to_string());
        }
        let (status, size) = file_status(file_id);
        if let Some(label) = download_status_label(status) {
            out.push(label.to_string());
        }
        if not_played {
            out.push(tr(keys::SR_MESSAGE_NOT_PLAYED).to_string());
        }
        if let Some((performer, title)) = song {
            out.extend(
                [performer, title]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .map(str::to_string),
            );
        }
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            out.push(name.to_string());
        }
        if duration > 0 {
            out.push(format_duration_text(i64::from(duration)));
        }
        if let Some(size) = size.filter(|&size| size > 0) {
            out.push(format_size_text(size));
        }
        out
    };

    let body = match content {
        MessageContent::Text(msg_text) => text::format_formatted_text(
            &msg_text.text,
            &msg_text.entities,
            0,
            msg_key,
            false,
            revealed,
        ),
        MessageContent::RichMessage(rich) => text::format_rich_message(rich, msg_key, revealed),
        MessageContent::VoiceNote(note) => {
            parts = attachment(
                tr(keys::IN_DLG_AUDIO),
                false,
                false,
                note.file_id,
                !note.is_listened,
                None,
                None,
                note.duration,
            );
            format_caption(&note.caption, &note.caption_entities)
        }
        MessageContent::VideoNote(note) => {
            parts = attachment(
                tr(keys::IN_DLG_VIDEO_MESSAGE),
                note.is_secret,
                false,
                note.file_id,
                !note.is_viewed,
                None,
                None,
                note.duration,
            );
            Vec::new()
        }
        MessageContent::Audio(audio) => {
            parts = attachment(
                tr(keys::IN_DLG_AUDIO_FILE),
                false,
                false,
                audio.file_id,
                false,
                Some((&audio.performer, &audio.title)),
                None,
                audio.duration,
            );
            format_caption(&audio.caption, &audio.caption_entities)
        }
        MessageContent::Video(video) => {
            parts = attachment(
                tr(keys::IN_DLG_VIDEO),
                video.is_secret,
                media_spoiler_covered(video.has_spoiler),
                video.file_id,
                false,
                None,
                Some(&video.file_name),
                video.duration,
            );
            format_caption(&video.caption, &video.caption_entities)
        }
        MessageContent::Animation(animation) => {
            parts = attachment(
                tr(keys::Q_MEDIA_GIF),
                animation.is_secret,
                media_spoiler_covered(animation.has_spoiler),
                animation.file_id,
                false,
                None,
                Some(&animation.file_name),
                animation.duration,
            );
            format_caption(&animation.caption, &animation.caption_entities)
        }
        MessageContent::Sticker(sticker) => {
            let mut out = vec![tr(keys::IN_DLG_STICKER).to_string()];
            if !sticker.emoji.is_empty() {
                out.push(sticker.emoji.clone());
            }
            let (status, size) = file_status(sticker.file_id);
            if let Some(label) = download_status_label(status) {
                out.push(label.to_string());
            }
            if let Some(size) = size.filter(|&size| size > 0) {
                out.push(format_size_text(size));
            }
            parts = out;
            Vec::new()
        }
        MessageContent::Document(doc) => {
            parts = attachment(
                tr(keys::IN_DLG_FILE),
                false,
                false,
                doc.file_id,
                false,
                None,
                Some(&doc.file_name),
                0,
            );
            format_caption(&doc.caption, &doc.caption_entities)
        }
        MessageContent::Photo(photo) => {
            parts.push(tr(keys::IN_DLG_PHOTO).to_string());
            if photo.is_secret {
                parts.push(tr(keys::Q_MEDIA_VIEW_ONCE).to_string());
            }
            if media_spoiler_covered(photo.has_spoiler) {
                parts.push(tr(keys::SR_MESSAGE_SPOILER).to_string());
            }
            if !(photo.is_secret && photo.sizes.is_empty()) {
                let any_done = photo
                    .sizes
                    .iter()
                    .any(|size| file_status(size.file_id).0 == DownloadStatusView::Done);
                if !any_done
                    && let Some(id) = photo.open_file_id()
                    && let Some(label) = download_status_label(file_status(id).0)
                {
                    parts.push(label.to_string());
                }
            }
            format_caption(&photo.caption, &photo.caption_entities)
        }
        MessageContent::Call {
            is_video,
            discard_reason,
            duration,
        } => {
            parts.push(crate::telegram::envelope::call_entry_label(
                *is_video,
                discard_reason,
                *duration,
                message.is_outgoing,
            ));
            if *duration > 0 {
                parts.push(format_duration_text(i64::from(*duration)));
            }
            Vec::new()
        }
        MessageContent::Poll(poll) => {
            let poll = &poll.poll;
            parts.push(
                if matches!(poll.poll_type, PollType::Quiz { .. }) {
                    tr(keys::POLLS_PUBLIC_QUIZ)
                } else {
                    tr(keys::IN_DLG_POLL)
                }
                .to_string(),
            );
            if !poll.question.is_empty() {
                parts.push(poll.question.clone());
            }
            if poll.is_closed {
                parts.push(tr(keys::SR_CHAT_COLUMN_CLOSED).to_string());
            }
            parts.push(trn(keys::POLLS_VOTES_COUNT, poll.total_voter_count));
            Vec::new()
        }
        MessageContent::Contact(contact) => {
            let name = contact.display_name();
            if !name.is_empty() {
                parts.push(name);
            }
            if !contact.phone_number.is_empty() {
                parts.push(contact.phone_number.clone());
            }
            Vec::new()
        }
        MessageContent::Location(location) => {
            parts.push(
                if location.live.is_some() {
                    tr(keys::LIVE_LOCATION)
                } else {
                    tr(keys::SR_MESSAGE_COLUMN_LOCATION)
                }
                .to_string(),
            );
            Vec::new()
        }
        MessageContent::Venue(venue) => {
            parts.push(tr(keys::SR_MESSAGE_COLUMN_LOCATION).to_string());
            if !venue.title.is_empty() {
                parts.push(venue.title.clone());
            }
            Vec::new()
        }
        MessageContent::Widget(widget) => {
            parts.push(tr(keys::IN_DLG_WIDGET).to_string());
            if widget.caption.is_empty() {
                Vec::new()
            } else {
                vec![widget.caption.clone()]
            }
        }
        MessageContent::Game(game) => {
            if !game.title.is_empty() {
                parts.push(game.title.clone());
            }
            Vec::new()
        }
        MessageContent::Invoice(invoice) => {
            if !invoice.title.is_empty() {
                parts.push(invoice.title.clone());
            }
            parts.push(format!(
                "{} {}",
                invoice.currency,
                format_amount(invoice.total_amount)
            ));
            Vec::new()
        }
        MessageContent::Checklist(checklist) => {
            if !checklist.list.title.is_empty() {
                parts.push(checklist.list.title.clone());
            }
            Vec::new()
        }
        MessageContent::Dice(dice) => {
            parts.push(dice.emoji.clone());
            Vec::new()
        }
        other => {
            let preview = other.preview();
            if !preview.is_empty() {
                parts.push(preview);
            }
            Vec::new()
        }
    };
    (parts, body)
}

/// tdesktop `QString::number(amount / 100.0, 'f', 2)`.
fn format_amount(amount: i64) -> String {
    let sign = if amount < 0 { "-" } else { "" };
    let abs = amount.unsigned_abs();
    format!("{sign}{}.{:02}", abs / 100, abs % 100)
}

/// Accessible label for an album tile button (`album_tile`):
/// `{Type} [N of M][, {duration}][, {item caption}]`.
pub fn album_tile_a11y_label(content: &MessageContent, item: Option<&MediaItemA11y>) -> String {
    let kind = match content {
        MessageContent::Photo(_) => tr(keys::IN_DLG_PHOTO),
        MessageContent::Video(_) => tr(keys::IN_DLG_VIDEO),
        MessageContent::Animation(_) => tr(keys::Q_MEDIA_GIF),
        _ => tr(keys::IN_DLG_FILE),
    };
    let head = match item.and_then(MediaItemA11y::position_label) {
        Some(pos) => format!("{kind} {pos}"),
        None => kind.to_string(),
    };
    let mut parts = vec![head];
    if let MessageContent::Video(video) = content
        && video.duration > 0
    {
        parts.push(format_duration_text(i64::from(video.duration)));
    }
    if let Some(caption) = item.and_then(MediaItemA11y::caption_text) {
        parts.push(caption.to_string());
    }
    parts.join(", ")
}

/// Contextual accessible label for an interactive media spoiler reveal button:
/// `Reveal spoiler, {Type} [N of M][, {duration}][, {item caption}]`.
pub fn media_spoiler_a11y_label(content: &MessageContent, item: Option<&MediaItemA11y>) -> String {
    format!(
        "{}, {}",
        tr(keys::Q_MISC_REVEAL_SPOILER),
        album_tile_a11y_label(content, item)
    )
}

/// Accessible label for a [`LinkPreview`] card (`Role::Link`):
/// `Link preview: {SiteName}, {Title}, {Description}, {button_label}` (empty
/// parts omitted; falls back to `display_url` / `url`, or plain `Link preview`).
pub fn link_preview_a11y_label(preview: &LinkPreview, now: i64) -> String {
    let mut parts: Vec<String> = Vec::new();
    let site = preview.site_name.replace('\n', " ");
    let site = site.trim();
    if !site.is_empty() {
        parts.push(site.to_string());
    }
    let title = preview.title.replace('\n', " ");
    let title = title.trim();
    if !title.is_empty() {
        parts.push(title.to_string());
    }
    let description = preview.description.trim();
    if !description.is_empty() {
        parts.push(description.to_string());
    }
    if parts.is_empty() {
        let display = if preview.display_url.trim().is_empty() {
            preview.url.trim()
        } else {
            preview.display_url.trim()
        };
        if !display.is_empty() {
            parts.push(display.to_string());
        }
    }
    if let Some(button) = preview.button_label(now) {
        let button = button.trim();
        if !button.is_empty() {
            parts.push(button.to_string());
        }
    }
    let prefix = tr(keys::Q_CHAT_LINK_PREVIEW);
    if parts.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}: {}", parts.join(", "))
    }
}
