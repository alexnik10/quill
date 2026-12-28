//! The last message's album for the chat list, from the messages the chat's
//! history holds: nothing is asked for and nothing is kept.
#![deny(clippy::indexing_slicing)]

use super::{ChatSummary, HistoryMessage, Session};
use crate::chatlist_style::{ChatPreviewStyle, preview_style};
use crate::telegram::envelope::{MessageContent, MiniThumbnail, effective_content};
use std::sync::Arc;

/// How many pictures of an album the chat list shows.
const PICTURES: usize = 3;
/// Telegram's largest album.
const LARGEST: usize = 10;

/// What a chat's row shows of an album.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlbumPreview {
    /// Its first pictures.
    pub pictures: Vec<Arc<MiniThumbnail>>,
    /// Its caption, wherever in the album it stands.
    pub caption: Option<(String, ChatPreviewStyle)>,
}

impl Session {
    /// The album `chat`'s last message belongs to. `None` for a message
    /// alone, and for a chat whose history is not loaded.
    pub fn last_album(&self, chat: &ChatSummary) -> Option<AlbumPreview> {
        let last = chat.last_message()?.id.0;
        let messages = &self.histories.get(&chat.id.0)?.messages;
        let album = messages.get(&last)?.media_album_id;
        if album == 0 {
            return None;
        }
        let mut items: Vec<&HistoryMessage> = messages
            .range(..=last)
            .rev()
            .take(LARGEST)
            .map(|(_, message)| message)
            .take_while(|message| message.media_album_id == album)
            .collect();
        items.reverse();
        let contents = || {
            items
                .iter()
                .map(|item| effective_content(&item.content, item.ephemeral.as_ref()))
        };
        Some(AlbumPreview {
            pictures: contents()
                .filter_map(preview_picture)
                .take(PICTURES)
                .collect(),
            caption: contents()
                .find(|content| has_caption(content))
                .map(|content| {
                    let text = content.preview();
                    let style = preview_style(content, &text);
                    (text, style)
                }),
        })
    }
}

/// The small picture of a photo or video that may be shown at once.
pub fn preview_picture(content: &MessageContent) -> Option<Arc<MiniThumbnail>> {
    let mini = match content {
        MessageContent::Photo(photo) if !photo.is_secret && !photo.has_spoiler => {
            photo.minithumbnail.as_ref()
        }
        MessageContent::Video(video) if !video.is_secret && !video.has_spoiler => {
            video.minithumbnail.as_ref()
        }
        _ => None,
    };
    mini.filter(|mini| !mini.data.is_empty())
        .cloned()
        .map(Arc::new)
}

fn has_caption(content: &MessageContent) -> bool {
    match content {
        MessageContent::Photo(photo) => !photo.caption.is_empty(),
        MessageContent::Video(video) => !video.caption.is_empty(),
        MessageContent::Document(document) => !document.caption.is_empty(),
        MessageContent::Audio(audio) => !audio.caption.is_empty(),
        _ => false,
    }
}

#[cfg(test)]
#[path = "album_preview_tests.rs"]
mod tests;
