//! Connect driver: sending animations, stickers, albums, voice and video notes; speech recognition.
use super::*;

impl<S: JsonSender> ConnectDriver<S> {
    /// `sendMessage` + `inputMessageAnimation` / `inputAnimation` / `inputFileId`.
    pub fn send_animation(
        &mut self,
        chat_id: ChatId,
        animation: AnimationSend,
    ) -> Result<RequestId, ConnectSendError> {
        let place = self.send_place(chat_id);
        self.send_animation_to(chat_id, &place, animation)
    }

    /// [`Self::send_animation`] to `place`, fixed when the user chose it.
    pub fn send_animation_to(
        &mut self,
        chat_id: ChatId,
        place: &SendPlace,
        animation: AnimationSend,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_post = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_post());
        if !can_post || animation.file_id.0 == 0 || self.place_is_closed(chat_id, place) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::SendMessage, Some(chat_id));
        let topic_id = place.topic;
        let animation = AnimationSend {
            topic_id,
            ..animation
        };
        let json = send_animation(extra, chat_id, animation);
        let json = self.place_routed(chat_id, place, json);
        match self.sender.send_json(&json) {
            Ok(()) => {
                let _ = self.cancel_outgoing_typing();
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// `sendMessage` + `inputMessageSticker` / `inputFileId` (Unigram compose).
    pub fn send_sticker(
        &mut self,
        chat_id: ChatId,
        sticker: StickerSend<'_>,
    ) -> Result<RequestId, ConnectSendError> {
        let place = self.send_place(chat_id);
        self.send_sticker_to(chat_id, &place, sticker)
    }

    /// [`Self::send_sticker`] to `place`, fixed when the user chose it.
    pub fn send_sticker_to(
        &mut self,
        chat_id: ChatId,
        place: &SendPlace,
        sticker: StickerSend<'_>,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.sticker_requires_premium(sticker.file_id) && !self.session.my_is_premium() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_post = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_post());
        if !can_post || sticker.file_id.0 <= 0 || self.place_is_closed(chat_id, place) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::SendMessage, Some(chat_id));
        let topic_id = place.topic;
        let sticker = StickerSend {
            topic_id,
            ..sticker
        };
        let json = send_sticker(extra, chat_id, sticker);
        let json = self.place_routed(chat_id, place, json);
        match self.sender.send_json(&json) {
            Ok(()) => {
                let _ = self.cancel_outgoing_typing();
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// `sendMessageAlbum` for 2–10 local photos and/or videos, or 2–10 files.
    /// An album of photos, videos or files to `place`, fixed at Send.
    pub(crate) fn send_album_snapshot_to(
        &mut self,
        place: &SendPlace,
        snapshot: &ComposerSnapshot,
    ) -> Result<RequestId, ConnectSendError> {
        let chat_id = snapshot.chat_id();
        let can_post = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_post());
        if !can_post || !snapshot.is_album() || self.place_is_closed(chat_id, place) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let caption = snapshot.caption();
        let last = snapshot.album().len() - 1;
        // MED4: caption-length gate (same runtime option as single
        // sends — `send_snapshot` returns here before its own check).
        self.check_caption_length(caption)?;
        // Phase B3: same private-chat gate as `send_snapshot` — the timer
        // applies per album item (the schema allows it per
        // `inputMessagePhoto`/`inputMessageVideo`).
        let self_destruct = self
            .session
            .chats
            .get(&chat_id.0)
            .filter(|chat| matches!(chat.kind, ChatKind::Private { .. }))
            .and(snapshot.self_destruct);
        // M1 fix-up: same secret-chat blockquote strip as `send_snapshot`.
        let is_secret = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }));
        let mut contents = Vec::with_capacity(snapshot.album().len());
        for (index, att) in snapshot.album().iter().enumerate() {
            let path = media_options::media_send_path(att, snapshot)
                .ok_or(ConnectSendError::InvalidRequest)?;
            let item_caption = if index == last { caption } else { "" };
            let content =
                match att.kind {
                    AttachmentKind::Photo => input_message_photo(
                        &path,
                        item_caption,
                        snapshot.caption_above_media,
                        self_destruct,
                        is_secret,
                    ),
                    AttachmentKind::Video => {
                        let probe = media_options::video_probe(att, snapshot)?;
                        input_message_video(
                            &path,
                            &VideoSend {
                                duration: probe.duration,
                                width: probe.width,
                                height: probe.height,
                                supports_streaming: probe.supports_streaming,
                                self_destruct,
                            },
                            item_caption,
                            snapshot.caption_above_media,
                            is_secret,
                        )
                    }
                    AttachmentKind::Document => {
                        let thumbnail = att.extras.file_thumbnail.as_ref().map(|thumb| {
                            VideoNoteThumbnailSend {
                                path: thumb.path.to_string_lossy().into_owned(),
                                width: thumb.width,
                                height: thumb.height,
                            }
                        });
                        input_message_document(&path, thumbnail.as_ref(), item_caption, is_secret)
                    }
                    AttachmentKind::VideoNote => return Err(ConnectSendError::InvalidRequest),
                };
            let mut content = match att.kind {
                AttachmentKind::Video => {
                    self.with_attachment_video_options(chat_id, att, snapshot, content)
                }
                _ => content,
            };
            if att.spoiler
                && !is_secret
                && matches!(att.kind, AttachmentKind::Photo | AttachmentKind::Video)
            {
                crate::json_access::set(&mut content, "has_spoiler", serde_json::Value::Bool(true));
            }
            contents.push(content);
        }
        // Slice G1: quote-carrying reply (`inputTextQuote`).
        let reply_to = snapshot.send_reply();
        let extra = self
            .session
            .request(RequestPurpose::SendMessageAlbum, Some(chat_id));
        let topic_id = place.topic;
        let json = send_message_album(extra, chat_id, topic_id, reply_to, contents);
        let json = crate::telegram::requests::with_message_send_options(
            json,
            &snapshot.send_options,
            false,
        );
        let json = self.place_routed(chat_id, place, json);
        match self.sender.send_json(&json) {
            Ok(()) => {
                let _ = self.cancel_outgoing_typing();
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// `sendMessage` + `inputMessageVoiceNote` for a finished local capture,
    /// to the open chat.
    pub fn send_voice_note(
        &mut self,
        draft: &VoiceDraft,
        caption: &str,
        reply_to: Option<SendReply>,
        play_once: bool,
    ) -> Result<RequestId, ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let place = self.send_place(chat_id);
        self.send_voice_note_to(chat_id, &place, draft, caption, reply_to, play_once)
    }

    /// [`Self::send_voice_note`] to `chat_id` and `place`, which need not be
    /// what is open: a recording goes to the chat, topic and thread it was
    /// sent from, even when the user opened another while the file was
    /// finished.
    pub fn send_voice_note_to(
        &mut self,
        chat_id: ChatId,
        place: &SendPlace,
        draft: &VoiceDraft,
        caption: &str,
        reply_to: Option<SendReply>,
        play_once: bool,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_post = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_post());
        if !can_post || self.place_is_closed(chat_id, place) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let path = crate::local_path::pick_send_path(&draft.path)
            .ok_or(ConnectSendError::InvalidRequest)?;
        let path = path.to_string_lossy().into_owned();
        let extra = self
            .session
            .request(RequestPurpose::SendMessage, Some(chat_id));
        let topic_id = place.topic;
        // "Play once" is a self-destruct type, which TDLib accepts in
        // private chats only (the same gate as photos and videos).
        let self_destruct = self
            .session
            .chats
            .get(&chat_id.0)
            .filter(|chat| matches!(chat.kind, ChatKind::Private { .. }))
            .and(play_once.then_some(crate::telegram::requests::SelfDestructSend::Immediately));
        let json = send_voice_note(
            extra,
            chat_id,
            VoiceNoteSend {
                path: &path,
                duration: draft.duration_secs,
                waveform_b64: &draft.waveform_b64(),
                caption,
                reply_to,
                topic_id,
                self_destruct,
            },
        );
        let json = self.place_routed(chat_id, place, json);
        match self.sender.send_json(&json) {
            Ok(()) => {
                let _ = self.cancel_outgoing_typing();
                let _ = self.sync_voice_recording(None, false, 0);
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// `sendMessage` + `inputMessageVideoNote` for a finished camera
    /// capture. Mirrors `send_voice_note`; the draft is already squared
    /// and probed by `VideoNoteCapture::finish`.
    pub fn send_recorded_video_note(
        &mut self,
        draft: &crate::video::VideoNoteDraft,
        reply_to: Option<SendReply>,
    ) -> Result<RequestId, ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let place = self.send_place(chat_id);
        self.send_recorded_video_note_to(chat_id, &place, draft, reply_to)
    }

    /// [`Self::send_recorded_video_note`] to `chat_id` and `place`, which
    /// need not be what is open (see [`Self::send_voice_note_to`]).
    pub fn send_recorded_video_note_to(
        &mut self,
        chat_id: ChatId,
        place: &SendPlace,
        draft: &crate::video::VideoNoteDraft,
        reply_to: Option<SendReply>,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_post = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_post());
        if !can_post || self.place_is_closed(chat_id, place) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let path = crate::local_path::pick_send_path(&draft.path)
            .ok_or(ConnectSendError::InvalidRequest)?;
        let path = path.to_string_lossy().into_owned();
        let thumbnail = draft
            .thumbnail
            .as_ref()
            .map(|thumb| VideoNoteThumbnailSend {
                path: thumb.path.to_string_lossy().into_owned(),
                width: thumb.width,
                height: thumb.height,
            });
        let extra = self
            .session
            .request(RequestPurpose::SendMessage, Some(chat_id));
        let topic_id = place.topic;
        let json = send_video_note(
            extra,
            chat_id,
            topic_id,
            &path,
            &VideoNoteSend {
                duration: draft.duration_secs,
                length: draft.length,
                thumbnail,
            },
            reply_to,
        );
        let json = self.place_routed(chat_id, place, json);
        match self.sender.send_json(&json) {
            Ok(()) => {
                let _ = self.cancel_outgoing_typing();
                let _ = self.sync_video_note_recording(None, false, 0);
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// MED2: `recognizeSpeech` for a voice/video note message. Only real
    /// (non-pending) messages qualify; the transcript arrives later via
    /// `updateMessageContent`. A refused request is an error, never a
    /// faked transcript.
    pub fn recognize_speech(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(message) = self.session.loaded_message(chat_id, message_id) else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if message.pending() || message.id.0 <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        // A second press before TDLib answers shares the request in flight.
        if self.session.requests.has_purpose_for_message(
            RequestPurpose::RecognizeSpeech,
            chat_id,
            message_id,
        ) {
            return Ok(None);
        }
        let extra =
            self.session
                .request_for_message(RequestPurpose::RecognizeSpeech, chat_id, message_id);
        let json = recognize_speech(extra, chat_id, message_id);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// `openMessageContent` when playback of a voice note starts.
    pub fn open_voice_content(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::OpenMessageContent, Some(chat_id));
        let json = open_message_content(extra, chat_id, message_id);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }
}
