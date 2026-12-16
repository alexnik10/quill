//! Failed requests for files, downloads, uploads and the shared-media gallery.
use crate::location_picker::LocationPickerPurpose;
use crate::state::*;

impl Session {
    /// Reacts to a failed media request; called by
    /// [`Session::apply_error`] after the shared handling.
    pub(crate) fn apply_media_error(
        &mut self,
        err: &TdError,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        self.apply_profile_music_error(err, pending);
        // The saved-pause search failed: a healthy reading asks again once
        // the pause (doubling per failure) is over.
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::Media(MediaPurpose::SearchDiskPausedDownloads)
        {
            self.media
                .disk_search
                .failed(pending.id, crate::clock::Instant::now());
        }
        // A place without a tile keeps the coordinate card.
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::GetMapThumbnailFile
        {
            self.media.map_thumbs.failed(pending.id, pending.chat_id);
        }
        if let Some(pending) = pending
            && let RequestPurpose::Media(MediaPurpose::LocationPicker(purpose)) = pending.purpose
        {
            match purpose {
                LocationPickerPurpose::ResolveVenueBot => {
                    self.location.venue_bot_failed(pending.id)
                }
                LocationPickerPurpose::SearchVenues => self.location.venues_failed(pending.id),
                LocationPickerPurpose::MapTile | LocationPickerPurpose::VenueIcon => {
                    self.location.file_answered(pending.id, None)
                }
                LocationPickerPurpose::ResolveWeatherBot | LocationPickerPurpose::Weather => {
                    self.location.weather_answered(pending.id, None, 0)
                }
            }
        }
        // Slice media-shared-gallery: failed gallery-tab fetch — the
        // tab shows the failed state with Retry, never the spinner
        // or the empty state.
        if let Some(RequestPurpose::GetSharedMedia { tab }) = pending.map(|p| p.purpose)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
            && let Some(request) = pending.map(|p| p.id)
        {
            self.media.shared_media.fail(
                chat_id,
                tab,
                request,
                call_request_error_line(err, "Could not load shared media"),
            );
        }
        // The gallery's Gifts tab loads from its own request (Stories fail in
        // the stories error arm, which owns that purpose).
        if let Some(RequestPurpose::Media(MediaPurpose::GetProfileGifts { .. })) =
            pending.map(|p| p.purpose)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
            && let Some(request) = pending.map(|p| p.id)
        {
            self.fail_profile_tab(
                chat_id,
                SharedMediaTab::Gifts,
                request,
                call_request_error_line(err, "Could not load this tab"),
            );
        }
        if let Some(RequestPurpose::Media(MediaPurpose::GetProfileAudios { .. })) =
            pending.map(|p| p.purpose)
            && let Some(user_id) = pending.and_then(|p| p.user_id())
        {
            self.fail_profile_audios(
                user_id,
                pending.map(|p| p.id),
                call_request_error_line(err, "Could not load the playlist"),
            );
        }
        if let Some(RequestPurpose::Media(MediaPurpose::GetSharedMediaMore { tab })) =
            pending.map(|p| p.purpose)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
            && let Some(request) = pending.map(|p| p.id)
        {
            self.media.shared_media.fail_more(
                chat_id,
                tab,
                request,
                call_request_error_line(
                    err,
                    crate::lang::tr(crate::lang::keys::Q_MEDIA_COULD_NOT_LOAD_MORE_MEDIA),
                ),
            );
        }
        if matches!(
            pending.map(|p| p.purpose),
            Some(
                RequestPurpose::Media(MediaPurpose::ToggleAllDownloadsArePaused { .. })
                    | RequestPurpose::Media(MediaPurpose::RemoveAllFilesFromDownloads { .. })
            )
        ) {
            self.messages
                .message_action_note
                .push(call_request_error_line(
                    err,
                    crate::lang::tr(crate::lang::keys::Q_OPS_COULD_NOT_UPDATE_DOWNLOADS),
                ));
        }
    }
}
