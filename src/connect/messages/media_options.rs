//! Connect driver: the send box's media options (tdesktop `SendFilesBox`):
//! photos scaled to the quality limit, a video's cover and start frame, a
//! GIF sent with its caption, and paid media.
use super::*;
use crate::composer::{
    ComposerAttachment, ComposerSnapshot, cover_send_path, paid_media_fits, send_path_for,
    session_allows_cover, session_allows_paid_media,
};
use crate::telegram::requests::{
    LocalAnimation, PaidMediaItem, input_message_paid_media, send_paid_media, with_thumbnail,
    with_video_options,
};
use crate::video::VideoProbe;

/// The path a file goes out with: the one prepared in the background, else
/// (a snapshot nobody prepared) worked out here, which can wait on ffmpeg.
pub(super) fn media_send_path(
    attachment: &ComposerAttachment,
    snapshot: &ComposerSnapshot,
) -> Option<String> {
    snapshot
        .prepared_file(&attachment.path)
        .and_then(|file| file.send_path.clone())
        .or_else(|| send_path_for(attachment, snapshot.media))
}

/// The probe of a video sent as a video: prepared, else read now.
pub(super) fn video_probe(
    attachment: &ComposerAttachment,
    snapshot: &ComposerSnapshot,
) -> Result<VideoProbe, ConnectSendError> {
    match snapshot
        .prepared_file(&attachment.path)
        .and_then(|file| file.video)
    {
        Some(probe) => Ok(probe),
        None => crate::video::probe_local_video(&attachment.path)
            .map_err(|_| ConnectSendError::InvalidRequest),
    }
}

/// What `inputVideoNote` needs for a round video: prepared, else read now.
pub(super) fn video_note(
    attachment: &ComposerAttachment,
    snapshot: &ComposerSnapshot,
) -> Result<VideoNoteSend, ConnectSendError> {
    let (probe, thumbnail) = match snapshot
        .prepared_file(&attachment.path)
        .and_then(|file| file.note.clone())
    {
        Some(note) => (note.probe, note.thumbnail),
        None => (
            crate::video::probe_local_video_note(&attachment.path)
                .map_err(|_| ConnectSendError::InvalidRequest)?,
            crate::video::write_video_note_thumbnail(&attachment.path),
        ),
    };
    Ok(VideoNoteSend {
        duration: probe.duration,
        length: probe.length,
        thumbnail: thumbnail.map(|thumb| VideoNoteThumbnailSend {
            path: thumb.path.to_string_lossy().into_owned(),
            width: thumb.width,
            height: thumb.height,
        }),
    })
}

/// The picture made in the background for this file, on `content`.
pub(super) fn with_prepared_thumbnail(
    content: serde_json::Value,
    media: &str,
    attachment: &ComposerAttachment,
    snapshot: &ComposerSnapshot,
) -> serde_json::Value {
    match snapshot
        .prepared_file(&attachment.path)
        .and_then(|file| file.thumbnail.as_ref())
    {
        Some(thumbnail) => with_thumbnail(content, media, thumbnail),
        None => content,
    }
}

/// The cover picked for a video, when the chat takes covers.
fn cover_path(
    session: &crate::state::Session,
    chat_id: ChatId,
    attachment: &ComposerAttachment,
) -> Option<String> {
    let cover = attachment.extras.cover.as_deref()?;
    if !session_allows_cover(session, chat_id) {
        return None;
    }
    let path = cover_send_path(cover)?;
    Some(path.to_string_lossy().into_owned())
}

/// Size and length of a GIF file (or an edited video sent as one): prepared,
/// else read now. TDLib takes the real values from the file, so an
/// unreadable probe sends zeros.
pub(super) fn local_animation(
    attachment: &ComposerAttachment,
    snapshot: &ComposerSnapshot,
) -> LocalAnimation {
    let size = snapshot
        .prepared_file(&attachment.path)
        .and_then(|file| file.animation)
        .unwrap_or_else(|| {
            crate::video::probe_with_ffprobe(&attachment.path, false).map_or_else(
                Default::default,
                |probe| crate::composer::AnimationSize {
                    duration: probe.duration,
                    width: probe.width,
                    height: probe.height,
                },
            )
        });
    LocalAnimation {
        duration: size.duration,
        width: size.width,
        height: size.height,
    }
}

impl<S: JsonSender> ConnectDriver<S> {
    /// Put the video's picture, cover and start frame on a built
    /// `inputMessageVideo`.
    pub(super) fn with_attachment_video_options(
        &self,
        chat_id: ChatId,
        attachment: &ComposerAttachment,
        snapshot: &ComposerSnapshot,
        content: serde_json::Value,
    ) -> serde_json::Value {
        let cover = cover_path(&self.session, chat_id, attachment);
        let content = with_video_options(
            content,
            cover.as_deref(),
            attachment.extras.start_timestamp(),
        );
        with_prepared_thumbnail(content, "video", attachment, snapshot)
    }

    /// [`Self::with_attachment_video_options`] for a built `sendMessage`.
    pub(super) fn with_video_options_json(
        &self,
        chat_id: ChatId,
        attachment: &ComposerAttachment,
        snapshot: &ComposerSnapshot,
        json: String,
    ) -> String {
        match serde_json::from_str::<serde_json::Value>(&json) {
            Ok(mut value) => {
                let content = value
                    .get_mut("input_message_content")
                    .map(serde_json::Value::take)
                    .unwrap_or_default();
                let content =
                    self.with_attachment_video_options(chat_id, attachment, snapshot, content);
                crate::json_access::set(&mut value, "input_message_content", content);
                value.to_string()
            }
            Err(_) => json,
        }
    }

    /// The GIF's picture on a built `sendMessage`.
    pub(super) fn with_animation_thumbnail_json(
        &self,
        attachment: &ComposerAttachment,
        snapshot: &ComposerSnapshot,
        json: String,
    ) -> String {
        match serde_json::from_str::<serde_json::Value>(&json) {
            Ok(mut value) => {
                let content = value
                    .get_mut("input_message_content")
                    .map(serde_json::Value::take)
                    .unwrap_or_default();
                let content = with_prepared_thumbnail(content, "animation", attachment, snapshot);
                crate::json_access::set(&mut value, "input_message_content", content);
                value.to_string()
            }
            Err(_) => json,
        }
    }

    /// `sendMessage` + `inputMessagePaidMedia`: the photos and videos of the
    /// snapshot go out as one message behind a price in Stars. Only for a
    /// channel that allows paid media (tdesktop `canPostPaidMedia`).
    pub(super) fn send_paid_media_snapshot_to(
        &mut self,
        place: &SendPlace,
        snapshot: &ComposerSnapshot,
    ) -> Result<RequestId, ConnectSendError> {
        let chat_id = snapshot.chat_id();
        let stars = snapshot.media.paid_stars;
        if !(1..=self.session.messages.paid_media_star_max).contains(&stars)
            || !session_allows_paid_media(&self.session, chat_id)
            || self.place_is_closed(chat_id, place)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let attachments: &[ComposerAttachment] = snapshot.content.attachments();
        if !paid_media_fits(attachments, true) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let caption = snapshot.caption();
        self.check_caption_length(caption)?;
        let mut paths = Vec::with_capacity(attachments.len());
        let mut videos = Vec::with_capacity(attachments.len());
        for attachment in attachments {
            paths.push(
                media_send_path(attachment, snapshot).ok_or(ConnectSendError::InvalidRequest)?,
            );
            videos.push(match attachment.kind {
                AttachmentKind::Video => Some(video_probe(attachment, snapshot)?),
                _ => None,
            });
        }
        let covers: Vec<Option<String>> = attachments
            .iter()
            .map(|attachment| cover_path(&self.session, chat_id, attachment))
            .collect();
        let items: Vec<PaidMediaItem<'_>> = attachments
            .iter()
            .zip(&videos)
            .zip(&paths)
            .zip(&covers)
            .map(|(((attachment, video), path), cover)| match *video {
                Some(probe) => PaidMediaItem::Video {
                    path,
                    duration: probe.duration,
                    width: probe.width,
                    height: probe.height,
                    supports_streaming: probe.supports_streaming,
                    cover: cover.as_deref(),
                    start_timestamp: attachment.extras.start_timestamp(),
                    thumbnail: snapshot
                        .prepared_file(&attachment.path)
                        .and_then(|file| file.thumbnail.as_ref()),
                },
                None => PaidMediaItem::Photo { path },
            })
            .collect();
        let is_secret = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }));
        let content = input_message_paid_media(
            stars,
            &items,
            caption,
            snapshot.caption_above_media,
            is_secret,
        );
        let extra = self
            .session
            .request(RequestPurpose::SendMessage, Some(chat_id));
        let topic_id = place.topic;
        let json = send_paid_media(extra, chat_id, topic_id, snapshot.send_reply(), content);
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
}
