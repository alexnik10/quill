//! Screenshot demos of media going up: a video before its first byte, half
//! sent, sent and failed, and albums, files and voice messages at their own
//! progress. Offline: `updateNewMessage` and `updateFile` as TDLib sends
//! them.
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::demo::{demo_file_json, demo_media_allowlist};
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use gpui_kit::{Context, Window};
use quill::diagnostics::DiagnosticSink;
use quill::ids::ChatId;
use quill::telegram::client::copy_and_parse;
use std::sync::Arc;

register_demos![
    DemoSpec::chats(
        "ready-uploads",
        "screenshot demo — videos queued, half sent, failed and sent",
    )
    .setup(QuillApp::demo_uploads),
    DemoSpec::chats(
        "ready-upload-album",
        "screenshot demo — an album, files and a voice message going up",
    )
    .setup(QuillApp::demo_upload_album),
];

/// Every demo file is this many bytes, so the sizes read as real ones.
pub(in crate::ui) const UPLOAD_SIZE: i64 = 12_582_912;

fn picture() -> String {
    demo_media_allowlist()
        .join("demo-gif-still-wide.jpg")
        .to_string_lossy()
        .into_owned()
}

/// `file` `id` of a local file going up with `uploaded` bytes on the server.
pub(in crate::ui) fn uploading_file(id: i32, uploaded: i64) -> String {
    let path = serde_json::to_string(
        &demo_media_allowlist()
            .join("demo-clip-12s.mp4")
            .to_string_lossy(),
    )
    .unwrap_or_default();
    format!(
        r#"{{"@type":"file","id":{id},"size":{UPLOAD_SIZE},"expected_size":{UPLOAD_SIZE},"local":{{"@type":"localFile","path":{path},"can_be_downloaded":true,"can_be_deleted":true,"is_downloading_active":false,"is_downloading_completed":true,"download_offset":0,"downloaded_prefix_size":{UPLOAD_SIZE},"downloaded_size":{UPLOAD_SIZE}}},"remote":{{"@type":"remoteFile","id":"","unique_id":"","is_uploading_active":true,"is_uploading_completed":false,"uploaded_size":{uploaded}}}}}"#
    )
}

/// `updateFile` moving file `id` to `uploaded` bytes.
#[cfg(test)]
pub(in crate::ui) fn upload_progress_update(id: i32, uploaded: i64) -> String {
    format!(
        r#"{{"@type":"updateFile","file":{}}}"#,
        uploading_file(id, uploaded)
    )
}

/// The `sending_state` of a message still going, or failed.
fn sending(failed: bool) -> &'static str {
    if failed {
        r#"{"@type":"messageSendingStateFailed","error":{"@type":"error","code":400,"message":"FILE_PART_MISSING"},"can_retry":true,"need_another_sender":false,"need_another_reply_quote":false,"need_drop_reply":false,"required_paid_message_star_count":0,"retry_after":0}"#
    } else {
        r#"{"@type":"messageSendingStatePending","sending_id":1}"#
    }
}

fn message(id: i64, state: &str, album: i64, content: &str) -> String {
    let album = if album == 0 {
        String::new()
    } else {
        format!(r#","media_album_id":"{album}""#)
    };
    let state = if state.is_empty() {
        String::new()
    } else {
        format!(r#","sending_state":{state}"#)
    };
    format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":11,"is_outgoing":true,"date":1790640000{album}{state},"content":{content}}}}}"#
    )
}

fn caption(text: &str) -> String {
    format!(r#"{{"@type":"formattedText","text":"{text}","entities":[]}}"#)
}

/// A `messageVideo` of `file`, with a thumbnail when `thumb` names a file.
pub(in crate::ui) fn video_content(file: &str, thumb: Option<i32>, text: &str) -> String {
    let thumb = thumb.map_or_else(
        || "null".to_string(),
        |id| {
            format!(
                r#"{{"@type":"thumbnail","format":{{"@type":"thumbnailFormatJpeg"}},"width":320,"height":180,"file":{}}}"#,
                demo_file_json(id, &picture(), true)
            )
        },
    );
    let caption = caption(text);
    format!(
        r#"{{"@type":"messageVideo","video":{{"@type":"video","duration":187,"width":640,"height":360,"file_name":"clip.mp4","mime_type":"video/mp4","has_stickers":false,"supports_streaming":true,"minithumbnail":null,"thumbnail":{thumb},"video":{file}}},"alternative_videos":[],"storyboards":[],"cover":null,"start_timestamp":0,"caption":{caption},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}"#
    )
}

/// A pending (or, with `failed`, failed) video message `id` whose file
/// `file_id` has `uploaded` bytes on the server.
pub(in crate::ui) fn pending_video(
    id: i64,
    album: i64,
    file_id: i32,
    uploaded: i64,
    failed: bool,
    text: &str,
) -> String {
    let file = uploading_file(file_id, uploaded);
    let content = video_content(&file, Some(file_id + 500), text);
    message(id, sending(failed), album, &content)
}

/// A pending file message.
pub(in crate::ui) fn pending_document(id: i64, album: i64, file_id: i32, uploaded: i64) -> String {
    let file = uploading_file(file_id, uploaded);
    let empty = caption("");
    let content = format!(
        r#"{{"@type":"messageDocument","document":{{"@type":"document","file_name":"Quarterly report.pdf","mime_type":"application/pdf","minithumbnail":null,"thumbnail":null,"document":{file}}},"caption":{empty}}}"#
    );
    message(id, sending(false), album, &content)
}

/// A pending voice message.
pub(in crate::ui) fn pending_voice(id: i64, file_id: i32, uploaded: i64) -> String {
    let file = uploading_file(file_id, uploaded);
    let empty = caption("");
    let content = format!(
        r#"{{"@type":"messageVoiceNote","voice_note":{{"@type":"voiceNote","duration":14,"waveform":"","mime_type":"audio/ogg","speech_recognition_result":null,"voice":{file}}},"caption":{empty},"is_listened":false}}"#
    );
    message(id, sending(false), 0, &content)
}

fn video_updates() -> Vec<String> {
    let sent = video_content(
        &demo_file_json(
            944,
            &demo_media_allowlist()
                .join("demo-clip-12s.mp4")
                .to_string_lossy(),
            true,
        ),
        Some(1444),
        "Sent",
    );
    vec![
        pending_video(941, 0, 941, 0, false, "Before the first byte"),
        pending_video(942, 0, 942, UPLOAD_SIZE / 2, false, "Half sent"),
        pending_video(943, 0, 943, UPLOAD_SIZE / 4, true, "Failed"),
        message(944, "", 0, &sent),
    ]
}

fn album_updates() -> Vec<String> {
    vec![
        pending_video(951, 9500, 951, UPLOAD_SIZE * 9 / 10, false, ""),
        pending_video(952, 9500, 952, UPLOAD_SIZE / 3, false, ""),
        pending_video(953, 9500, 953, 0, false, "Three at once"),
        pending_document(954, 9600, 954, UPLOAD_SIZE / 2),
        pending_document(955, 9600, 955, 0),
        pending_voice(956, 956, UPLOAD_SIZE / 5),
    ]
}

impl QuillApp {
    fn demo_uploads(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.apply_demo_uploads(video_updates(), cx);
    }

    fn demo_upload_album(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.apply_demo_uploads(album_updates(), cx);
    }

    /// Put `updates` in chat 11 in place of its seeded messages.
    pub(in crate::ui) fn apply_demo_uploads(
        &mut self,
        updates: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let sink: Arc<dyn DiagnosticSink> = self.demo_ui.sink.clone();
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        self.demo_ui
            .seq
            .store(session.last_seq, std::sync::atomic::Ordering::SeqCst);
        let drop_seed = r#"{"@type":"updateDeleteMessages","chat_id":11,"message_ids":[101,102,103],"is_permanent":true,"from_cache":false}"#;
        for json in updates.iter().map(String::as_str).chain([drop_seed]) {
            if let Some(parsed) = copy_and_parse(json, &self.demo_ui.seq, &sink) {
                session.apply(parsed);
            }
        }
        session.open_chat(ChatId(11));
        // `QUILL_DEMO_THEME`, `_DENSITY`, `_GLASS` and `_FOLDER_RAIL`
        // (`QUILL_DEMO_LAYOUT` applies to every demo).
        self.apply_demo_matrix_env(cx);
        cx.notify();
    }
}
