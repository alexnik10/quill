//! Request purposes for files, downloads, uploads and the shared-media gallery.
use crate::state::request_purpose::flat_purposes;
use crate::state::*;

/// In-flight requests for files, downloads, uploads and the shared-media gallery; wrapped as
/// [`RequestPurpose::Media`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaPurpose {
    DownloadFile,
    /// MED3: `cancelDownloadFile`. Response is `Ok`.
    CancelDownloadFile,
    /// `deleteFile`: remove TDLib's cached copy after saving a document to
    /// the user's download folder. Response is `Ok`.
    DeleteCachedFile,
    /// Slice media-downloads-pause: `toggleDownloadIsPaused`. Response is
    /// `Ok`; the pause state itself arrives on `updateFileDownload`.
    ToggleDownloadIsPaused,
    /// `toggleAllDownloadsArePaused`: pause or unpause the whole download queue.
    ToggleAllDownloadsArePaused {
        are_paused: bool,
    },
    /// `removeAllFilesFromDownloads`: remove active and/or completed downloads.
    RemoveAllFilesFromDownloads {
        scope: DownloadClearScope,
    },
    /// `searchFileDownloads` for the active downloads, to resume the ones a
    /// low or full disk paused in an earlier TDLib instance. Response is
    /// `foundFileDownloads`.
    SearchDiskPausedDownloads,
    /// The next older `searchChatMessages` page for a gallery tab, asked
    /// for while the media viewer pages toward the end of the list.
    GetSharedMediaMore {
        tab: SharedMediaTab,
    },
    /// The gallery's Gifts tab: `getReceivedGifts` for the open chat's
    /// user or channel. Response is `receivedGifts`.
    GetProfileGifts {
        append: bool,
    },
    /// The gallery's Playlist tab: `getUserProfileAudios`. Response is
    /// `audios`.
    GetProfileAudios {
        append: bool,
    },
    /// "Save to... Profile" on a song: `addProfileAudio`. Response is `Ok`.
    AddProfileAudio {
        file_id: i32,
    },
    /// `isProfileAudio` for a song's menu: `Ok` means it is in the current
    /// user's saved music, a 404 error means it is not.
    IsProfileAudio {
        file_id: i32,
    },
    /// Removing a track from the Playlist page: `removeProfileAudio`.
    RemoveProfileAudio {
        file_id: i32,
    },
    /// Dragging a track on the Playlist page: `setProfileAudioPosition`.
    SetProfileAudioPosition {
        file_id: i32,
    },
    /// "Cancel Upload": `deleteMessages` on a message still being sent.
    CancelUpload,
    /// `getMapThumbnailFile` for a location or venue message. Response is
    /// `file`; the tile's file id is kept per place (`Session::map_thumbs`).
    GetMapThumbnailFile,
    /// Send Location's map picker: its venue bot, venues, tiles and icons.
    LocationPicker(crate::location_picker::LocationPickerPurpose),
}

flat_purposes!(Media(MediaPurpose) {
    DownloadFile,
    CancelDownloadFile,
    DeleteCachedFile,
    ToggleDownloadIsPaused,
    SearchDiskPausedDownloads,
    CancelUpload,
    GetMapThumbnailFile,
});
