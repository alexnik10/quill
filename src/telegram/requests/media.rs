use super::{
    SelfDestructSend, SendReply, formatted_caption, message_topic_value, self_destruct_type_value,
    send_reply_value,
};
use crate::ids::TopicId;
use crate::ids::{ChatId, FileId, MessageId, RequestId};
use serde_json::{Value, json};

/// `downloadFile` (TDLib 1.8.67). `synchronous: false` returns the current
/// `file` immediately; progress continues on `updateFile`.
/// `getMapThumbnailFile` (TDLib 1.8.67, `schema/td_api.tl:15998`): the
/// static map tile of a location message. `width` / `height` are 16..=1024
/// and `scale` 1..=3; `chat_id` is the chat the message is in (TDLib uses
/// it for rate limiting). Response is `file`.
#[allow(clippy::too_many_arguments)]
pub fn get_map_thumbnail_file(
    extra: RequestId,
    latitude: f64,
    longitude: f64,
    zoom: i32,
    width: i32,
    height: i32,
    scale: i32,
    chat_id: ChatId,
) -> String {
    json!({
        "@type": "getMapThumbnailFile",
        "@extra": extra.as_extra(),
        "location": {
            "@type": "location",
            "latitude": latitude,
            "longitude": longitude,
            "horizontal_accuracy": 0.0,
        },
        "zoom": zoom.clamp(13, 20),
        "width": width.clamp(16, 1024),
        "height": height.clamp(16, 1024),
        "scale": scale.clamp(1, 3),
        "chat_id": chat_id.0,
    })
    .to_string()
}

pub fn download_file(extra: RequestId, file_id: FileId, priority: i32) -> String {
    download_file_range(extra, file_id, priority, 0)
}

/// `downloadFile` of the first `limit` bytes (`limit` 0 = the whole file;
/// schema: "downloaded ... before the download will automatically be
/// canceled"). Used to preload a video prefix.
pub fn download_file_range(extra: RequestId, file_id: FileId, priority: i32, limit: i64) -> String {
    download_file_at(extra, file_id, priority, 0, limit)
}

/// `downloadFile` starting at `offset` for `limit` bytes (`limit` 0 = to
/// the end of the file). Used for progressive video streaming and seeks.
pub fn download_file_at(
    extra: RequestId,
    file_id: FileId,
    priority: i32,
    offset: i64,
    limit: i64,
) -> String {
    json!({
        "@type": "downloadFile",
        "@extra": extra.as_extra(),
        "file_id": file_id.0,
        "priority": priority,
        "offset": offset.max(0),
        "limit": limit.max(0),
        "synchronous": false,
    })
    .to_string()
}

/// `cancelDownloadFile` (TDLib 1.8.67, schema :13990-13991): "Stops the
/// downloading of a file. If a file has already been downloaded, does
/// nothing." `only_if_pending: false` cancels an in-flight download (TGX
/// `cancelDownloadOrUploadFile`); `true` only stops one that hasn't started.
pub fn cancel_download_file(extra: RequestId, file_id: FileId, only_if_pending: bool) -> String {
    json!({
        "@type": "cancelDownloadFile",
        "@extra": extra.as_extra(),
        "file_id": file_id.0,
        "only_if_pending": only_if_pending,
    })
    .to_string()
}

/// `deleteFile` (TDLib 1.8.67): deletes a file from TDLib's local cache.
pub fn delete_file(extra: RequestId, file_id: FileId) -> String {
    json!({
        "@type": "deleteFile",
        "@extra": extra.as_extra(),
        "file_id": file_id.0,
    })
    .to_string()
}

/// `addFileToDownloads` (TDLib 1.8.67, schema :14036-14040). Adds the file
/// to the persistent download list (answer: `file`); pause/resume only
/// exists for listed files (`toggleDownloadIsPaused`) — one-shot
/// `downloadFile` has no pause parameter (MED3 evidence, DECISIONS.md).
pub fn add_file_to_downloads(
    extra: RequestId,
    file_id: FileId,
    chat_id: ChatId,
    message_id: MessageId,
    priority: i32,
) -> String {
    json!({
        "@type": "addFileToDownloads",
        "@extra": extra.as_extra(),
        "file_id": file_id.0,
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "priority": priority,
    })
    .to_string()
}

/// `searchFileDownloads` (schema line 15086) for the active downloads
/// only, paused ones included (answer: `foundFileDownloads`).
pub fn search_active_file_downloads(extra: RequestId, limit: i32) -> String {
    json!({
        "@type": "searchFileDownloads",
        "@extra": extra.as_extra(),
        "query": "",
        "only_active": true,
        "only_completed": false,
        "offset": "",
        "limit": limit,
    })
    .to_string()
}

/// `toggleDownloadIsPaused` (TDLib 1.8.67, schema :14041-14044): pause or
/// resume a file in the persistent download list.
pub fn toggle_download_is_paused(extra: RequestId, file_id: FileId, is_paused: bool) -> String {
    json!({
        "@type": "toggleDownloadIsPaused",
        "@extra": extra.as_extra(),
        "file_id": file_id.0,
        "is_paused": is_paused,
    })
    .to_string()
}

/// `removeFileFromDownloads` (TDLib 1.8.67, schema :14049-14050): removes a
/// file from the persistent download list, stopping its download.
pub fn remove_file_from_downloads(
    extra: RequestId,
    file_id: FileId,
    delete_from_cache: bool,
) -> String {
    json!({
        "@type": "removeFileFromDownloads",
        "@extra": extra.as_extra(),
        "file_id": file_id.0,
        "delete_from_cache": delete_from_cache,
    })
    .to_string()
}

/// `toggleAllDownloadsArePaused` (TDLib 1.8.67, `schema/td_api.tl:16111`):
/// pauses (`true`) or unpauses (`false`) all files in the download list.
pub fn toggle_all_downloads_are_paused(extra: RequestId, are_paused: bool) -> String {
    json!({
        "@type": "toggleAllDownloadsArePaused",
        "@extra": extra.as_extra(),
        "are_paused": are_paused,
    })
    .to_string()
}

/// `removeAllFilesFromDownloads` (TDLib 1.8.67, `schema/td_api.tl:16120`):
/// removes active and/or completed files from the persistent download list.
pub fn remove_all_files_from_downloads(
    extra: RequestId,
    scope: crate::state::DownloadClearScope,
    delete_from_cache: bool,
) -> String {
    let (only_active, only_completed) = scope.flags();
    json!({
        "@type": "removeAllFilesFromDownloads",
        "@extra": extra.as_extra(),
        "only_active": only_active,
        "only_completed": only_completed,
        "delete_from_cache": delete_from_cache,
    })
    .to_string()
}

/// `inputMessagePhoto` body (TDLib 1.8.67). Shared by `sendMessage` and `sendMessageAlbum`.
pub fn input_message_photo(
    path: &str,
    caption: &str,
    caption_above: bool,
    self_destruct: Option<SelfDestructSend>,
    strip_blockquote: bool,
) -> Value {
    json!({
        "@type": "inputMessagePhoto",
        "photo": {
            "@type": "inputPhoto",
            "photo": {
                "@type": "inputFileLocal",
                "path": path
            },
            "thumbnail": Value::Null,
            "video": Value::Null,
            "added_sticker_file_ids": [],
            "width": 0,
            "height": 0
        },
        "caption": formatted_caption(caption, strip_blockquote),
        "show_caption_above_media": caption_above,
        "self_destruct_type": self_destruct_type_value(self_destruct),
        "has_spoiler": false
    })
}

/// `sendMessage` + `inputMessagePhoto` / `inputPhoto` / `inputFileLocal` (1.8.67).
/// `path` must already be an explicitly picked local file — never a JSON `local.path`.
#[allow(clippy::too_many_arguments)] // `strip_blockquote` is pure pass-through to `input_message_photo`
pub fn send_photo(
    extra: RequestId,
    chat_id: ChatId,
    topic_id: Option<TopicId>,
    path: &str,
    caption: &str,
    caption_above: bool,
    reply_to: Option<SendReply>,
    self_destruct: Option<SelfDestructSend>,
    strip_blockquote: bool,
) -> String {
    json!({
        "@type": "sendMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "topic_id": message_topic_value(topic_id),
        "reply_to": send_reply_value(reply_to.as_ref()),
        "options": Value::Null,
        "reply_markup": Value::Null,
        "input_message_content": input_message_photo(path, caption, caption_above, self_destruct, strip_blockquote)
    })
    .to_string()
}

/// Fields for `inputVideo` (TDLib 1.8.67). Thumbnail stays null: the schema says
/// pass null to skip thumbnail uploading, and TDLib fills one for small files.
pub struct VideoSend {
    pub duration: i32,
    pub width: i32,
    pub height: i32,
    pub supports_streaming: bool,
    /// Phase B3: `inputMessageVideo.self_destruct_type` (schema 1.8.67
    /// line 6128 — private chats only).
    pub self_destruct: Option<SelfDestructSend>,
}

/// `inputMessageVideo` body (TDLib 1.8.67). Shared by `sendMessage` and `sendMessageAlbum`.
pub fn input_message_video(
    path: &str,
    video: &VideoSend,
    caption: &str,
    caption_above: bool,
    strip_blockquote: bool,
) -> Value {
    json!({
        "@type": "inputMessageVideo",
        "video": {
            "@type": "inputVideo",
            "video": {
                "@type": "inputFileLocal",
                "path": path
            },
            "thumbnail": Value::Null,
            "cover": Value::Null,
            "start_timestamp": 0,
            "added_sticker_file_ids": [],
            "duration": video.duration,
            "width": video.width,
            "height": video.height,
            "supports_streaming": video.supports_streaming
        },
        "caption": formatted_caption(caption, strip_blockquote),
        "show_caption_above_media": caption_above,
        "self_destruct_type": self_destruct_type_value(video.self_destruct),
        "has_spoiler": false
    })
}

/// `inputVideoNote.thumbnail` / `inputDocument.thumbnail` when a JPEG was
/// written locally. `None` is JSON null
/// (schema: pass null to skip thumbnail uploading).
pub struct VideoNoteThumbnailSend {
    pub path: String,
    pub width: i32,
    pub height: i32,
}

/// Fields for `inputVideoNote` (TDLib 1.8.67). `duration` is 0–60. `length` is
/// the square side, positive and at most 640.
pub struct VideoNoteSend {
    pub duration: i32,
    pub length: i32,
    pub thumbnail: Option<VideoNoteThumbnailSend>,
}

fn input_video_note_thumbnail(thumb: Option<&VideoNoteThumbnailSend>) -> Value {
    match thumb {
        Some(thumb) => json!({
            "@type": "inputThumbnail",
            "thumbnail": {
                "@type": "inputFileLocal",
                "path": thumb.path
            },
            "width": thumb.width,
            "height": thumb.height
        }),
        None => Value::Null,
    }
}

/// `sendMessage` + `inputMessageVideoNote` / `inputVideoNote` / `inputFileLocal` (1.8.67).
/// No caption: the constructor is `video_note` and `self_destruct_type` only.
/// `path` must already be an explicitly picked local file.
pub fn send_video_note(
    extra: RequestId,
    chat_id: ChatId,
    topic_id: Option<TopicId>,
    path: &str,
    note: &VideoNoteSend,
    reply_to: Option<SendReply>,
) -> String {
    json!({
        "@type": "sendMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "topic_id": message_topic_value(topic_id),
        "reply_to": send_reply_value(reply_to.as_ref()),
        "options": Value::Null,
        "reply_markup": Value::Null,
        "input_message_content": {
            "@type": "inputMessageVideoNote",
            "video_note": {
                "@type": "inputVideoNote",
                "video_note": {
                    "@type": "inputFileLocal",
                    "path": path
                },
                "thumbnail": input_video_note_thumbnail(note.thumbnail.as_ref()),
                "duration": note.duration,
                "length": note.length
            },
            "self_destruct_type": Value::Null
        }
    })
    .to_string()
}

/// `sendMessage` + `inputMessageVideo` / `inputVideo` / `inputFileLocal` (1.8.67).
/// `path` must already be an explicitly picked local file — never a JSON `local.path`.
#[allow(clippy::too_many_arguments)] // `strip_blockquote` is pure pass-through to `input_message_video`
pub fn send_video(
    extra: RequestId,
    chat_id: ChatId,
    topic_id: Option<TopicId>,
    path: &str,
    video: &VideoSend,
    caption: &str,
    caption_above: bool,
    reply_to: Option<SendReply>,
    strip_blockquote: bool,
) -> String {
    json!({
        "@type": "sendMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "topic_id": message_topic_value(topic_id),
        "reply_to": send_reply_value(reply_to.as_ref()),
        "options": Value::Null,
        "reply_markup": Value::Null,
        "input_message_content": input_message_video(path, video, caption, caption_above, strip_blockquote)
    })
    .to_string()
}

/// `sendMessageAlbum` (TDLib 1.8.67). 2–10 contents, same `show_caption_above_media`.
/// Caption sits on the last item (`show_caption_above_media` is false).
pub fn send_message_album(
    extra: RequestId,
    chat_id: ChatId,
    topic_id: Option<TopicId>,
    reply_to: Option<SendReply>,
    input_message_contents: Vec<Value>,
) -> String {
    json!({
        "@type": "sendMessageAlbum",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "topic_id": message_topic_value(topic_id),
        "reply_to": send_reply_value(reply_to.as_ref()),
        "options": Value::Null,
        "input_message_contents": input_message_contents
    })
    .to_string()
}

/// `inputMessageDocument` body (TDLib 1.8.67). Shared by `sendMessage` and `editMessageMedia`.
pub fn input_message_document(
    path: &str,
    thumbnail: Option<&VideoNoteThumbnailSend>,
    caption: &str,
    strip_blockquote: bool,
) -> Value {
    json!({
        "@type": "inputMessageDocument",
        "document": {
            "@type": "inputDocument",
            "document": {
                "@type": "inputFileLocal",
                "path": path
            },
            "thumbnail": input_video_note_thumbnail(thumbnail),
            "disable_content_type_detection": false
        },
        "caption": formatted_caption(caption, strip_blockquote)
    })
}

/// `inputMessageAudio` body (TDLib 1.8.67, `schema/td_api.tl:6430`). Only
/// used by `editMessageMedia`: duration, title and performer are left for
/// TDLib/the server to fill from the file (the schema allows 0 / empty).
pub fn input_message_audio(path: &str, caption: &str, strip_blockquote: bool) -> Value {
    json!({
        "@type": "inputMessageAudio",
        "audio": {
            "@type": "inputAudio",
            "audio": {
                "@type": "inputFileLocal",
                "path": path
            },
            "album_cover_thumbnail": Value::Null,
            "duration": 0,
            "title": "",
            "performer": ""
        },
        "caption": formatted_caption(caption, strip_blockquote)
    })
}

/// B5: the `inputMessage*` content for one `editMessageMedia` replacement.
/// `video` is required for `EditMediaKind::Video`. Spoilers apply to
/// photos and videos only; secret chats force the caption below.
pub fn edit_media_content(
    replacement: &crate::composer::EditMediaReplacement,
    path: &str,
    caption: &str,
    caption_above: bool,
    video: Option<&VideoSend>,
    strip_blockquote: bool,
) -> Option<Value> {
    use crate::composer::EditMediaKind;
    let mut content = match replacement.kind {
        EditMediaKind::Photo => {
            input_message_photo(path, caption, caption_above, None, strip_blockquote)
        }
        EditMediaKind::Video => {
            input_message_video(path, video?, caption, caption_above, strip_blockquote)
        }
        EditMediaKind::Document => input_message_document(path, None, caption, strip_blockquote),
        EditMediaKind::Audio => input_message_audio(path, caption, strip_blockquote),
    };
    if replacement.spoiler
        && matches!(
            replacement.kind,
            EditMediaKind::Photo | EditMediaKind::Video
        )
    {
        crate::json_access::set(&mut content, "has_spoiler", Value::Bool(true));
    }
    Some(content)
}

/// `editMessageMedia` (TDLib 1.8.67, `schema/td_api.tl:12722`): replace the
/// media of an own message. `input_message_content` is an
/// `inputMessagePhoto|Video|Document|Audio|Animation` and carries the
/// caption too. `reply_markup` null (bots only).
pub fn edit_message_media(
    extra: RequestId,
    chat_id: ChatId,
    message_id: MessageId,
    input_message_content: Value,
) -> String {
    json!({
        "@type": "editMessageMedia",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "message_id": message_id.0,
        "reply_markup": Value::Null,
        "input_message_content": input_message_content
    })
    .to_string()
}

/// `sendMessage` + `inputMessageDocument` / `inputDocument` / `inputFileLocal` (1.8.67).
/// `path` must already be an explicitly picked local file — never a JSON `local.path`.
#[allow(clippy::too_many_arguments)] // `strip_blockquote` is pure pass-through to `input_message_document`
pub fn send_document(
    extra: RequestId,
    chat_id: ChatId,
    topic_id: Option<TopicId>,
    path: &str,
    thumbnail: Option<&VideoNoteThumbnailSend>,
    caption: &str,
    reply_to: Option<SendReply>,
    strip_blockquote: bool,
) -> String {
    json!({
        "@type": "sendMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "topic_id": message_topic_value(topic_id),
        "reply_to": send_reply_value(reply_to.as_ref()),
        "options": Value::Null,
        "reply_markup": Value::Null,
        "input_message_content": input_message_document(path, thumbnail, caption, strip_blockquote)
    })
    .to_string()
}

/// `sendMessage` + `inputMessageVoiceNote` / `inputVoiceNote` / `inputFileLocal`.
/// `path` must already be an explicitly recorded or picked file.
/// `waveform_b64` is the 5-bit waveform as TDLib `bytes` (base64); empty if unknown.
/// Voice-note send parameters. Bundled into a struct so the send constructor
/// stays under clippy's argument limit as topic/reply support grows.
pub struct VoiceNoteSend<'a> {
    pub path: &'a str,
    pub duration: i32,
    pub waveform_b64: &'a str,
    pub caption: &'a str,
    pub reply_to: Option<SendReply>,
    /// Parity slice 4: forum topic the send is addressed to (`None` = no topic).
    pub topic_id: Option<TopicId>,
    /// "Play once": `messageSelfDestructTypeImmediately` (private chats
    /// only; the driver strips it elsewhere). `None` sends a normal note.
    pub self_destruct: Option<SelfDestructSend>,
}

/// `sendMessage` + `inputMessageVoiceNote` / `inputVoiceNote` / `inputFileLocal`.
/// `path` must already be an explicitly recorded or picked file.
/// `waveform_b64` is the 5-bit waveform as TDLib `bytes` (base64); empty if unknown.
pub fn send_voice_note(extra: RequestId, chat_id: ChatId, voice: VoiceNoteSend<'_>) -> String {
    let caption_json = if voice.caption.is_empty() {
        Value::Null
    } else {
        json!({
            "@type": "formattedText",
            "text": voice.caption,
            "entities": []
        })
    };
    json!({
        "@type": "sendMessage",
        "@extra": extra.as_extra(),
        "chat_id": chat_id.0,
        "topic_id": message_topic_value(voice.topic_id),
        "reply_to": send_reply_value(voice.reply_to.as_ref()),
        "options": Value::Null,
        "reply_markup": Value::Null,
        "input_message_content": {
            "@type": "inputMessageVoiceNote",
            "voice_note": {
                "@type": "inputVoiceNote",
                "voice_note": {
                    "@type": "inputFileLocal",
                    "path": voice.path
                },
                "duration": voice.duration,
                "waveform": voice.waveform_b64
            },
            "caption": caption_json,
            "self_destruct_type": self_destruct_type_value(voice.self_destruct)
        }
    })
    .to_string()
}
