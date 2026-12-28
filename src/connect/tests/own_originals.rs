//! Issue 1689: loading a file of yours whose original is gone, with TDLib's
//! answers in the order ba53e6ae sends them (`DownloadManager::add_file`
//! reports the dropped copy, then answers the ask before the download
//! starts).
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, FileId};
use crate::platform::MemorySecretStore;
use crate::telegram::client::copy_and_parse;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const CHAT: i64 = 16;
const PICTURE: i32 = 81;
const VIDEO: i32 = 82;

struct Loading {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    dir: std::path::PathBuf,
}

fn file(id: i32, path: &str, active: bool, done: bool) -> Value {
    json!({"@type": "file", "id": id, "size": 24, "expected_size": 24,
        "local": {"@type": "localFile", "path": path, "can_be_downloaded": true,
            "is_downloading_active": active, "is_downloading_completed": done,
            "downloaded_size": if done { 24 } else { 0 }},
        "remote": {"@type": "remoteFile", "id": "r", "unique_id": format!("u{id}"),
            "is_uploading_active": false, "is_uploading_completed": true,
            "uploaded_size": 24}})
}

impl Loading {
    /// A chat with your picture file and video, both originals gone.
    fn new() -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &sink, &seq);
        let mut this = Self {
            driver,
            recorder,
            sink,
            seq,
            dir,
        };
        this.ingest(
            json!({"@type": "updateNewChat", "chat": {"id": CHAT, "title": "c",
            "type": {"@type": "chatTypePrivate", "user_id": CHAT}, "unread_count": 0}}),
        );
        let gone = |id| file(id, &format!("/quill-gone/{id}"), false, true);
        let text = json!({"@type": "formattedText", "text": "", "entities": []});
        for (id, content) in [
            (
                100,
                json!({"@type": "messageDocument", "caption": text, "document": {
                "@type": "document", "file_name": "a.png", "mime_type": "image/png",
                "document": gone(PICTURE)}}),
            ),
            (
                101,
                json!({"@type": "messageVideo", "caption": text, "video": {
                "@type": "video", "duration": 1, "width": 1, "height": 1,
                "file_name": "a.mp4", "mime_type": "video/mp4", "video": gone(VIDEO)}}),
            ),
        ] {
            this.ingest(json!({"@type": "updateNewMessage", "message": {"id": id,
                "chat_id": CHAT, "is_outgoing": true, "date": 1, "content": content}}));
        }
        this
    }

    fn ingest(&mut self, value: Value) {
        let parsed = copy_and_parse(&value.to_string(), &self.seq, &self.sink).unwrap();
        self.driver.ingest(parsed).unwrap();
    }

    fn update(&mut self, file: Value) {
        self.ingest(json!({"@type": "updateFile", "file": file}));
    }

    /// TDLib's `file` answer to the last `kind` ask.
    fn answer(&mut self, kind: &str, mut file: Value) {
        let ask = self
            .recorder
            .snapshot()
            .iter()
            .rev()
            .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
            .find(|ask| ask["@type"] == kind)
            .unwrap_or_else(|| panic!("no {kind}"));
        file["@extra"] = ask["@extra"].clone();
        self.ingest(file);
    }

    fn downloads(&self) -> &crate::state::DownloadIntents {
        &self.driver.session.media.downloads
    }

    /// The user's download runs to the end.
    fn finishes(&mut self, id: i32) {
        let cached = self.driver.tdlib_files().join(format!("{id}.bin"));
        std::fs::create_dir_all(self.driver.tdlib_files()).unwrap();
        std::fs::write(&cached, [1_u8; 24]).unwrap();
        self.update(file(id, &cached.to_string_lossy(), false, true));
        let session = &self.driver.session;
        assert!(
            session
                .media
                .downloads
                .recent(&session.media.files)
                .any(|f| f == id)
        );
    }

    /// The order of a user download whose local copy TDLib finds gone.
    fn starts(&mut self, id: i32) {
        self.update(file(id, "", false, false));
        self.answer("addFileToDownloads", file(id, "", false, false));
        assert!(self.downloads().is_user(id), "still the user's download");
        assert!(!self.downloads().is_failed(id), "not failed");
        self.update(file(id, "", true, false));
        assert!(self.downloads().is_user(id));
    }
}

impl Drop for Loading {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_click_on_a_picture_whose_original_is_gone_downloads_it() {
    let mut chat = Loading::new();
    chat.driver
        .download_user_file(FileId(PICTURE), Some((ChatId(CHAT), 100)))
        .unwrap();
    chat.starts(PICTURE);
    chat.finishes(PICTURE);
}

#[test]
fn play_on_a_video_whose_original_is_gone_downloads_it() {
    let mut chat = Loading::new();
    chat.driver.download_file_to_play(FileId(VIDEO)).unwrap();
    chat.starts(VIDEO);
    chat.finishes(VIDEO);
}

#[test]
fn a_download_that_then_fails_is_still_shown_failed() {
    let mut chat = Loading::new();
    chat.driver
        .download_user_file(FileId(PICTURE), Some((ChatId(CHAT), 100)))
        .unwrap();
    chat.starts(PICTURE);
    chat.update(file(PICTURE, "", false, false));
    assert!(chat.downloads().is_failed(PICTURE));
}

/// TDLib drops the copy first when the message is viewed, before the click.
#[test]
fn a_click_after_tdlib_itself_dropped_the_original_downloads_it() {
    let mut chat = Loading::new();
    let original = chat.dir.join("original.png");
    std::fs::write(&original, [1_u8; 24]).unwrap();
    chat.update(file(PICTURE, &original.to_string_lossy(), false, true));
    std::fs::remove_file(&original).unwrap();
    chat.update(file(PICTURE, "", false, false));
    chat.driver
        .download_user_file(FileId(PICTURE), Some((ChatId(CHAT), 100)))
        .unwrap();
    chat.answer("addFileToDownloads", file(PICTURE, "", false, false));
    assert!(!chat.downloads().is_failed(PICTURE));
    assert!(chat.downloads().is_user(PICTURE));
}

/// `downloadFile`: the dropped copy, the transfer, then the answer.
#[test]
fn an_automatic_download_of_a_gone_original_keeps_running() {
    let mut chat = Loading::new();
    chat.driver.download_file(FileId(PICTURE), 1).unwrap();
    chat.update(file(PICTURE, "", false, false));
    assert!(chat.downloads().is_requested(PICTURE));
    chat.update(file(PICTURE, "", true, false));
    chat.answer("downloadFile", file(PICTURE, "", true, false));
    assert!(chat.downloads().is_requested(PICTURE));
}
