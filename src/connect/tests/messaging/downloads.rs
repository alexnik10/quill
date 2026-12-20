//! Driver tests: automatic photo and chat-photo downloads.
use super::*;
use crate::disk_guard::{DiskState, FLOORS};
use crate::ids::RequestId;
use crate::state::DiskSearch;

#[test]
fn photo_history_auto_downloads_thumb_and_full_photo() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    driver
            .ingest(
                copy_and_parse(
                    r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    driver
            .ingest(
                copy_and_parse(
                    r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Alice","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0}}"#,
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    let history_extra = driver.select_chat(ChatId(7)).unwrap().expect("history");
    let thumb = r#"{"@type":"file","id":1,"size":10,"expected_size":10,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"CANARY_REMOTE","unique_id":"u","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":10}}"#;
    let full = r#"{"@type":"file","id":2,"size":80,"expected_size":80,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"CANARY_REMOTE","unique_id":"u","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":80}}"#;
    driver
            .ingest(
                copy_and_parse(
                    &format!(
                        r#"{{"@type":"messages","@extra":"{extra}","messages":[{{"id":20,"chat_id":7,"is_outgoing":false,"content":{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{thumb},"width":320,"height":240,"progressive_sizes":[]}},{{"@type":"photoSize","type":"x","photo":{full},"width":800,"height":600,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"CANARY_MEDIA","entities":[]}},"has_spoiler":false,"is_secret":false}}}}]}}"#,
                        extra = history_extra.0,
                    ),
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    let sent = recorder.snapshot();
    let thumb_req = sent
        .iter()
        .rev()
        .find(|j| j.contains("downloadFile") && j.contains("\"file_id\":1"))
        .expect("auto thumb downloadFile");
    let thumb_json: Value = serde_json::from_str(thumb_req).unwrap();
    assert_eq!(thumb_json["priority"], THUMB_DOWNLOAD_PRIORITY);
    assert_eq!(thumb_json["synchronous"], false);
    // MED3: the full photo auto-downloads too when the photo flag is on
    // (TGX auto-download), at the auto-media priority below explicit
    // user downloads.
    let full_req = sent
        .iter()
        .rev()
        .find(|j| j.contains("downloadFile") && j.contains("\"file_id\":2"))
        .expect("auto full-photo downloadFile");
    let full_json: Value = serde_json::from_str(full_req).unwrap();
    assert_eq!(full_json["priority"], AUTO_MEDIA_DOWNLOAD_PRIORITY);
    assert_eq!(full_json["synchronous"], false);
    // A user open while the auto download is in flight dedupes instead
    // of re-requesting.
    assert_eq!(
        driver.download_user_file(FileId(2), None),
        Ok(None),
        "in-flight download must not duplicate"
    );
    assert!(!sink.rendered().contains("CANARY_MEDIA"));
    assert!(!sink.rendered().contains("CANARY_REMOTE"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn chat_list_photo_downloads_on_ingest_and_dedupes() {
    // Parity slice: `updateNewChat` with `chat.photo.small` triggers a
    // `downloadFile` (below the open chat's thumbs) from the ingest hook; a
    // second ingest does not re-request while the download is in flight.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    driver
            .ingest(
                copy_and_parse(
                    r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    let small = r#"{"@type":"file","id":91,"size":24,"expected_size":24,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"x","unique_id":"u","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":24}}"#;
    driver
            .ingest(
                copy_and_parse(
                    &format!(
                        r#"{{"@type":"updateNewChat","chat":{{"id":7,"title":"Ada","type":{{"@type":"chatTypePrivate","user_id":7}},"unread_count":0,"photo":{{"@type":"chatPhotoInfo","small":{small},"big":null,"minithumbnail":null,"has_animation":false,"is_personal":false}}}}}}"#
                    ),
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    let sent = recorder.snapshot();
    let avatar_req = sent
        .iter()
        .find(|j| j.contains("downloadFile") && j.contains("\"file_id\":91"))
        .expect("chat photo downloadFile");
    let avatar_json: Value = serde_json::from_str(avatar_req).unwrap();
    assert_eq!(avatar_json["priority"], CHAT_LIST_PHOTO_PRIORITY);
    const { assert!(CHAT_LIST_PHOTO_PRIORITY < THUMB_DOWNLOAD_PRIORITY) };
    assert_eq!(avatar_json["synchronous"], false);
    // A second ingest (any envelope) must not duplicate the in-flight
    // download.
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateChatTitle","chat_id":7,"title":"Ada"}"#,
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    let after = recorder.snapshot();
    let avatar_downloads = after
        .iter()
        .filter(|j| j.contains("downloadFile") && j.contains("\"file_id\":91"))
        .count();
    assert_eq!(avatar_downloads, 1, "in-flight avatar download deduped");
    driver.ingest(copy_and_parse(
        r#"{"@type":"updateUser","user":{"id":42,"first_name":"Contact","type":{"@type":"userTypeRegular"},"profile_photo":{"@type":"profilePhoto","small":{"@type":"file","id":92,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"is_downloading_completed":false}},"big":null}}}"#,
        &seq, &dyn_sink).unwrap()).unwrap();
    let user_downloads = |recorder: &RecordingSender| {
        recorder
            .snapshot()
            .iter()
            .filter(|j| j.contains("downloadFile") && j.contains("\"file_id\":92"))
            .cloned()
            .collect::<Vec<_>>()
    };
    let tick = |driver: &mut ConnectDriver<Arc<RecordingSender>>| {
        driver.poll_ticks(
            crate::connect::TickScope::OnScreen {
                settings_open: false,
            },
            crate::clock::Instant::now(),
            ONLINE,
        );
    };
    tick(&mut driver);
    assert!(
        user_downloads(&recorder).is_empty(),
        "a user no view shows is not downloaded"
    );
    assert_eq!(driver.session.user_photo_path(42), None);
    tick(&mut driver);
    let sent = user_downloads(&recorder);
    assert_eq!(sent.len(), 1, "the avatar a view asked for is downloaded");
    let user_json: Value = serde_json::from_str(&sent[0]).unwrap();
    assert_eq!(user_json["priority"], THUMB_DOWNLOAD_PRIORITY);
    assert_eq!(driver.session.user_photo_path(42), None);
    tick(&mut driver);
    assert_eq!(
        user_downloads(&recorder).len(),
        1,
        "claimed again while in flight"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn chat_list_photos_download_whenever_they_become_due() {
    // Avatars are tracked incrementally, so every way an avatar becomes
    // downloadable must still reach `downloadFile`: arriving before Ready,
    // a photo change while data saver is on (sent once it is off), and a
    // completed avatar evicted from TDLib's cache.
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    let file = |id: i32, path: &str, completed: bool| {
        format!(
            r#"{{"@type":"file","id":{id},"size":24,"expected_size":24,"local":{{"@type":"localFile","path":"{path}","can_be_downloaded":true,"can_be_deleted":true,"is_downloading_active":false,"is_downloading_completed":{completed},"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"x","unique_id":"u{id}","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":24}}}}"#
        )
    };
    let downloads = |recorder: &RecordingSender, id: i32| {
        recorder
            .snapshot()
            .iter()
            .filter(|j| {
                j.contains("\"@type\":\"downloadFile\"") && j.contains(&format!("\"file_id\":{id}"))
            })
            .count()
    };
    let tick = r#"{"@type":"updateChatTitle","chat_id":7,"title":"c"}"#;
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":7,"title":"c","type":{{"@type":"chatTypePrivate","user_id":7}},"unread_count":0,"photo":{{"@type":"chatPhotoInfo","small":{},"big":null,"minithumbnail":null,"has_animation":false,"is_personal":false}}}}}}"#,
            file(91, "", false)
        ),
    );
    assert_eq!(downloads(&recorder, 91), 0, "nothing before Ready");
    ingest(
        &mut driver,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    assert_eq!(downloads(&recorder, 91), 1, "pre-Ready avatar after Ready");

    driver.session.settings.media_prefs.data_saver = true;
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"updateChatPhoto","chat_id":7,"photo":{{"@type":"chatPhotoInfo","small":{},"big":null,"minithumbnail":null,"has_animation":false,"is_personal":false}}}}"#,
            file(93, "", false)
        ),
    );
    assert_eq!(
        downloads(&recorder, 93),
        1,
        "data saver does not pause avatars"
    );
    driver.session.settings.media_prefs.data_saver = false;
    ingest(&mut driver, tick);
    assert_eq!(downloads(&recorder, 93), 1, "sent once");

    let extra = recorder
        .snapshot()
        .iter()
        .filter_map(|j| serde_json::from_str::<Value>(j).ok())
        .find(|v| v["@type"] == "downloadFile" && v["file_id"] == 93)
        .and_then(|v| v["@extra"].as_str().map(str::to_string))
        .expect("downloadFile extra");
    ingest(
        &mut driver,
        &file(93, "/tmp/a.jpg", true).replacen("{", &format!(r#"{{"@extra":"{extra}","#), 1),
    );
    ingest(&mut driver, tick);
    assert_eq!(downloads(&recorder, 93), 1, "completed avatar not re-sent");
    ingest(
        &mut driver,
        &format!(r#"{{"@type":"updateFile","file":{}}}"#, file(93, "", false)),
    );
    ingest(&mut driver, tick);
    assert_eq!(
        downloads(&recorder, 93),
        2,
        "evicted avatar downloads again"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failed_automatic_downloads_are_not_retried_on_every_ingest() {
    // An automatic download that TDLib stops (active → idle without
    // completing) or refuses must not be re-sent by the next ingest —
    // that turns every update into another `downloadFile`. Telegram X
    // treats a stopped download as paused until the user asks again
    // (`TdlibFilesManager.onFileUpdate` → `STATE_PAUSED`).
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    let file = |id: i32, active: bool| {
        format!(
            r#"{{"@type":"file","id":{id},"size":24,"expected_size":24,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":{active},"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"x","unique_id":"u{id}","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":24}}}}"#
        )
    };
    let downloads = |recorder: &RecordingSender, id: i32| {
        recorder
            .snapshot()
            .iter()
            .filter(|j| {
                j.contains("\"@type\":\"downloadFile\"") && j.contains(&format!("\"file_id\":{id}"))
            })
            .count()
    };
    for (chat_id, file_id) in [(7, 91), (8, 92)] {
        ingest(
            &mut driver,
            &format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":{chat_id},"title":"c","type":{{"@type":"chatTypePrivate","user_id":{chat_id}}},"unread_count":0,"photo":{{"@type":"chatPhotoInfo","small":{},"big":null,"minithumbnail":null,"has_animation":false,"is_personal":false}}}}}}"#,
                file(file_id, false)
            ),
        );
    }
    assert_eq!(downloads(&recorder, 91), 1);
    assert_eq!(downloads(&recorder, 92), 1);
    let extra_for = |recorder: &RecordingSender, id: i32| {
        recorder
            .snapshot()
            .iter()
            .filter_map(|j| serde_json::from_str::<Value>(j).ok())
            .find(|v| v["@type"] == "downloadFile" && v["file_id"] == id)
            .and_then(|v| v["@extra"].as_str().map(str::to_string))
            .expect("downloadFile extra")
    };
    // 91: TDLib accepts (`downloadFile` answers the active file at once),
    // then stops the download without completing it.
    let accepted = file(91, true).replacen(
        "{",
        &format!(r#"{{"@extra":"{}","#, extra_for(&recorder, 91)),
        1,
    );
    ingest(&mut driver, &accepted);
    ingest(
        &mut driver,
        &format!(r#"{{"@type":"updateFile","file":{}}}"#, file(91, true)),
    );
    ingest(
        &mut driver,
        &format!(r#"{{"@type":"updateFile","file":{}}}"#, file(91, false)),
    );
    // 92: TDLib refuses the request.
    let extra = extra_for(&recorder, 92);
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"FILE_ID_INVALID"}}"#
        ),
    );
    for _ in 0..3 {
        ingest(
            &mut driver,
            r#"{"@type":"updateChatTitle","chat_id":7,"title":"c"}"#,
        );
    }
    assert_eq!(downloads(&recorder, 91), 1, "stopped download not re-sent");
    assert_eq!(downloads(&recorder, 92), 1, "refused download not re-sent");
    // The user can still ask for the file explicitly.
    assert!(
        driver
            .download_user_file(FileId(91), None)
            .unwrap()
            .is_some()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_transfer_tdlib_runs_on_its_own_can_be_cancelled() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        let owned = copy_and_parse(json, &seq, &dyn_sink).expect("parses");
        driver.ingest(owned).expect("ingests");
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    let file = |active: bool| {
        format!(
            r#"{{"@type":"updateFile","file":{{"@type":"file","id":9,"size":100,"expected_size":100,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":{active},"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":40,"downloaded_size":40}},"remote":{{"@type":"remoteFile","id":"r","unique_id":"u","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":100}}}}}}"#
        )
    };
    // Another device's download, resumed by TDLib: none of ours.
    ingest(&mut driver, &file(true));
    let downloads = |driver: &ConnectDriver<Arc<RecordingSender>>| {
        driver
            .session
            .media
            .downloads
            .is_downloading(9, &driver.session.media.files)
    };
    assert!(downloads(&driver), "the row shows the transfer");
    assert_eq!(driver.cancel_download(FileId(9)), Ok(true));
    let sent = recorder.snapshot();
    let cancel: Value = serde_json::from_str(sent.last().expect("a request")).unwrap();
    assert_eq!(cancel["@type"], "cancelDownloadFile");
    assert_eq!(cancel["file_id"], 9);
    assert!(!downloads(&driver), "the row stops at once");
    assert!(
        !driver.session.should_download(FileId(9)),
        "no automatic download undoes the cancel"
    );
    // TDLib confirms: the file is idle and nothing is left behind.
    ingest(&mut driver, &file(false));
    assert!(!downloads(&driver));
    assert_eq!(driver.cancel_download(FileId(9)), Ok(false), "nothing left");
    // Asked for again: it downloads.
    assert!(matches!(
        driver.download_user_file(FileId(9), None),
        Ok(Some(_))
    ));
    // Cancelled and asked for again before TDLib reports it idle: it
    // downloads again.
    ingest(&mut driver, &file(true));
    assert_eq!(driver.cancel_download(FileId(9)), Ok(true));
    assert!(matches!(
        driver.download_user_file(FileId(9), None),
        Ok(Some(_))
    ));
    assert!(downloads(&driver));
    let _ = std::fs::remove_dir_all(&dir);
}

fn paused_update(id: i32, paused: bool) -> String {
    format!(
        r#"{{"@type":"updateFileDownload","file_id":{id},"complete_date":0,"is_paused":{paused},"counts":{{"@type":"downloadedFileCounts","being_downloaded":1,"recently_downloaded":0}}}}"#
    )
}

fn file_update(id: i32, size: i64, done: i64) -> String {
    format!(
        r#"{{"@type":"updateFile","file":{{"@type":"file","id":{id},"size":{size},"expected_size":{size},"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":true,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":{done},"downloaded_size":{done}}},"remote":{{"@type":"remoteFile","id":"r","unique_id":"u","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":{size}}}}}}}"#
    )
}

#[test]
fn a_low_disk_pauses_only_the_listed_downloads_that_would_not_fit() {
    const MIB: u64 = 1 << 20;
    const CLOSE: u64 = FLOORS.close;
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    driver
        .download_user_file(FileId(51), Some((ChatId(7), 99)))
        .unwrap();
    driver
        .download_user_file(FileId(52), Some((ChatId(7), 98)))
        .unwrap();
    let big = 900 * MIB as i64;
    ingest(&mut driver, &file_update(51, big, 100 * MIB as i64));
    ingest(&mut driver, &file_update(52, 10 * MIB as i64, 0));
    let base = recorder.snapshot().len();

    driver
        .note_disk(DiskState::Low, Some(CLOSE + 500 * MIB), &FLOORS)
        .unwrap();
    assert!(driver.session.media.disk.holds_auto_downloads());
    let sent = recorder.snapshot();
    assert_eq!(sent.len(), base + 1, "the 10 MiB file fits: {sent:?}");
    let pause: Value = serde_json::from_str(&sent[base]).unwrap();
    assert_eq!(pause["@type"], "toggleDownloadIsPaused");
    assert_eq!(pause["file_id"], 51);
    assert_eq!(pause["is_paused"], true);

    assert!(
        !driver.download_fits_disk(FileId(51)),
        "a resume is refused"
    );
    assert!(driver.download_fits_disk(FileId(52)));
    ingest(&mut driver, &paused_update(51, true));

    driver
        .note_disk(DiskState::Healthy, Some(CLOSE + 900 * MIB), &FLOORS)
        .unwrap();
    assert!(!driver.session.media.disk.holds_auto_downloads());
    assert!(driver.download_fits_disk(FileId(51)));
    let sent = recorder.snapshot();
    assert_eq!(
        sent.len(),
        base + 2,
        "only the disk's pause is undone: {sent:?}"
    );
    let resume: Value = serde_json::from_str(&sent[base + 1]).unwrap();
    assert_eq!(resume["@type"], "toggleDownloadIsPaused");
    assert_eq!(resume["file_id"], 51);
    assert_eq!(resume["is_paused"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_full_disk_held_open_for_a_call_pauses_every_listed_download() {
    const MIB: u64 = 1 << 20;
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    driver
        .download_user_file(FileId(52), Some((ChatId(7), 98)))
        .unwrap();
    ingest(&mut driver, &file_update(52, 10 * MIB as i64, 0));
    let base = recorder.snapshot().len();
    driver
        .note_disk(DiskState::Full, Some(FLOORS.close / 2), &FLOORS)
        .unwrap();
    let sent = recorder.snapshot();
    assert_eq!(
        sent.len(),
        base + 1,
        "even a small file is paused: {sent:?}"
    );
    let pause: Value = serde_json::from_str(&sent[base]).unwrap();
    assert_eq!(pause["file_id"], 52);
    assert_eq!(pause["is_paused"], true);
    assert!(
        !driver.download_fits_disk(FileId(52)),
        "a resume is refused"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_download_resumed_on_a_low_disk_is_paused_again_and_said_so() {
    const MIB: u64 = 1 << 20;
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    driver
        .download_user_file(FileId(51), Some((ChatId(7), 99)))
        .unwrap();
    ingest(&mut driver, &file_update(51, 900 * MIB as i64, 0));
    let low = Some(FLOORS.close + 500 * MIB);
    assert_eq!(driver.note_disk(DiskState::Low, low, &FLOORS).unwrap(), 0);
    ingest(&mut driver, &paused_update(51, true));
    ingest(&mut driver, &paused_update(51, false));
    assert_eq!(
        driver.note_disk(DiskState::Low, low, &FLOORS).unwrap(),
        1,
        "resumed elsewhere, paused again"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn avatar_driver() -> (
    ConnectDriver<Arc<RecordingSender>>,
    Arc<RecordingSender>,
    Arc<dyn DiagnosticSink>,
    std::path::PathBuf,
) {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    (driver, recorder, dyn_sink, dir)
}

fn avatar_downloads(recorder: &RecordingSender, id: i32) -> Vec<String> {
    let needle = format!("\"file_id\":{id}");
    recorder
        .snapshot()
        .iter()
        .filter(|j| {
            j.contains("downloadFile") && !j.contains("cancelDownloadFile") && j.contains(&needle)
        })
        .cloned()
        .collect()
}

fn avatar_user(id: i64, file: i32) -> String {
    format!(
        r#"{{"@type":"updateUser","user":{{"id":{id},"first_name":"U","type":{{"@type":"userTypeRegular"}},"profile_photo":{{"@type":"profilePhoto","small":{{"@type":"file","id":{file},"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"is_downloading_completed":false}}}},"big":null}}}}}}"#
    )
}

fn tick_on_screen(driver: &mut ConnectDriver<Arc<RecordingSender>>) {
    driver.poll_ticks(
        crate::connect::TickScope::OnScreen {
            settings_open: false,
        },
        crate::clock::Instant::now(),
        ONLINE,
    );
}

fn error_answer(request: &str, message: &str) -> String {
    let extra = serde_json::from_str::<Value>(request).unwrap()["@extra"]
        .as_str()
        .unwrap()
        .to_owned();
    format!(r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"{message}"}}"#)
}

#[test]
fn a_claimed_avatar_survives_an_error_and_a_cancel_and_ignores_data_saver() {
    let (mut driver, recorder, dyn_sink, dir) = avatar_driver();
    let seq = AtomicU64::new(0);
    let feed = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    feed(
        &mut driver,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    // 1. An error reply: the count drops and a frame's claim sends nothing more.
    feed(&mut driver, &avatar_user(42, 92));
    assert_eq!(driver.session.user_photo_path(42), None);
    tick_on_screen(&mut driver);
    let sent = avatar_downloads(&recorder, 92);
    assert_eq!(sent.len(), 1);
    assert!(driver.session.requests.has_download(FileId(92)));
    feed(&mut driver, &error_answer(&sent[0], "FILE_ID_INVALID"));
    assert!(!driver.session.requests.has_download(FileId(92)));
    for _ in 0..5 {
        assert_eq!(driver.session.user_photo_path(42), None);
        tick_on_screen(&mut driver);
    }
    assert_eq!(
        avatar_downloads(&recorder, 92).len(),
        1,
        "failed file re-sent"
    );
    // 2. A cancel with the answer still out, then the answer.
    feed(&mut driver, &avatar_user(43, 93));
    assert_eq!(driver.session.user_photo_path(43), None);
    tick_on_screen(&mut driver);
    let sent = avatar_downloads(&recorder, 93);
    assert_eq!(sent.len(), 1);
    assert!(driver.cancel_download(FileId(93)).unwrap());
    assert!(
        driver.session.requests.has_download(FileId(93)),
        "answer still out"
    );
    feed(&mut driver, &error_answer(&sent[0], "cancelled"));
    assert!(!driver.session.requests.has_download(FileId(93)));
    // 3. "Download media automatically" off (data saver) holds back message
    // media only: a sender's avatar is still fetched.
    feed(&mut driver, &avatar_user(44, 94));
    driver.session.settings.media_prefs.data_saver = true;
    assert_eq!(driver.session.user_photo_path(44), None);
    tick_on_screen(&mut driver);
    assert_eq!(avatar_downloads(&recorder, 94).len(), 1);
    driver.session.settings.media_prefs.data_saver = false;
    // 4. Background scope never drains.
    feed(&mut driver, &avatar_user(45, 95));
    assert_eq!(driver.session.user_photo_path(45), None);
    driver.poll_ticks(
        crate::connect::TickScope::Background,
        crate::clock::Instant::now(),
        ONLINE,
    );
    assert!(avatar_downloads(&recorder, 95).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_a_claim_the_next_pass_sends_wakes_it() {
    let (mut driver, recorder, dyn_sink, dir) = avatar_driver();
    let seq = AtomicU64::new(0);
    let feed = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    let wake = crate::wake::Signal::new();
    feed(
        &mut driver,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    feed(&mut driver, &avatar_user(46, 96));
    assert_eq!(driver.session.user_photo_path_waking(46, &wake), None);
    assert_eq!(wake.epoch(), 1, "the claim wakes the pass that sends it");
    assert_eq!(driver.session.user_photo_path_waking(46, &wake), None);
    assert_eq!(wake.epoch(), 1, "a repeat before that pass costs nothing");
    tick_on_screen(&mut driver);
    assert_eq!(avatar_downloads(&recorder, 96).len(), 1);
    for _ in 0..3 {
        assert_eq!(driver.session.user_photo_path_waking(46, &wake), None);
        tick_on_screen(&mut driver);
    }
    assert_eq!(wake.epoch(), 1, "a file in flight never wakes the loop");
    let sent = avatar_downloads(&recorder, 96);
    feed(&mut driver, &error_answer(&sent[0], "FILE_ID_INVALID"));
    for _ in 0..3 {
        assert_eq!(driver.session.user_photo_path_waking(46, &wake), None);
        tick_on_screen(&mut driver);
    }
    assert_eq!(avatar_downloads(&recorder, 96).len(), 1);
    assert_eq!(
        wake.epoch(),
        1,
        "a failed file is not sent, so it never wakes"
    );
    feed(&mut driver, &avatar_user(47, 97));
    driver.session.settings.media_prefs.data_saver = true;
    assert_eq!(driver.session.user_photo_path_waking(47, &wake), None);
    assert_eq!(
        wake.epoch(),
        2,
        "\"Download media automatically\" off does not hold an avatar back"
    );
    tick_on_screen(&mut driver);
    assert_eq!(avatar_downloads(&recorder, 97).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn downloads_a_low_disk_paused_resume_in_the_next_tdlib_instance() {
    const MIB: u64 = 1 << 20;
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let seq = AtomicU64::new(0);
    let ready = r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#;

    // The first instance pauses a download at Low, then closes (a full
    // disk, or a quit).
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), sink.clone());
    let mut first = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    first
        .ingest(copy_and_parse(ready, &seq, &sink).unwrap())
        .unwrap();
    first
        .download_user_file(FileId(51), Some((ChatId(7), 99)))
        .unwrap();
    first
        .ingest(copy_and_parse(&file_update(51, 900 * MIB as i64, 0), &seq, &sink).unwrap())
        .unwrap();
    first
        .note_disk(DiskState::Low, Some(FLOORS.close + 500 * MIB), &FLOORS)
        .unwrap();
    drop(first);

    // The next instance knows the file under another id.
    let prepared =
        prepare_connect(&dir, AccountKey::primary(), &store, &test_credentials()).expect("prepare");
    let recorder = Arc::new(RecordingSender::new());
    let mut session = Session::new(AccountKey::primary(), sink.clone());
    session.settings.data_storage = crate::data_settings::load_data_storage_prefs(&prepared.paths);
    let mut next = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    next.ingest(copy_and_parse(ready, &seq, &sink).unwrap())
        .unwrap();
    let base = recorder.snapshot().len();
    next.note_disk(DiskState::Healthy, Some(FLOORS.warn_clear), &FLOORS)
        .unwrap();
    let sent = recorder.snapshot();
    assert_eq!(sent.len(), base + 1, "{sent:?}");
    let search: Value = serde_json::from_str(&sent[base]).unwrap();
    assert_eq!(search["@type"], "searchFileDownloads");
    assert_eq!(search["only_active"], true);
    let extra = search["@extra"].as_str().unwrap().to_string();
    let download = |file_id: i32, message_id: i64| {
        format!(
            r#"{{"@type":"fileDownload","file_id":{file_id},"message":{{"@type":"message","id":{message_id},"chat_id":7,"is_outgoing":false,"date":1700000000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"hi","entities":[]}}}}}},"add_date":1700000100,"complete_date":0,"is_paused":true}}"#
        )
    };
    let found = format!(
        r#"{{"@type":"foundFileDownloads","@extra":"{extra}","total_counts":{{"@type":"downloadedFileCounts","active_count":2,"paused_count":2,"completed_count":0}},"files":[{},{}],"next_offset":""}}"#,
        download(77, 99),
        download(78, 100),
    );
    next.ingest(copy_and_parse(&found, &seq, &sink).unwrap())
        .unwrap();
    let sent = recorder.snapshot();
    assert_eq!(
        sent.len(),
        base + 2,
        "only the disk's pause is undone: {sent:?}"
    );
    let resume: Value = serde_json::from_str(&sent[base + 1]).unwrap();
    assert_eq!(resume["@type"], "toggleDownloadIsPaused");
    assert_eq!(resume["file_id"], 77);
    assert_eq!(resume["is_paused"], false);
    let saved = crate::data_settings::load_data_storage_prefs(&next.paths);
    assert!(saved.disk_paused.is_empty(), "{:?}", saved.disk_paused);
    next.note_disk(DiskState::Healthy, Some(FLOORS.warn_clear), &FLOORS)
        .unwrap();
    assert_eq!(recorder.snapshot().len(), base + 2, "searched once");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_download_the_user_paused_stays_paused_when_the_disk_recovers() {
    const MIB: u64 = 1 << 20;
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    driver
        .download_user_file(FileId(51), Some((ChatId(7), 99)))
        .unwrap();
    ingest(&mut driver, &file_update(51, 900 * MIB as i64, 0));
    driver
        .note_disk(DiskState::Low, Some(FLOORS.close + 500 * MIB), &FLOORS)
        .unwrap();
    ingest(&mut driver, &paused_update(51, true));
    driver.resume_download(FileId(51)).unwrap();
    ingest(&mut driver, &paused_update(51, false));
    driver.pause_download(FileId(51)).unwrap();
    ingest(&mut driver, &paused_update(51, true));
    let base = recorder.snapshot().len();
    driver
        .note_disk(DiskState::Healthy, Some(FLOORS.warn_clear), &FLOORS)
        .unwrap();
    let sent = recorder.snapshot();
    let resumed = sent[base..].iter().any(|json| {
        let v: Value = serde_json::from_str(json).unwrap();
        v["@type"] == "toggleDownloadIsPaused" && v["file_id"] == 51 && v["is_paused"] == false
    });
    assert!(!resumed, "the user's pause was overridden: {sent:?}");
    assert!(driver.session.settings.data_storage.disk_paused.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

fn paused_found(file_id: i32, message: i64) -> crate::telegram::envelope::ParsedFileDownload {
    crate::telegram::envelope::ParsedFileDownload {
        file_id,
        add_date: 0,
        complete_date: 0,
        is_paused: true,
        name: None,
        files: Vec::new(),
        chat_id: Some(ChatId(7)),
        message_id: Some(message),
    }
}

const SEARCH_REQUEST: RequestId = RequestId(5);

fn asked_search(keys: &[(i64, i64)]) -> DiskSearch {
    DiskSearch::Asked {
        request: SEARCH_REQUEST,
        keys: keys.iter().copied().collect(),
        wait: None,
    }
}

#[test]
fn a_pause_saved_while_the_saved_pause_search_runs_is_kept() {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let mut session = Session::new(AccountKey::primary(), sink.clone());
    session.settings.data_storage.disk_paused.insert((7, 99));
    session.settings.data_storage.disk_paused.insert((7, 100));
    session.media.disk_search = asked_search(&[(7, 99), (7, 100)]);
    session.settings.data_storage.disk_paused.insert((7, 101));
    session.apply_disk_paused_found(
        SEARCH_REQUEST,
        vec![paused_found(77, 99), paused_found(79, 101)],
    );
    assert_eq!(session.media.disk_resume_due, [77]);
    let saved = &session.settings.data_storage.disk_paused;
    assert_eq!(saved.iter().copied().collect::<Vec<_>>(), [(7, 101)]);
}

#[test]
fn a_saved_pause_found_on_a_low_disk_waits_for_a_healthy_one() {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let mut session = Session::new(AccountKey::primary(), sink);
    session.media.disk = crate::state::DiskPressure::Low { room: Some(1) };
    session.settings.data_storage.disk_paused.insert((7, 99));
    session.media.disk_search = asked_search(&[(7, 99)]);
    session.apply_disk_paused_found(SEARCH_REQUEST, vec![paused_found(77, 99)]);
    assert!(session.media.disk_resume_due.is_empty());
    assert!(session.media.disk_paused.contains(&77));
    assert!(session.settings.data_storage.disk_paused.contains(&(7, 99)));
}

#[test]
fn a_failed_resume_keeps_the_rest_paused_for_the_next_healthy_reading() {
    use super::super::flood_retry_lost::SwitchSender;
    use std::sync::atomic::{AtomicBool, Ordering};
    const MIB: u64 = 1 << 20;
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let down = Arc::new(AtomicBool::new(false));
    let sender = SwitchSender {
        inner: recorder.clone(),
        down: down.clone(),
    };
    let session = Session::new(AccountKey::primary(), sink.clone());
    let mut driver = ConnectDriver::new(session, sender, test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    let ingest = |driver: &mut ConnectDriver<SwitchSender>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    for (file, message) in [(51, 99), (52, 100)] {
        driver
            .download_user_file(FileId(file), Some((ChatId(7), message)))
            .unwrap();
        ingest(&mut driver, &file_update(file, 900 * MIB as i64, 0));
    }
    driver
        .note_disk(DiskState::Low, Some(FLOORS.close + 500 * MIB), &FLOORS)
        .unwrap();
    for file in [51, 52] {
        ingest(&mut driver, &paused_update(file, true));
    }
    assert_eq!(driver.session.media.disk_paused.len(), 2);

    // The first resume cannot be sent: both stay the disk's to resume.
    down.store(true, Ordering::SeqCst);
    assert!(
        driver
            .note_disk(DiskState::Healthy, Some(FLOORS.warn_clear), &FLOORS)
            .is_err()
    );
    assert_eq!(driver.session.media.disk_paused.len(), 2);
    assert_eq!(driver.session.settings.data_storage.disk_paused.len(), 2);

    // The next healthy reading resumes both.
    down.store(false, Ordering::SeqCst);
    let base = recorder.snapshot().len();
    driver
        .note_disk(DiskState::Healthy, Some(FLOORS.warn_clear), &FLOORS)
        .unwrap();
    let resumed = recorder.snapshot()[base..]
        .iter()
        .filter(|json| {
            let v: Value = serde_json::from_str(json).unwrap();
            v["@type"] == "toggleDownloadIsPaused" && v["is_paused"] == false
        })
        .count();
    assert_eq!(resumed, 2);
    assert!(driver.session.media.disk_paused.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_saved_pause_search_asks_again_and_a_stale_answer_is_ignored() {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let mut session = Session::new(AccountKey::primary(), sink.clone());
    session.settings.data_storage.disk_paused.insert((7, 99));
    let request = session.request(
        crate::state::RequestPurpose::Media(crate::state::MediaPurpose::SearchDiskPausedDownloads),
        None,
    );
    let asked = DiskSearch::Asked {
        request,
        keys: [(7, 99)].into_iter().collect(),
        wait: None,
    };
    session.media.disk_search = asked.clone();
    // An answer for another request leaves the search waiting.
    session.apply_disk_paused_found(RequestId(request.0 + 1), vec![paused_found(77, 99)]);
    assert_eq!(session.media.disk_search, asked);
    assert!(session.media.disk_resume_due.is_empty());
    // Its failure pauses it, so the next readings do not ask at once.
    let seq = AtomicU64::new(1);
    let failed = format!(
        r#"{{"@type":"error","@extra":"{}","code":500,"message":"INTERNAL"}}"#,
        request.0
    );
    let before = crate::clock::Instant::now();
    session.apply(copy_and_parse(&failed, &seq, &sink).unwrap());
    let DiskSearch::Failed { until, wait } = session.media.disk_search else {
        panic!("the failed search pauses: {:?}", session.media.disk_search);
    };
    assert!(
        !session.media.disk_search.due(before),
        "paused right after the failure"
    );
    assert!(
        session.media.disk_search.due(until),
        "asked again after the pause"
    );
    assert_eq!(session.media.disk_search.pause(), Some(wait));
}

#[test]
fn a_lost_saved_pause_search_asks_again() {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let mut session = Session::new(AccountKey::primary(), sink);
    let request = session.request(
        crate::state::RequestPurpose::Media(crate::state::MediaPurpose::SearchDiskPausedDownloads),
        None,
    );
    session.media.disk_search = asked_search(&[(7, 99)]);
    if let DiskSearch::Asked { request: asked, .. } = &mut session.media.disk_search {
        *asked = request;
    }
    // The sweep drops a search that TDLib never answered (its TTL), and
    // that settles it like a failure.
    let sink_conn = crate::telegram::ConnectionState::Ready;
    session.connection = sink_conn;
    let later = crate::clock::Instant::now() + crate::state::PENDING_REQUEST_TTL * 2;
    assert!(session.sweep_stale_requests(later, crate::state::PENDING_REQUEST_TTL, |_| false));
    assert!(matches!(
        session.media.disk_search,
        DiskSearch::Failed { .. }
    ));
}

/// Sweep 08-006: each failure of the saved-pause search doubles the pause
/// before the next ask, and another request's failure changes nothing.
#[test]
fn a_refused_saved_pause_search_backs_off() {
    let t0 = crate::clock::Instant::now();
    let mut search = asked_search(&[(7, 99)]);
    search.failed(RequestId(SEARCH_REQUEST.0 + 1), t0);
    assert!(matches!(search, DiskSearch::Asked { .. }), "not its ask");
    search.failed(SEARCH_REQUEST, t0);
    let DiskSearch::Failed { wait: first, .. } = search else {
        panic!("failed: {search:?}");
    };
    assert!(!search.due(t0));
    // Asked again after the pause, and refused again: twice the pause.
    let again = DiskSearch::Asked {
        request: SEARCH_REQUEST,
        keys: [(7, 99)].into_iter().collect(),
        wait: search.pause(),
    };
    let mut search = again;
    search.failed(SEARCH_REQUEST, t0);
    let DiskSearch::Failed { wait: second, .. } = search else {
        panic!("failed again: {search:?}");
    };
    assert_eq!(second, first * 2);
}

#[test]
fn delete_cached_file_releases_tdlib_cache_while_keeping_saved_copy_ready() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let dl_dir = dir.join("Downloads");
    std::fs::create_dir_all(&dl_dir).unwrap();
    let saved_file = dl_dir.join("report.pdf");
    std::fs::write(&saved_file, b"pdf-bytes").unwrap();

    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );

    driver
        .download_user_file_to(
            FileId(42),
            Some((ChatId(7), 99)),
            crate::state::SaveTarget::Folder {
                dir: dl_dir.clone(),
                name: "report.pdf".to_string(),
            },
        )
        .unwrap();
    ingest(
        &mut driver,
        r#"{"@type":"updateFile","file":{"@type":"file","id":42,"size":9,"expected_size":9,"local":{"@type":"localFile","path":"/td/documents/report.pdf","can_be_downloaded":true,"can_be_deleted":true,"is_downloading_active":false,"is_downloading_completed":true,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":9},"remote":{"@type":"remoteFile","id":"r42","unique_id":"rem-doc-42","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":9}}}"#,
    );
    let due = driver.session.media.folder_saves.take_due();
    assert_eq!(due.len(), 1);

    let remote = driver
        .session
        .file(FileId(42))
        .unwrap()
        .remote_unique_id
        .clone();
    driver
        .session
        .media
        .folder_saves
        .note_saved(42, &remote, saved_file.clone());
    let snapshot = driver.session.media.folder_saves.saved_by_remote_snapshot();
    crate::state::save_saved_documents(driver.account_root(), &snapshot).unwrap();
    driver.delete_cached_file(FileId(42)).unwrap();

    let sent = recorder.snapshot();
    let delete_req: Value = serde_json::from_str(sent.last().unwrap()).unwrap();
    assert_eq!(delete_req["@type"], "deleteFile");
    assert_eq!(delete_req["file_id"], 42);

    // TDLib clears its local cache path after `deleteFile`.
    ingest(
        &mut driver,
        r#"{"@type":"updateFile","file":{"@type":"file","id":42,"size":9,"expected_size":9,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"r42","unique_id":"rem-doc-42","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":9}}}"#,
    );
    assert!(driver.session.has_local_file(FileId(42)));
    assert_eq!(
        driver.session.local_file_path(FileId(42)),
        Some(saved_file.as_path())
    );
    let recent: Vec<i32> = driver
        .session
        .media
        .downloads
        .recent_with_saves(
            &driver.session.media.files,
            &driver.session.media.folder_saves,
        )
        .collect();
    assert_eq!(recent, vec![42]);

    // After restart (session closed -> fresh TDLib file_id 99), `saved_documents.json`
    // restores recognition via `remote_unique_id`.
    driver.session.media.folder_saves.clear();
    assert!(!driver.session.has_local_file(FileId(99)));
    driver
        .session
        .media
        .folder_saves
        .set_saved_by_remote(crate::state::load_saved_documents(driver.account_root()));
    ingest(
        &mut driver,
        r#"{"@type":"updateFile","file":{"@type":"file","id":99,"size":9,"expected_size":9,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"r42","unique_id":"rem-doc-42","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":9}}}"#,
    );
    assert_eq!(
        driver.session.local_file_path(FileId(99)),
        Some(saved_file.as_path())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn download_queue_pause_all_and_remove_all_flow() {
    use crate::state::{DownloadClearScope, DownloadStatusView};
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink;
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let parse_ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    parse_ingest(
        &mut driver,
        r#"{"@type":"updateFile","file":{"@type":"file","id":51,"size":100,"expected_size":100,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":true,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":20},"remote":{"@type":"remoteFile","id":"r51","unique_id":"u51","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":100}}}"#,
    );
    parse_ingest(
        &mut driver,
        r#"{"@type":"updateFile","file":{"@type":"file","id":52,"size":100,"expected_size":100,"local":{"@type":"localFile","path":"/tmp/f52","can_be_downloaded":true,"can_be_deleted":true,"is_downloading_active":false,"is_downloading_completed":true,"download_offset":0,"downloaded_prefix_size":100,"downloaded_size":100},"remote":{"@type":"remoteFile","id":"r52","unique_id":"u52","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":100}}}"#,
    );
    driver.session.begin_user_download(FileId(51));
    driver.session.media.downloads.record_finished(52);

    assert!(driver.toggle_all_downloads_paused(true).unwrap());
    let req = sent_request(&recorder, "toggleAllDownloadsArePaused");
    assert_eq!(req["@type"], "toggleAllDownloadsArePaused");
    assert_eq!(req["are_paused"], true);
    let extra = req["@extra"].as_str().unwrap().to_string();
    parse_ingest(
        &mut driver,
        &format!(r#"{{"@type":"ok","@extra":"{extra}"}}"#),
    );
    assert_eq!(
        driver
            .session
            .media
            .downloads
            .status(51, &driver.session.media.files),
        DownloadStatusView::Paused
    );

    assert!(driver.toggle_all_downloads_paused(false).unwrap());
    let req = sent_request(&recorder, "toggleAllDownloadsArePaused");
    assert_eq!(req["are_paused"], false);
    let extra = req["@extra"].as_str().unwrap().to_string();
    parse_ingest(
        &mut driver,
        &format!(r#"{{"@type":"ok","@extra":"{extra}"}}"#),
    );
    assert_eq!(
        driver
            .session
            .media
            .downloads
            .status(51, &driver.session.media.files),
        DownloadStatusView::Downloading
    );

    assert!(
        driver
            .remove_all_downloads(DownloadClearScope::All, true)
            .unwrap()
    );
    let req = sent_request(&recorder, "removeAllFilesFromDownloads");
    assert_eq!(req["@type"], "removeAllFilesFromDownloads");
    assert_eq!(req["only_active"], false);
    assert_eq!(req["only_completed"], false);
    assert_eq!(req["delete_from_cache"], true);
    let extra = req["@extra"].as_str().unwrap().to_string();
    parse_ingest(
        &mut driver,
        &format!(r#"{{"@type":"ok","@extra":"{extra}"}}"#),
    );
    assert_eq!(driver.session.media.downloads.user_count(), 0);
    assert_eq!(
        driver
            .session
            .media
            .downloads
            .recent(&driver.session.media.files)
            .count(),
        0
    );

    // Nothing left to clear -> no-op Ok(false).
    assert!(
        !driver
            .remove_all_downloads(DownloadClearScope::All, false)
            .unwrap()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn chat_list_photos_download_with_automatic_media_download_off() {
    let (mut driver, recorder, dyn_sink, dir) = avatar_driver();
    let seq = AtomicU64::new(0);
    driver.session.settings.media_prefs.data_saver = true;
    let mut feed = |json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    feed(
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    let small = r#"{"@type":"file","id":96,"size":24,"expected_size":24,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"x","unique_id":"u","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":24}}"#;
    feed(&format!(
        r#"{{"@type":"updateNewChat","chat":{{"id":-1007,"title":"Group","type":{{"@type":"chatTypeBasicGroup","basic_group_id":7}},"unread_count":0,"photo":{{"@type":"chatPhotoInfo","small":{small},"big":null,"minithumbnail":null,"has_animation":false,"is_personal":false}}}}}}"#
    ));
    assert_eq!(avatar_downloads(&recorder, 96).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
