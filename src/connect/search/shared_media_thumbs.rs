//! The shared-media list's thumbnails (tdesktop `Overview::Layout` asks for a
//! small size of each item near the view and drops it when it scrolls away).
//! They are thumbnails, so the automatic media download settings do not hold
//! them back.
#![deny(clippy::indexing_slicing)]

use super::super::*;
use crate::ids::FileId;

impl<S: JsonSender> ConnectDriver<S> {
    /// `wanted` are the pictures on screen and near it. Asks for the missing
    /// ones, and cancels the ones this list asked for that are not wanted any
    /// more and still on their way.
    pub fn sync_shared_media_thumbs(&mut self, wanted: &[FileId]) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let asked = &self.session.media.shared_media.asked_thumbs;
        let dropped: Vec<FileId> = asked
            .iter()
            .copied()
            .filter(|file| !wanted.contains(file))
            .collect();
        for file in dropped {
            self.session.media.shared_media.asked_thumbs.remove(&file);
            // A download the user started since is theirs.
            let downloads = &self.session.media.downloads;
            if downloads.is_requested(file.0) && !downloads.is_user(file.0) {
                self.cancel_download(file)?;
            }
        }
        for file in wanted {
            if self
                .download_file(*file, THUMB_DOWNLOAD_PRIORITY)?
                .is_some()
            {
                self.session.media.shared_media.asked_thumbs.insert(*file);
            }
        }
        Ok(())
    }
}
