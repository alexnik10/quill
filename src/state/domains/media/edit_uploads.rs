//! The files of media edits still out (`editMessageMedia`): TDLib keeps the
//! old content on the message until the new file is up, so this is how the
//! bubble knows which upload is its own.
#![deny(clippy::indexing_slicing)]

use crate::composer::EditMediaKind;
use crate::ids::{ChatId, FileId, MessageId, RequestId};
use crate::state::RequestRegistry;
use crate::telegram::envelope::ParsedFile;
use std::path::{Path, PathBuf};

/// One media edit: live for as long as its `request` is unanswered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditUpload {
    pub request: RequestId,
    pub chat_id: ChatId,
    pub message_id: MessageId,
    /// The kind of media going up, which the cancelling edit must match.
    pub kind: EditMediaKind,
    /// The file handed to TDLib, resolved by [`EditUploads::start`].
    pub path: PathBuf,
    /// TDLib's id for it, once a `file` object named the path. `None` can
    /// last: TDLib may know the content under another path.
    pub file: Option<FileId>,
    pub stage: EditUploadStage,
}

/// What Quill wants of the edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditUploadStage {
    #[default]
    Wanted,
    /// A newer edit is replacing it: TDLib's "canceled" answer to it is
    /// what was asked, not a failure to report.
    Cancelling,
}

#[derive(Debug, Default, Clone)]
pub struct EditUploads(Vec<EditUpload>);

impl EditUploads {
    /// Track `upload`, forgetting the edits `requests` no longer waits for.
    pub fn start(&mut self, mut upload: EditUpload, requests: &RequestRegistry) {
        upload.path = resolved(&upload.path);
        self.0.retain(|held| requests.get(held.request).is_some());
        self.0.push(upload);
    }

    /// A `file` object, uploading or not (the server may have had it
    /// already): tie it to the edit that handed its path over.
    pub(crate) fn note_file(&mut self, file: &ParsedFile) {
        let waiting = |held: &EditUpload| held.file.is_none();
        if file.local.path().is_empty() || !self.0.iter().any(waiting) {
            return;
        }
        let path = resolved(Path::new(file.local.path()));
        for held in &mut self.0 {
            if held.file.is_none() && held.path == path {
                held.file = Some(file.id);
            }
        }
    }

    /// The message whose edit uploads file `id`.
    pub(crate) fn message_uploading(&self, id: i32) -> Option<(ChatId, MessageId)> {
        self.0
            .iter()
            .find(|held| held.file == Some(FileId(id)))
            .map(|held| (held.chat_id, held.message_id))
    }

    /// The file of the edit sent as `request`.
    pub(crate) fn file_of(&self, request: RequestId) -> Option<FileId> {
        self.0.iter().find(|held| held.request == request)?.file
    }

    /// The edit sent as `request` is being replaced to cancel it.
    pub fn cancelling(&mut self, request: RequestId) {
        for held in &mut self.0 {
            if held.request == request {
                held.stage = EditUploadStage::Cancelling;
            }
        }
    }

    pub(crate) fn is_cancelling(&self, request: RequestId) -> bool {
        self.0
            .iter()
            .any(|held| held.request == request && held.stage == EditUploadStage::Cancelling)
    }

    /// The edit of this message still out.
    pub fn of(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        requests: &RequestRegistry,
    ) -> Option<&EditUpload> {
        self.0.iter().find(|held| {
            held.chat_id == chat_id
                && held.message_id == message_id
                && requests.get(held.request).is_some()
        })
    }
}

/// `path` as the file system names it. TDLib reports a local file by its
/// `realpath` (`GetFullPathNameW` on Windows), which need not be the spelling
/// Quill handed over: `/var` is `/private/var` on a Mac. Both sides go through
/// this, so links, case, short names and `\\?\` prefixes compare equal.
fn resolved(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
