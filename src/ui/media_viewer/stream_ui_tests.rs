//! GPUI UI tests for progressive video streaming in the media viewer.
use super::navigation::wheel_ui_tests::new_app;
use quill::ids::{ChatId, FileId, MessageId};
use quill::media_viewer::{ViewerVideoStart, decide_viewer_video_start_with_stream};
use std::sync::Arc;

fn seed_video_message(
    app: &gpui_kit::Entity<crate::ui::app::QuillApp>,
    cx: &mut gpui_kit::VisualTestContext,
    msg_id: i64,
    file_id: i32,
    supports_streaming: bool,
    size: i64,
) {
    let json = serde_json::json!({
        "@type": "updateNewMessage",
        "message": {
            "id": msg_id,
            "chat_id": 11,
            "is_outgoing": false,
            "date": 1790633000,
            "content": {
                "@type": "messageVideo",
                "video": {
                    "@type": "video",
                    "duration": 20,
                    "width": 640,
                    "height": 360,
                    "file_name": "stream.mp4",
                    "mime_type": "video/mp4",
                    "has_stickers": false,
                    "supports_streaming": supports_streaming,
                    "minithumbnail": null,
                    "thumbnail": null,
                    "video": {
                        "@type": "file",
                        "id": file_id,
                        "size": size,
                        "expected_size": size,
                        "local": {
                            "@type": "localFile",
                            "path": "",
                            "can_be_downloaded": true,
                            "can_be_deleted": false,
                            "is_downloading_active": false,
                            "is_downloading_completed": false,
                            "download_offset": 0,
                            "downloaded_prefix_size": 0,
                            "downloaded_size": 0
                        },
                        "remote": {
                            "@type": "remoteFile",
                            "id": "r",
                            "unique_id": "u",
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
                "caption": { "@type": "formattedText", "text": "", "entities": [] },
                "show_caption_above_media": false,
                "has_spoiler": false,
                "is_secret": false
            }
        }
    })
    .to_string();

    app.update(cx, |app, _cx| {
        if let Some(session) = app.demo_session.as_mut() {
            let sink: Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
            let parsed = quill::telegram::client::copy_and_parse(&json, &app.demo_ui.seq, &sink)
                .expect("parse messageVideo");
            session.apply(parsed);
        }
    });
}

#[gpui_kit::test]
fn streamable_video_opens_stream_and_cancels_on_close(cx: &mut gpui_kit::TestAppContext) {
    crate::ui::video_player::tests::queue_scripted_ready();
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed_video_message(&app, vcx, 9101, 91010, true, 1_000_000);

    let stream_buf = app.update(vcx, |app, cx| {
        app.open_media_viewer(ChatId(11), MessageId(9101), cx);
        let item = app.viewer.state.current().expect("viewer item");
        assert!(item.supports_streaming);
        assert_eq!(
            decide_viewer_video_start_with_stream(item, false, true),
            ViewerVideoStart::StreamNow
        );
        // No full-file PlayIntent parked for a streaming video.
        assert!(app.playback.intent.is_none());
        let stream = app
            .viewer
            .clip
            .stream()
            .expect("active progressive stream on viewer clip");
        stream.buffer.clone()
    });

    assert!(!stream_buf.is_canceled());
    assert_eq!(stream_buf.downloaded_bytes(), 0);

    // Simulate TDLib delivering [0, 250_000) and verify feed_active_video_streams updates it.
    app.update(vcx, |app, cx| {
        let update = serde_json::json!({
            "@type": "updateFile",
            "file": {
                "@type": "file",
                "id": 91010,
                "size": 1_000_000,
                "expected_size": 1_000_000,
                "local": {
                    "@type": "localFile",
                    "path": "/tmp/part.mp4",
                    "can_be_downloaded": true,
                    "can_be_deleted": false,
                    "is_downloading_active": true,
                    "is_downloading_completed": false,
                    "download_offset": 0,
                    "downloaded_prefix_size": 250_000,
                    "downloaded_size": 250_000
                },
                "remote": {
                    "@type": "remoteFile",
                    "id": "r",
                    "unique_id": "u",
                    "is_uploading_active": false,
                    "is_uploading_completed": true,
                    "uploaded_size": 1_000_000
                }
            }
        })
        .to_string();
        if let Some(session) = app.demo_session.as_mut() {
            let sink: Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
            let parsed = quill::telegram::client::copy_and_parse(&update, &app.demo_ui.seq, &sink)
                .expect("parse updateFile");
            session.apply(parsed);
        }
        app.feed_active_video_streams(cx);
        assert_eq!(stream_buf.downloaded_bytes(), 250_000);
        assert_eq!(stream_buf.buffered_time_ranges(20.0), vec![0.0..5.0]);

        // Closing the viewer cancels the stream buffer.
        app.close_media_viewer(cx);
    });
    assert!(stream_buf.is_canceled());
}

#[gpui_kit::test]
fn non_streamable_video_falls_back_to_full_download(cx: &mut gpui_kit::TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed_video_message(&app, vcx, 9102, 91020, false, 1_000_000);

    app.update(vcx, |app, cx| {
        app.open_media_viewer(ChatId(11), MessageId(9102), cx);
        let item = app.viewer.state.current().expect("viewer item");
        assert!(!item.supports_streaming);
        assert_eq!(
            decide_viewer_video_start_with_stream(item, false, true),
            ViewerVideoStart::ParkDownload
        );
        assert!(app.viewer.clip.stream().is_none());
        let intent = app
            .playback
            .intent
            .as_ref()
            .expect("full-file download parked");
        assert_eq!(intent.file, FileId(91020));
    });
}
