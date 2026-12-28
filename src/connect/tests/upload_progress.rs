//! A media send from the request to the sent message: the video carries a
//! picture, `updateFile` redraws the bubble that shows it, cancelling
//! deletes the message (or puts an edit's media back), and the picture
//! stays when the server's message takes over.
use super::super::*;
use super::*;
use crate::composer::{
    AttachmentKind, ComposerAttachment, ComposerSnapshot, EditMediaKind, PreparedMedia,
};
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, FileId, MessageId};
use crate::platform::MemorySecretStore;
use crate::state::{EditUpload, RedrawNeed, redraw_need};
use crate::telegram::client::copy_and_parse;
use crate::upload_view::{UploadView, upload_view};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const CHAT: i64 = 7;
const SIZE: i64 = 1000;

struct Rig {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    dir: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &sink, &seq);
        let mut rig = Self {
            driver,
            recorder,
            sink,
            seq,
            dir,
        };
        rig.take(
            json!({"@type": "updateNewChat", "chat": {"id": CHAT, "title": "Alice",
            "type": {"@type": "chatTypePrivate", "user_id": CHAT}, "unread_count": 0}}),
        );
        rig.driver.session.open = crate::state::OpenView::of(Some(ChatId(CHAT)));
        rig
    }

    fn take(&mut self, update: Value) {
        let parsed = copy_and_parse(&update.to_string(), &self.seq, &self.sink).expect("parses");
        self.driver.ingest(parsed).expect("ingests");
    }

    fn need(&self, update: Value) -> RedrawNeed {
        let parsed = copy_and_parse(&update.to_string(), &self.seq, &self.sink).expect("parses");
        redraw_need(&self.driver.session, &parsed.envelope)
    }

    fn last(&self) -> Value {
        serde_json::from_str(self.recorder.snapshot().last().expect("a request")).expect("json")
    }

    /// The clip fixture copied where the picker accepts it.
    fn clip(&self) -> ComposerAttachment {
        let path = self.dir.join("clip.mp4");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip-h264-aac.mp4"),
            &path,
        )
        .expect("copy the fixture");
        ComposerAttachment::pick(&path, AttachmentKind::Video).expect("a video")
    }

    /// Read `attachments` as Send does, then send them to the chat.
    fn send(&mut self, attachments: Vec<ComposerAttachment>) -> Value {
        let generation = self.driver.session.view_generation;
        let snapshot = if let [one] = attachments.as_slice() {
            ComposerSnapshot::capture_with_attachment(
                ChatId(CHAT),
                generation,
                "",
                Some(one.clone()),
            )
        } else {
            ComposerSnapshot::capture_album(ChatId(CHAT), generation, "", attachments)
        };
        let prepared = PreparedMedia::prepare(&snapshot, crate::clock::Instant::now())
            .expect("the files read");
        self.driver
            .send_snapshot(&snapshot.with_prepared(prepared))
            .expect("sent");
        self.last()
    }
}

/// A frame can be made from the fixture here: by the shipped decoder, or by
/// an installed `ffmpeg`.
fn can_make_pictures() -> bool {
    crate::video::write_video_thumbnail(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip-h264-aac.mp4"),
        0,
    )
    .is_some()
}

fn assert_thumbnail(input: &Value) {
    assert_eq!(input["thumbnail"]["@type"], "inputThumbnail", "{input}");
    let path = input["thumbnail"]["thumbnail"]["path"]
        .as_str()
        .expect("a path");
    assert!(PathBuf::from(path).is_file(), "no picture at {path}");
}

#[test]
fn a_sent_video_carries_its_picture() {
    if !can_make_pictures() {
        return;
    }
    let mut rig = Rig::new();
    let request = rig.send(vec![rig.clip()]);
    let content = &request["input_message_content"];
    assert_eq!(content["@type"], "inputMessageVideo");
    assert_thumbnail(&content["video"]);
}

#[test]
fn every_video_of_an_album_carries_its_picture() {
    if !can_make_pictures() {
        return;
    }
    let mut rig = Rig::new();
    let first = rig.clip();
    let other = rig.dir.join("other.mp4");
    std::fs::copy(&first.path, &other).expect("copy");
    let second = ComposerAttachment::pick(&other, AttachmentKind::Video).expect("a video");
    let request = rig.send(vec![first, second]);
    let contents = request["input_message_contents"].as_array().expect("album");
    assert_eq!(contents.len(), 2);
    for content in contents {
        assert_thumbnail(&content["video"]);
    }
}

#[test]
fn a_video_sent_as_a_gif_carries_its_picture() {
    if !can_make_pictures() {
        return;
    }
    let mut rig = Rig::new();
    let mut att = rig.clip();
    att.extras.set_gif(true);
    let request = rig.send(vec![att]);
    let content = &request["input_message_content"];
    assert_eq!(content["@type"], "inputMessageAnimation");
    assert_thumbnail(&content["animation"]);
}

fn file(uploaded: i64, active: bool) -> Value {
    json!({"@type": "file", "id": 41, "size": SIZE, "expected_size": SIZE,
        "local": {"@type": "localFile", "path": "/x/clip.mp4", "can_be_downloaded": true,
            "can_be_deleted": true, "is_downloading_active": false,
            "is_downloading_completed": true, "download_offset": 0,
            "downloaded_prefix_size": SIZE, "downloaded_size": SIZE},
        "remote": {"@type": "remoteFile", "id": "", "unique_id": "",
            "is_uploading_active": active, "is_uploading_completed": false,
            "uploaded_size": uploaded}})
}

fn video_message(id: i64, thumb: Option<Value>, pending: bool) -> Value {
    let mut message = json!({"id": id, "chat_id": CHAT, "is_outgoing": true,
        "date": 1790640000,
        "content": {"@type": "messageVideo", "video": {"@type": "video", "duration": 3,
            "width": 640, "height": 360, "file_name": "clip.mp4", "mime_type": "video/mp4",
            "has_stickers": false, "supports_streaming": true, "minithumbnail": null,
            "thumbnail": thumb, "video": file(0, pending)},
            "caption": {"@type": "formattedText", "text": "", "entities": []},
            "show_caption_above_media": false, "has_spoiler": false, "is_secret": false}});
    if pending {
        message["sending_state"] = json!({"@type": "messageSendingStatePending", "sending_id": 1});
    }
    message
}

fn update_file(uploaded: i64) -> Value {
    json!({"@type": "updateFile", "file": file(uploaded, true)})
}

#[test]
fn update_file_reaches_the_bubble_without_redrawing_the_window() {
    let mut rig = Rig::new();
    rig.take(json!({"@type": "updateNewMessage", "message": video_message(5, None, true)}));
    rig.driver
        .session
        .note_rows_on_screen(Some(&[MessageId(5)]));
    let view = |rig: &Rig| {
        let session = &rig.driver.session;
        let message = session
            .loaded_message(ChatId(CHAT), MessageId(5))
            .expect("the row");
        upload_view(message, &session.media.files)
    };
    assert_eq!(view(&rig), Some(UploadView::Queued { total: SIZE }));
    // The conversation alone: not the whole window, and not later.
    assert_eq!(rig.need(update_file(250)), RedrawNeed::Conversation);
    rig.take(update_file(250));
    assert_eq!(
        view(&rig),
        Some(UploadView::Progress {
            done: 250,
            total: SIZE
        })
    );
    // Off screen it keeps the coalesced redraw it always had.
    rig.driver.session.note_rows_on_screen(Some(&[]));
    assert_eq!(rig.need(update_file(500)), RedrawNeed::Later);
}

#[test]
fn cancelling_a_send_deletes_the_message() {
    let mut rig = Rig::new();
    rig.take(json!({"@type": "updateNewMessage", "message": video_message(5, None, true)}));
    rig.driver
        .cancel_upload(ChatId(CHAT), MessageId(5))
        .expect("cancels");
    let request = rig.last();
    assert_eq!(request["@type"], "deleteMessages");
    assert_eq!(request["message_ids"], json!([5]));
}

#[test]
fn cancelling_a_media_edit_sends_tdlib_nothing_it_could_send_on() {
    let mut rig = Rig::new();
    rig.take(json!({"@type": "updateNewMessage", "message": video_message(5, None, false)}));
    let held = rig.driver.session.request_for_message(
        crate::state::RequestPurpose::EditMessage,
        ChatId(CHAT),
        MessageId(5),
    );
    let session = &mut rig.driver.session;
    session.media.edit_uploads.start(
        EditUpload {
            request: held,
            chat_id: ChatId(CHAT),
            message_id: MessageId(5),
            kind: EditMediaKind::Video,
            path: "/x/clip.mp4".into(),
            file: None,
            stage: Default::default(),
        },
        &session.requests,
    );
    // TDLib's `updateFile` names the file the edit is uploading.
    rig.take(update_file(100));
    let session = &rig.driver.session;
    let edit = session
        .media
        .edit_uploads
        .of(ChatId(CHAT), MessageId(5), &session.requests)
        .expect("still out");
    assert_eq!(edit.file, Some(FileId(41)));
    rig.driver
        .cancel_media_edit(ChatId(CHAT), MessageId(5))
        .expect("cancels");
    let request = rig.last();
    assert_eq!(request["@type"], "editMessageMedia");
    // A file TDLib has to ask Quill for: nothing of the message is in it.
    let content = &request["input_message_content"];
    let file = &content["video"]["video"];
    assert_eq!(file["@type"], "inputFileGenerated");
    assert_eq!(content["video"]["cover"], Value::Null);
    assert_eq!(content["caption"]["text"], "");
    let conversion = file["conversion"]
        .as_str()
        .expect("a conversion")
        .to_string();
    // TDLib asks for it, and Quill refuses, so it is never uploaded.
    rig.take(
        json!({"@type": "updateFileGenerationStart", "generation_id": "77",
        "original_path": "", "destination_path": "/x/out", "conversion": conversion}),
    );
    let refusal = rig.last();
    assert_eq!(refusal["@type"], "finishFileGeneration");
    assert_eq!(refusal["generation_id"], "77");
    assert_eq!(refusal["error"]["message"], "QUILL_UPLOAD_CANCELED");
    // TDLib's answers to both edits are what was asked: nothing is reported.
    let extra = request["@extra"].clone();
    rig.take(
        json!({"@type": "error", "@extra": held.as_extra(), "code": 400,
        "message": "Canceled by new edit message request"}),
    );
    rig.take(json!({"@type": "error", "@extra": extra, "code": 400,
        "message": "QUILL_UPLOAD_CANCELED"}));
    assert!(rig.driver.session.messages.save_failed_note.is_empty());
}

#[test]
fn an_edit_whose_file_is_up_can_no_longer_be_cancelled() {
    let mut rig = Rig::new();
    rig.take(json!({"@type": "updateNewMessage", "message": video_message(5, None, false)}));
    let held = rig.driver.session.request_for_message(
        crate::state::RequestPurpose::EditMessage,
        ChatId(CHAT),
        MessageId(5),
    );
    let session = &mut rig.driver.session;
    session.media.edit_uploads.start(
        EditUpload {
            request: held,
            chat_id: ChatId(CHAT),
            message_id: MessageId(5),
            kind: EditMediaKind::Video,
            path: "/x/clip.mp4".into(),
            file: None,
            stage: Default::default(),
        },
        &session.requests,
    );
    rig.take(update_file(SIZE));
    let sent = rig.recorder.snapshot().len();
    assert!(
        rig.driver
            .cancel_media_edit(ChatId(CHAT), MessageId(5))
            .is_err()
    );
    assert_eq!(rig.recorder.snapshot().len(), sent);
}

#[test]
fn a_file_the_server_already_had_shows_no_ring() {
    let mut rig = Rig::new();
    let mut message = video_message(5, None, true);
    // Sent again by id: on the server from the start, never uploading.
    let file = &mut message["content"]["video"]["video"];
    file["remote"]["is_uploading_active"] = json!(false);
    file["remote"]["is_uploading_completed"] = json!(true);
    file["remote"]["unique_id"] = json!("abc");
    rig.take(json!({"@type": "updateNewMessage", "message": message}));
    let session = &rig.driver.session;
    let row = session
        .loaded_message(ChatId(CHAT), MessageId(5))
        .expect("the row");
    assert_eq!(upload_view(row, &session.media.files), None);
    // One that went up from here keeps its full ring until the server
    // answers.
    let mut done = file_json_on_server(41);
    rig.take(update_file(SIZE / 2));
    rig.take(json!({"@type": "updateFile", "file": done.take()}));
    let session = &rig.driver.session;
    let row = session
        .loaded_message(ChatId(CHAT), MessageId(5))
        .expect("the row");
    assert_eq!(
        upload_view(row, &session.media.files),
        Some(UploadView::Processing { total: SIZE })
    );
}

fn file_json_on_server(id: i32) -> Value {
    let mut done = file(SIZE, false);
    done["id"] = json!(id);
    done["remote"]["is_uploading_completed"] = json!(true);
    done["remote"]["unique_id"] = json!("abc");
    done
}

#[test]
fn the_picture_stays_when_the_server_message_takes_over() {
    let mut rig = Rig::new();
    let picture = rig.dir.join("thumb.jpg");
    std::fs::write(&picture, b"jpeg").expect("write");
    let thumb = json!({"@type": "thumbnail", "format": {"@type": "thumbnailFormatJpeg"},
        "width": 320, "height": 180, "file": {"@type": "file", "id": 42, "size": 4,
            "expected_size": 4,
            "local": {"@type": "localFile", "path": picture, "can_be_downloaded": true,
                "can_be_deleted": true, "is_downloading_active": false,
                "is_downloading_completed": true, "download_offset": 0,
                "downloaded_prefix_size": 4, "downloaded_size": 4},
            "remote": {"@type": "remoteFile", "id": "", "unique_id": "",
                "is_uploading_active": false, "is_uploading_completed": false,
                "uploaded_size": 0}}});
    rig.take(json!({"@type": "updateNewMessage",
        "message": video_message(5, Some(thumb), true)}));
    rig.take(
        json!({"@type": "updateMessageSendSucceeded", "old_message_id": 5,
        "message": video_message(1_048_576, None, false)}),
    );
    let files = &rig.driver.session.media.files;
    assert_eq!(files.sent_picture(41), picture.to_str());
}

/// A media edit of message 5 in this chat, out and waiting, whose file was
/// handed to TDLib as `path`.
fn held_edit(rig: &mut Rig, path: &std::path::Path) -> crate::ids::RequestId {
    let held = rig.driver.session.request_for_message(
        crate::state::RequestPurpose::EditMessage,
        ChatId(CHAT),
        MessageId(5),
    );
    let session = &mut rig.driver.session;
    session.media.edit_uploads.start(
        EditUpload {
            request: held,
            chat_id: ChatId(CHAT),
            message_id: MessageId(5),
            kind: EditMediaKind::Video,
            path: path.to_str().expect("a UTF-8 path").into(),
            file: None,
            stage: Default::default(),
        },
        &session.requests,
    );
    held
}

/// `updateFile` naming `path`, as TDLib resolved it.
fn update_file_at(path: &std::path::Path, uploading: bool, on_server: bool) -> Value {
    let mut named = file(if on_server { SIZE } else { 0 }, uploading);
    named["local"]["path"] = json!(path);
    if on_server {
        named["remote"]["unique_id"] = json!("abc");
        named["remote"]["is_uploading_completed"] = json!(true);
    }
    json!({"@type": "updateFile", "file": named})
}

fn tied(rig: &Rig) -> Option<FileId> {
    let session = &rig.driver.session;
    session
        .media
        .edit_uploads
        .of(ChatId(CHAT), MessageId(5), &session.requests)
        .expect("still out")
        .file
}

/// A Mac's `/var/folders/...` is `/private/var/folders/...` to TDLib.
#[cfg(unix)]
#[test]
fn an_edit_is_tied_to_its_file_through_a_linked_folder() {
    let mut rig = Rig::new();
    rig.take(json!({"@type": "updateNewMessage", "message": video_message(5, None, false)}));
    let real = rig.dir.join("real");
    std::fs::create_dir_all(&real).expect("a folder");
    std::fs::write(real.join("photo.jpg"), b"jpeg").expect("write");
    let link = rig.dir.join("link");
    std::os::unix::fs::symlink(&real, &link).expect("link");
    held_edit(&mut rig, &link.join("photo.jpg"));
    let resolved = std::fs::canonicalize(real.join("photo.jpg")).expect("resolves");
    rig.take(update_file_at(&resolved, true, false));
    assert_eq!(tied(&rig), Some(FileId(41)));
}

#[test]
fn an_edit_with_a_file_the_server_has_is_tied_and_past_cancelling() {
    let mut rig = Rig::new();
    rig.take(json!({"@type": "updateNewMessage", "message": video_message(5, None, false)}));
    let path = rig.dir.join("known.mp4");
    std::fs::write(&path, b"mp4").expect("write");
    let path = std::fs::canonicalize(path).expect("resolves");
    held_edit(&mut rig, &path);
    // TDLib never reports it uploading.
    rig.take(update_file_at(&path, false, true));
    assert_eq!(tied(&rig), Some(FileId(41)));
    let sent = rig.recorder.snapshot().len();
    assert!(
        rig.driver
            .cancel_media_edit(ChatId(CHAT), MessageId(5))
            .is_err()
    );
    assert_eq!(rig.recorder.snapshot().len(), sent);
}

fn paid_album_message(id: i64) -> Value {
    let item = |file_id: i64| {
        let mut photo = file(SIZE / 2, true);
        photo["id"] = json!(file_id);
        json!({"@type": "paidMediaPhoto", "video": null, "photo": {"@type": "photo",
            "has_stickers": false, "minithumbnail": null, "sizes": [{"@type": "photoSize",
                "type": "x", "width": 800, "height": 600, "photo": photo,
                "progressive_sizes": []}]}})
    };
    json!({"id": id, "chat_id": CHAT, "is_outgoing": true, "date": 1790640000,
        "sending_state": {"@type": "messageSendingStatePending", "sending_id": 1},
        "content": {"@type": "messagePaidMedia", "star_count": 5,
            "show_caption_above_media": false,
            "caption": {"@type": "formattedText", "text": "", "entities": []},
            "media": [item(61), item(62)]}})
}

#[test]
fn a_paid_album_going_up_redraws_and_can_be_cancelled() {
    let mut rig = Rig::new();
    rig.take(json!({"@type": "updateNewMessage", "message": paid_album_message(5)}));
    rig.driver
        .session
        .note_rows_on_screen(Some(&[MessageId(5)]));
    let mut second = file(750, true);
    second["id"] = json!(62);
    assert_eq!(
        rig.need(json!({"@type": "updateFile", "file": second})),
        RedrawNeed::Conversation
    );
    rig.driver
        .cancel_upload(ChatId(CHAT), MessageId(5))
        .expect("cancels");
    assert_eq!(rig.last()["@type"], "deleteMessages");
}

#[test]
fn a_file_sent_again_after_it_was_confirmed_shows_no_ring() {
    let mut rig = Rig::new();
    rig.take(json!({"@type": "updateNewMessage", "message": video_message(5, None, true)}));
    rig.take(update_file(SIZE / 2));
    let done = file_json_on_server(41);
    rig.take(json!({"@type": "updateFile", "file": done.clone()}));
    rig.take(
        json!({"@type": "updateMessageSendSucceeded", "old_message_id": 5,
        "message": video_message(1_048_576, None, false)}),
    );
    // The same file again: TDLib has it, so nothing goes up.
    let mut again = video_message(6, None, true);
    again["content"]["video"]["video"] = done;
    rig.take(json!({"@type": "updateNewMessage", "message": again}));
    let session = &rig.driver.session;
    let row = session
        .loaded_message(ChatId(CHAT), MessageId(6))
        .expect("the row");
    assert_eq!(upload_view(row, &session.media.files), None);
}

#[test]
fn an_edit_in_another_chat_redraws_nothing_at_once() {
    let mut rig = Rig::new();
    rig.take(json!({"@type": "updateNewMessage", "message": video_message(5, None, false)}));
    let path = rig.dir.join("edit.mp4");
    std::fs::write(&path, b"mp4").expect("write");
    let path = std::fs::canonicalize(path).expect("resolves");
    held_edit(&mut rig, &path);
    rig.take(update_file_at(&path, true, false));
    rig.driver
        .session
        .note_rows_on_screen(Some(&[MessageId(5)]));
    let progress = update_file_at(&path, true, false);
    assert_eq!(rig.need(progress.clone()), RedrawNeed::Conversation);
    // Another chat is opened: the edited message is not drawn any more.
    rig.take(
        json!({"@type": "updateNewChat", "chat": {"id": 8, "title": "Bob",
        "type": {"@type": "chatTypePrivate", "user_id": 8}, "unread_count": 0}}),
    );
    rig.driver.session.open = crate::state::OpenView::of(Some(ChatId(8)));
    rig.driver.session.note_rows_on_screen(Some(&[]));
    assert_eq!(rig.need(progress), RedrawNeed::Later);
}
