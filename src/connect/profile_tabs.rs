//! Connect driver: the shared-media gallery's profile tabs (Stories, Gifts,
//! Playlist), their counts for the tab bar, and the Photos / Videos split.
use super::*;
use crate::ids::ChatId;
use crate::state::{MediaPurpose, RequestPurpose, SharedMediaTab};
use crate::telegram::envelope::{ChatKind, MessageSender};
use crate::telegram::requests::{
    EXTRA_COUNT_FILTERS, get_user_profile_audios, is_profile_audio, remove_profile_audio,
    send_saved_audio, set_profile_audio_position,
};
use crate::telegram::requests_premium::get_received_gifts;

/// Rows per page of the Stories and Gifts tabs and the playlist.
const PROFILE_PAGE: i32 = 30;

impl<S: JsonSender> ConnectDriver<S> {
    /// The gifts owner of a chat, when its kind has gifts.
    fn profile_owner(&self, chat_id: ChatId) -> Option<MessageSender> {
        let chat = self.session.chats.get(&chat_id.0)?;
        match chat.kind {
            ChatKind::Private { user_id } if user_id.0 > 0 => {
                Some(MessageSender::User { user_id: user_id.0 })
            }
            ChatKind::Supergroup {
                is_channel: true, ..
            } => Some(MessageSender::Chat { chat_id: chat.id.0 }),
            _ => None,
        }
    }

    /// Fetch the first page of the open gallery's profile tabs and the
    /// message counts, so the tab bar knows which tabs to show. Tabs that
    /// were fetched before are left alone.
    pub fn fetch_profile_tabs(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(chat_id) = self.session.media.shared_media.chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        self.fetch_gallery_counts(chat_id, crate::ids::TopicId::None)?;
        let Some(kind) = self.session.chats.get(&chat_id.0).map(|c| c.kind.clone()) else {
            return Ok(());
        };
        for tab in [SharedMediaTab::Stories, SharedMediaTab::Gifts] {
            let idle = self
                .session
                .media
                .shared_media
                .tabs
                .get(tab.index())
                .is_some_and(|state| state.status.is_idle());
            if tab.available_in(&kind) && idle {
                // A failed send leaves that tab hidden; the others still load.
                let _ = self.fetch_profile_tab(tab, false);
            }
        }
        Ok(())
    }

    /// The info panel's media counts plus the gallery's extra filters
    /// (`EXTRA_COUNT_FILTERS`), on every gallery open: the counts shown stay
    /// until their new answers replace them.
    pub(super) fn fetch_gallery_counts(
        &mut self,
        chat_id: ChatId,
        topic: crate::ids::TopicId,
    ) -> Result<(), ConnectSendError> {
        self.fetch_media_counts_of(chat_id, topic)?;
        let base = crate::telegram::requests::MEDIA_COUNT_FILTERS.len() as u8;
        self.send_chat_message_counts(chat_id, topic, base, &EXTRA_COUNT_FILTERS)?;
        Ok(())
    }

    /// One page of Stories, Gifts or Playlist for the open gallery.
    /// `append` asks for the page after the loaded ones.
    pub fn fetch_profile_tab(
        &mut self,
        tab: SharedMediaTab,
        append: bool,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() || tab.lists_messages() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(chat_id) = self.session.media.shared_media.chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let Some(owner) = self.profile_owner(chat_id) else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if append && !self.session.media.shared_media.profile_more_askable(tab) {
            return Ok(());
        }
        let next_offset = self
            .session
            .media
            .shared_media
            .tabs
            .get(tab.index())
            .map(|state| state.next_offset.clone())
            .unwrap_or_default();
        let result = match tab {
            SharedMediaTab::Stories => {
                let from = if append {
                    self.session
                        .stories
                        .chat_page_stories
                        .get(&chat_id.0)
                        .and_then(|page| page.story_ids.iter().copied().min())
                        .unwrap_or(0)
                } else {
                    0
                };
                self.fetch_gallery_stories_page(chat_id, from, PROFILE_PAGE, append)
                    .map(|_| ())
            }
            SharedMediaTab::Gifts => {
                let extra = self.session.request(
                    RequestPurpose::Media(MediaPurpose::GetProfileGifts { append }),
                    Some(chat_id),
                );
                let gallery = &mut self.session.media.shared_media;
                if append {
                    gallery.begin_profile_more(tab, extra);
                } else {
                    gallery.begin_profile_fetch(tab, extra);
                }
                let offset = if append { next_offset.as_str() } else { "" };
                let json = get_received_gifts(extra, owner, offset, PROFILE_PAGE);
                self.send_profile_request(extra, &json)
            }
            _ => Err(ConnectSendError::InvalidRequest),
        };
        if result.is_err() {
            self.session.media.shared_media.fail_profile_unsent(
                tab,
                append,
                "Could not send the request.".to_string(),
            );
        }
        result
    }

    /// Fetch a user's saved music: the first page once, or the next page
    /// (`append`). Shown by the profile's music button and the Playlist page.
    pub fn fetch_playlist(&mut self, user_id: i64, append: bool) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() || user_id <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let playlist = self.session.media.playlists.entry(user_id).or_default();
        // The first page is asked once: never asked, or a change outdated it.
        if playlist.loading()
            || (!append && !playlist.asks_first_page())
            || (append && !playlist.has_more())
        {
            return Ok(());
        }
        let offset = if append {
            playlist.tracks().len() as i32
        } else {
            0
        };
        let extra = self.session.request_for_user(
            RequestPurpose::Media(MediaPurpose::GetProfileAudios { append }),
            user_id,
        );
        if let Some(playlist) = self.session.media.playlists.get_mut(&user_id) {
            playlist.list.begin(extra, append);
        }
        let json = get_user_profile_audios(extra, user_id, offset, PROFILE_PAGE);
        let sent = self.send_profile_request(extra, &json);
        if sent.is_err() {
            self.session.fail_profile_audios(
                user_id,
                None,
                "Could not send the request.".to_string(),
            );
        }
        sent
    }

    /// The Playlist page opens: ask for the user's playlist. When nothing
    /// can go out (offline, no user) the page shows a failure with Retry,
    /// not Loading for good.
    pub fn open_playlist(&mut self, user_id: i64) {
        if self.fetch_playlist(user_id, false).is_err() {
            let empty = self
                .session
                .media
                .playlists
                .get(&user_id)
                .is_none_or(|playlist| playlist.error().is_none() && playlist.tracks().is_empty());
            if empty {
                self.session.fail_profile_audios(
                    user_id,
                    None,
                    "Could not send the request.".to_string(),
                );
            }
        }
    }

    /// Retry after the first page failed: forget the failure and ask again.
    /// When nothing goes out the failure and its Retry stay.
    pub fn retry_playlist(&mut self, user_id: i64) {
        let failed = match self.session.media.playlists.get(&user_id) {
            Some(playlist) if playlist.error().is_some() && playlist.tracks().is_empty() => {
                self.session.media.playlists.remove(&user_id)
            }
            _ => None,
        };
        if self.fetch_playlist(user_id, false).is_err()
            && let Some(failed) = failed
        {
            self.session.media.playlists.insert(user_id, failed);
        }
    }

    /// Ask whether a song is in the saved music (`isProfileAudio`), once, so
    /// the "Save to..." menu knows whether to offer the profile. A song's
    /// answer is kept; 404 means it is not saved.
    pub fn check_profile_audio(
        &mut self,
        file_id: crate::ids::FileId,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() || !self.session.needs_profile_audio_check(file_id) {
            return Ok(());
        }
        let extra = self.session.request(
            RequestPurpose::Media(MediaPurpose::IsProfileAudio { file_id: file_id.0 }),
            None,
        );
        let json = is_profile_audio(extra, file_id.0);
        self.send_profile_request(extra, &json)?;
        self.session.begin_profile_audio_check(file_id, extra);
        Ok(())
    }

    /// Remove a track from your own playlist (`removeProfileAudio`).
    pub fn remove_profile_audio_track(
        &mut self,
        file_id: crate::ids::FileId,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() || file_id.0 <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.local_remove_profile_audio(file_id);
        let extra = self.session.request(
            RequestPurpose::Media(MediaPurpose::RemoveProfileAudio { file_id: file_id.0 }),
            None,
        );
        let json = remove_profile_audio(extra, file_id.0);
        let sent = self.send_profile_request(extra, &json);
        if sent.is_err() {
            self.session.playlist_change_unsent(file_id.0);
        }
        sent
    }

    /// Move the track at `from` to `to` in your own playlist
    /// (`setProfileAudioPosition`). Nothing is sent for equal or missing
    /// positions.
    pub fn move_profile_audio_track(
        &mut self,
        from: usize,
        to: usize,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some((file_id, after)) = self.session.local_move_profile_audio(from, to) else {
            return Ok(());
        };
        let extra = self.session.request(
            RequestPurpose::Media(MediaPurpose::SetProfileAudioPosition { file_id }),
            None,
        );
        let json = set_profile_audio_position(extra, file_id, after);
        let sent = self.send_profile_request(extra, &json);
        if sent.is_err() {
            self.session.playlist_change_unsent(file_id);
        }
        sent
    }

    /// "Save to... Saved Messages" for a track on someone's Playlist page:
    /// the track goes to your Saved Messages as a new audio message.
    pub fn send_track_to_saved_messages(
        &mut self,
        file_id: crate::ids::FileId,
    ) -> Result<crate::ids::RequestId, ConnectSendError> {
        let Some(me) = self.session.my_user_id else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let track = self
            .session
            .media
            .playlists
            .values()
            .flat_map(|playlist| playlist.tracks())
            .find(|track| track.file_id == file_id)
            .cloned();
        let Some(track) = track.filter(|_| self.chats_path_active()) else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let chat_id = ChatId(me);
        let extra = self
            .session
            .request(RequestPurpose::SendMessage, Some(chat_id));
        let json = send_saved_audio(
            extra,
            chat_id,
            file_id.0,
            track.duration,
            &track.title,
            &track.performer,
        );
        self.send_json_request(extra, &json)
    }

    /// Load the playlists again after a failed change.
    pub fn refresh_stale_playlists(&mut self) -> Result<(), ConnectSendError> {
        for user_id in self.session.take_stale_playlists() {
            self.fetch_playlist(user_id, false)?;
        }
        Ok(())
    }

    /// Download the thumbnails the Stories and Gifts grids asked for.
    pub fn maybe_download_profile_thumbs(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        // Data saver asks for none; the queue is dropped so it does not pile
        // up (a reopened tab asks again).
        let due = self.session.take_profile_thumbs();
        if self.session.settings.media_prefs.data_saver {
            return Ok(());
        }
        // One refused download does not drop the rest of the queue.
        let mut first_error = None;
        for file_id in due {
            if let Err(err) = self.download_file(file_id, THUMB_DOWNLOAD_PRIORITY) {
                first_error.get_or_insert(err);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn send_profile_request(
        &mut self,
        extra: crate::ids::RequestId,
        json: &str,
    ) -> Result<(), ConnectSendError> {
        let sent = self.sender.send_json(json);
        if sent.is_err() {
            self.session.requests.take(extra);
        }
        sent
    }

    /// Show Photos and Videos as two tabs (`split`) or as one Media tab,
    /// fetching the tab the gallery moves to.
    pub fn set_shared_media_split(&mut self, split: bool) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let counts = self
            .session
            .media
            .shared_media
            .chat_id()
            .and_then(|id| {
                let topic = self.session.media.shared_media.topic;
                self.session.media.chat_media_counts.get(&(id.0, topic))
            })
            .cloned();
        let moved = self
            .session
            .media
            .shared_media
            .set_media_split(split, counts.as_ref());
        if let Some((tab, true)) = moved {
            self.fetch_shared_media(tab)?;
        }
        Ok(())
    }
}
