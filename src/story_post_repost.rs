//! Repost a channel post to a story (tdesktop 7.4.7, the share box's
//! "Repost to Story" tile): which posts can go, and what the card on the
//! story shows. The editor draws the card; the post links back to the
//! message through a channel-post area.
#![deny(clippy::indexing_slicing)]

use crate::state::{ChatSummary, HistoryMessage};
use crate::telegram::envelope::MessageContent;

/// A post can be reposted to a story: a delivered message of a broadcast
/// channel that may be forwarded, and not a poll, contact, dice or
/// service message (tdesktop `CanRepostToStory`).
pub fn can_repost(chat: &ChatSummary, message: &HistoryMessage, protected: bool) -> bool {
    chat.is_channel()
        && !protected
        && !message.pending()
        && message.id.0 > 0
        && reposts(&message.content)
}

/// The content can go on a story card.
pub fn reposts(content: &MessageContent) -> bool {
    !matches!(
        content,
        MessageContent::Action(_)
            | MessageContent::Poll(_)
            | MessageContent::Contact(_)
            | MessageContent::Dice(_)
            | MessageContent::Unsupported { .. }
    )
}

/// The card's text: the message's text or caption, else what the chat
/// list would say about it ("📍 Location").
pub fn card_text(content: &MessageContent) -> String {
    let text = match content {
        MessageContent::Text(text) => &text.text,
        MessageContent::Photo(photo) => &photo.caption,
        MessageContent::Video(video) => &video.caption,
        MessageContent::Animation(animation) => &animation.caption,
        MessageContent::Document(document) => &document.caption,
        MessageContent::Audio(audio) => &audio.caption,
        MessageContent::VoiceNote(note) => &note.caption,
        _ => return content.preview(),
    };
    text.trim().to_string()
}

#[cfg(test)]
#[path = "story_post_repost_tests.rs"]
mod tests;
