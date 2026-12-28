//! A file you sent shows from the original you picked, which TDLib reports
//! as the local copy although it sits outside the account's media folders
//! (issue 1689; needs the `demo-capture` feature for gpui-kit's test
//! support).
use super::wheel_ui_tests::{new_app, settle};
use crate::ui::app::QuillApp;
use crate::ui::message_media::viewer_display_path_or_saved;
use gpui_kit::{ClipboardItem, Entity, Focusable, Image, ImageFormat, VisualTestContext};
use quill::composer::ComposerAttachment;
use quill::ids::{ChatId, FileId, MessageId};
use quill::telegram::client::OwnedEnvelope;
use quill::telegram::envelope::parse_envelope;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const CHAT: i64 = 11;
const SENDING: i64 = 5_000_000_001;
const SENT: i64 = 5_100_000_000;
const DOC: i32 = 9301;
const THUMB: i32 = 9302;

fn apply(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, update: Value) {
    static SEQ: AtomicU64 = AtomicU64::new(77_000);
    app.update_in(vcx, |app, _, cx| {
        let envelope = parse_envelope(&update.to_string()).expect("valid TDLib JSON");
        app.demo_session
            .as_mut()
            .expect("demo session")
            .apply(OwnedEnvelope {
                seq: SEQ.fetch_add(1, Ordering::Relaxed),
                client_id: None,
                envelope,
            });
        cx.notify();
    });
    settle(vcx);
}

/// A TDLib `file` as it reports one of your uploads: local and complete at
/// `path`, the path you gave `inputFileLocal`.
fn file(id: i32, path: &str, size: u64, uploading: bool) -> Value {
    json!({
        "@type": "file",
        "id": id,
        "size": size,
        "expected_size": size,
        "local": {
            "@type": "localFile",
            "path": path,
            "can_be_downloaded": true,
            "can_be_deleted": false,
            "is_downloading_active": false,
            "is_downloading_completed": !path.is_empty(),
            "download_offset": 0,
            "downloaded_prefix_size": if path.is_empty() { 0 } else { size },
            "downloaded_size": if path.is_empty() { 0 } else { size }
        },
        "remote": {
            "@type": "remoteFile",
            "id": if uploading { "" } else { "remote" },
            "unique_id": if uploading { "" } else { "unique" },
            "is_uploading_active": uploading,
            "is_uploading_completed": !uploading,
            "uploaded_size": if uploading { size / 2 } else { size }
        }
    })
}

fn document_message(id: i64, path: &str, size: u64, pending: bool) -> Value {
    let mut message = json!({
        "@type": "message",
        "id": id,
        "chat_id": CHAT,
        "date": 1_800_000_000,
        "sender_id": { "@type": "messageSenderUser", "user_id": 1 },
        "is_outgoing": true,
        "content": {
            "@type": "messageDocument",
            "document": {
                "@type": "document",
                "file_name": Path::new(path).file_name().and_then(|n| n.to_str()),
                "mime_type": "image/png",
                "minithumbnail": null,
                "thumbnail": {
                    "@type": "thumbnail",
                    "format": { "@type": "thumbnailFormatJpeg" },
                    "width": 320,
                    "height": 200,
                    "file": file(THUMB, "", 900, false)
                },
                "document": file(DOC, path, size, pending)
            },
            "caption": { "@type": "formattedText", "text": "", "entities": [] }
        }
    });
    if pending {
        message["sending_state"] =
            json!({ "@type": "messageSendingStatePending", "sending_id": 0 });
    }
    message
}

/// Paste a picture into the composer and switch it to "send as a file",
/// then deliver what TDLib answers that send with.
fn paste_and_send_as_file(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> PathBuf {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_fn(640, 400, |x, y| image::Rgba([x as u8, y as u8, 90, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("encode");
    let png = png.into_inner();
    app.update_in(vcx, |app, window, cx| {
        // As a client does: what lies outside these is an original.
        let session = app.demo_session.as_mut().expect("demo session");
        session.set_media_folders(vec![crate::ui::demo::demo_media_allowlist()]);
        app.close_settings();
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
            ImageFormat::Png,
            png.clone(),
        )));
    });
    settle(vcx);
    app.update_in(vcx, |app, window, cx| {
        assert!(app.composer.read(cx).focus_handle(cx).is_focused(window));
        assert!(app.paste_image_from_clipboard(window, cx));
        app.update_pending_attachments(|tray| ComposerAttachment::set_send_as_files(tray, true));
    });
    let path = app.read_with(vcx, |app, _| {
        let sent = app.pending_attachments().first().expect("the pasted file");
        PathBuf::from(sent.send_path_str().expect("a send path"))
    });
    let shown = path.to_string_lossy().into_owned();
    let size = png.len() as u64;
    apply(
        app,
        vcx,
        json!({ "@type": "updateNewMessage",
                "message": document_message(SENDING, &shown, size, true) }),
    );
    apply(
        app,
        vcx,
        json!({ "@type": "updateFile", "file": file(DOC, &shown, size, false) }),
    );
    apply(
        app,
        vcx,
        json!({ "@type": "updateMessageSendSucceeded",
                "message": document_message(SENT, &shown, size, false),
                "old_message_id": SENDING }),
    );
    path
}

fn viewer_path(app: &QuillApp) -> Option<PathBuf> {
    let session = app.session()?;
    let item = app.viewer.state.current()?;
    viewer_display_path_or_saved(
        item,
        &session.media.files,
        Some(&session.media.folder_saves),
        &app.media_display_roots(),
    )
}

fn asked_to_download(app: &QuillApp) -> bool {
    let session = app.session().expect("demo session");
    session.media.downloads.is_requested(DOC)
}

#[gpui_kit::test]
fn a_pasted_picture_sent_as_a_file_is_sharp_in_the_card_and_viewer(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let original = paste_and_send_as_file(&app, vcx);
    let card = format!("picture-file-{SENT}");
    let disc = format!("picture-file-disc-{SENT}");
    assert!(vcx.debug_bounds(card.leak()).is_some(), "the picture card");
    assert!(vcx.debug_bounds(disc.leak()).is_none(), "no download arrow");

    app.update_in(vcx, |app, _, cx| {
        assert!(app.open_file_viewer(ChatId(CHAT), MessageId(SENT), cx));
    });
    settle(vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(viewer_path(app), original.canonicalize().ok());
        assert!(!asked_to_download(app));
    });
}

#[gpui_kit::test]
fn opening_a_sent_picture_whose_original_was_deleted_downloads_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let original = paste_and_send_as_file(&app, vcx);
    std::fs::remove_file(&original).expect("delete the original");
    app.update_in(vcx, |app, _, cx| {
        assert!(app.open_file_viewer(ChatId(CHAT), MessageId(SENT), cx));
    });
    settle(vcx);
    app.read_with(vcx, |app, _| {
        assert!(asked_to_download(app));
        assert_eq!(viewer_path(app), None);
    });
    let disc = format!("picture-file-disc-{SENT}");
    assert!(
        vcx.debug_bounds(disc.leak()).is_some(),
        "the card says so too"
    );
}

#[gpui_kit::test]
fn show_in_folder_on_a_deleted_original_downloads_it(cx: &mut gpui_kit::TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let original = paste_and_send_as_file(&app, vcx);
    std::fs::remove_file(&original).expect("delete the original");
    app.update_in(vcx, |app, _, cx| {
        app.reveal_downloaded_file(FileId(DOC), cx);
    });
    settle(vcx);
    app.read_with(vcx, |app, _| assert!(asked_to_download(app)));
}
