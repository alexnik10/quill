//! Where the upload behind a message stands, as its bubble draws it (tdesktop
//! `history_view_document.cpp`, `history_view_gif.cpp`). Derived from the
//! message and `updateFile` on every draw, never stored.
#![deny(clippy::indexing_slicing)]

use crate::ids::FileId;
use crate::state::{FileMap, HistoryMessage, SendState};
use crate::telegram::envelope::{MessageContent, ServiceAction};

/// The upload of an outgoing message that is not on the server yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadView {
    /// Nothing has gone up yet.
    Queued { total: i64 },
    /// `done` of `total` bytes are on the server.
    Progress { done: i64, total: i64 },
    /// The whole file is up and the server has not confirmed the message.
    Processing { total: i64 },
    /// The send failed; `can_retry` says whether `resendMessages` may try.
    Failed { can_retry: bool },
}

impl UploadView {
    /// The ring's fill, 0 to 1; `None` while there is no measure and it spins.
    pub fn fraction(&self) -> Option<f32> {
        match *self {
            Self::Progress { done, total } if total > 0 => {
                Some((done as f32 / total as f32).clamp(0.0, 1.0))
            }
            Self::Processing { .. } => Some(1.0),
            _ => None,
        }
    }
}

/// The file a media message uploads; `None` for content without one.
pub fn upload_file_id(content: &MessageContent) -> Option<FileId> {
    let id = match content {
        MessageContent::Photo(photo) => photo.largest_size()?.file_id,
        MessageContent::Video(video) => video.file_id,
        MessageContent::Animation(animation) => animation.file_id,
        MessageContent::VideoNote(note) => note.file_id,
        MessageContent::VoiceNote(note) => note.file_id,
        MessageContent::Audio(audio) => audio.file_id,
        MessageContent::Document(doc) => doc.file_id,
        _ => return None,
    };
    (id.0 != 0).then_some(id)
}

/// Every file `content` uploads: several for a paid media album, whose
/// items each show their own progress.
pub fn upload_file_ids(content: &MessageContent) -> Vec<FileId> {
    if let MessageContent::Action(action) = content
        && let ServiceAction::PaidMedia { unlocked, .. } = action.as_ref()
    {
        return unlocked.iter().filter_map(upload_file_id).collect();
    }
    upload_file_id(content).into_iter().collect()
}

/// Whether a message of `content` still being sent can be cancelled: a media
/// message, or a paid album uploading its items.
pub fn can_cancel_send(content: &MessageContent) -> bool {
    crate::message_menu::media_target(content).is_some() || !upload_file_ids(content).is_empty()
}

/// The state of `file`, uploading for a message not yet on the server.
/// `None` when the server had the file before: nothing goes up, so there is
/// no progress to show.
pub fn file_upload_view(file: FileId, files: &FileMap) -> Option<UploadView> {
    let id = file.0;
    let Some(file) = files.get(&id) else {
        return Some(UploadView::Queued { total: 0 });
    };
    let total = file.display_size();
    Some(match file.local.uploaded_size() {
        Some(done) if done > 0 && done < total => UploadView::Progress { done, total },
        Some(done) if done > 0 => UploadView::Processing { total },
        Some(_) => UploadView::Queued { total },
        // TDLib gives a file its unique id once the server has all of it.
        None if file.remote_unique_id.is_empty() => UploadView::Queued { total },
        None if files.was_uploading(id) => UploadView::Processing { total },
        None => return None,
    })
}

/// The upload `message`'s bubble shows: none once it is on the server, for
/// a message without a file, and for a send that uploads nothing.
pub fn upload_view(message: &HistoryMessage, files: &FileMap) -> Option<UploadView> {
    if !message.is_outgoing {
        return None;
    }
    let file = upload_file_id(&message.content)?;
    match message.send {
        SendState::Delivered => None,
        SendState::Failed { can_retry } => Some(UploadView::Failed { can_retry }),
        SendState::Unconfirmed => {
            let view = file_upload_view(file, files)?;
            let forwarded =
                message.forward_info.is_some() && !matches!(view, UploadView::Progress { .. });
            (!forwarded).then_some(view)
        }
    }
}
