//! Screenshot demo for progressive video streaming (`ready-video-streaming`):
//! opens the media viewer on a `supports_streaming: true` video before full
//! download completes, showing buffered ranges on the scrubber.

use crate::ui::app::QuillApp;
use crate::ui::demo::{demo_media_allowlist, demo_thumb_png_path, seed_ready_media_session};
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::diagnostics::DiagnosticSink;
use quill::ids::{ChatId, MessageId};
use quill::telegram::client::copy_and_parse;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

register_demos![
    DemoSpec::ready(
        "ready-video-streaming",
        seed_ready_media_session,
        "screenshot demo — progressive video streaming with buffered scrubber"
    )
    .setup(|app, window, cx| app.demo_video_streaming(window, cx)),
];

const CHAT: i64 = 11;
const STREAM_MSG: i64 = 295;
const STREAM_THUMB_FILE: i32 = 2950;
const STREAM_CLIP_FILE: i32 = 2951;

fn seed_streaming_video(
    session: &mut quill::state::Session,
    sink: &Arc<dyn DiagnosticSink>,
    seq: &AtomicU64,
) {
    let fixture = std::env::var("QUILL_DEMO_STREAM_CLIP")
        .ok()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| demo_media_allowlist().join("demo-clip.mp4"));
    let size = std::fs::metadata(&fixture).map_or(1_000_000i64, |m| m.len() as i64);
    let pct = std::env::var("QUILL_DEMO_STREAM_PREFIX_PCT")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .map_or(45, |p| p.clamp(1, 99));
    let prefix = (size * pct / 100).max(1);
    let thumb_path = demo_thumb_png_path();
    let clip_path = fixture.to_string_lossy().into_owned();

    let update = json!({
        "@type": "updateNewMessage",
        "message": {
            "id": STREAM_MSG,
            "chat_id": CHAT,
            "is_outgoing": false,
            "date": 1790633000,
            "content": {
                "@type": "messageVideo",
                "video": {
                    "@type": "video",
                    "duration": 12,
                    "width": 640,
                    "height": 360,
                    "file_name": "stream-demo.mp4",
                    "mime_type": "video/mp4",
                    "has_stickers": false,
                    "supports_streaming": true,
                    "minithumbnail": null,
                    "thumbnail": {
                        "@type": "thumbnail",
                        "format": { "@type": "thumbnailFormatJpeg" },
                        "width": 240,
                        "height": 140,
                        "file": {
                            "@type": "file",
                            "id": STREAM_THUMB_FILE,
                            "size": 4096,
                            "expected_size": 4096,
                            "local": {
                                "@type": "localFile",
                                "path": thumb_path,
                                "can_be_downloaded": true,
                                "can_be_deleted": false,
                                "is_downloading_active": false,
                                "is_downloading_completed": true,
                                "download_offset": 0,
                                "downloaded_prefix_size": 4096,
                                "downloaded_size": 4096
                            },
                            "remote": {
                                "@type": "remoteFile",
                                "id": "r-thumb",
                                "unique_id": "u-thumb",
                                "is_uploading_active": false,
                                "is_uploading_completed": true,
                                "uploaded_size": 4096
                            }
                        }
                    },
                    "video": {
                        "@type": "file",
                        "id": STREAM_CLIP_FILE,
                        "size": size,
                        "expected_size": size,
                        "local": {
                            "@type": "localFile",
                            "path": clip_path,
                            "can_be_downloaded": true,
                            "can_be_deleted": false,
                            "is_downloading_active": true,
                            "is_downloading_completed": false,
                            "download_offset": 0,
                            "downloaded_prefix_size": prefix,
                            "downloaded_size": prefix
                        },
                        "remote": {
                            "@type": "remoteFile",
                            "id": "r-stream",
                            "unique_id": "u-stream",
                            "is_uploading_active": false,
                            "is_uploading_completed": true,
                            "uploaded_size": size
                        }
                    }
                },
                "alternative_videos": [],
                "storyboards": [],
                "cover": null,
                "start_timestamp": 0,
                "caption": {
                    "@type": "formattedText",
                    "text": "Progressive video stream (45% buffered)",
                    "entities": []
                },
                "show_caption_above_media": false,
                "has_spoiler": false,
                "is_secret": false
            }
        }
    })
    .to_string();

    if let Some(parsed) = copy_and_parse(&update, seq, sink) {
        session.apply(parsed);
    }
}

impl QuillApp {
    fn demo_video_streaming(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.demo_session.as_mut() {
            self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            let sink: Arc<dyn DiagnosticSink> = self.demo_ui.sink.clone();
            seed_streaming_video(session, &sink, &self.demo_ui.seq);
        }
        self.open_media_viewer(ChatId(CHAT), MessageId(STREAM_MSG), cx);
        let hover = std::env::var("QUILL_DEMO_HOVER_FRACTION")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .map_or(0.45, |f| f.clamp(0.0, 1.0));
        self.viewer.controls.hover = Some(hover);
        self.set_note(StatusNote::silent(
            "screenshot demo — progressive video streaming",
        ));
        cx.notify();
    }
}
