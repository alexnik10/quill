//! The originals of files you sent show from where TDLib says they are,
//! outside the account's media folders, and count as not downloaded once
//! they are gone (issue 1689).
use super::common::*;
use super::*;
use crate::local_path::sandboxed_display_path;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const ME: i64 = 7;

struct Sent {
    session: Session,
    sink: Arc<MemorySink>,
    seq: AtomicU64,
    /// Where your files are; no root allows it.
    dir: PathBuf,
}

impl Sent {
    fn new(name: &str) -> Self {
        let (mut session, sink) = session();
        session.my_user_id = Some(ME);
        let dir = crate::scratch::process_dir("quill-own-originals").join(name);
        std::fs::create_dir_all(dir.join("tdlib_files")).expect("test folder");
        session.set_media_folders(vec![dir.join("tdlib_files")]);
        Self {
            session,
            sink,
            seq: AtomicU64::new(0),
            dir,
        }
    }

    fn write(&self, name: &str) -> PathBuf {
        let path = self.dir.join(name);
        std::fs::write(&path, [7_u8; 24]).expect("original");
        path
    }

    fn apply(&mut self, update: Value) {
        apply_json(
            &mut self.session,
            &self.seq,
            &self.sink,
            &update.to_string(),
        );
    }

    /// What every surface asks before it draws a file.
    fn shows(&self, file: i32) -> bool {
        let media_folder = self.dir.join("tdlib_files");
        self.session
            .file(FileId(file))
            .and_then(|file| file.usable_path())
            .and_then(|path| sandboxed_display_path(path, &[media_folder]))
            .is_some()
    }

    fn on_disk_for_quill(&self, file: i32) -> bool {
        self.session.has_local_file(FileId(file))
    }
}

fn file(id: i32, path: &Path) -> Value {
    let raw = media_file_json(id, &path.to_string_lossy(), true);
    serde_json::from_str(&raw).expect("file JSON")
}

fn message(id: i64, chat: i64, outgoing: bool, sender: Value, content: Value) -> Value {
    json!({ "@type": "updateNewMessage", "message": {
        "@type": "message", "id": id, "chat_id": chat, "date": 1_800_000_000,
        "sender_id": sender, "is_outgoing": outgoing, "content": content
    }})
}

fn user(id: i64) -> Value {
    json!({ "@type": "messageSenderUser", "user_id": id })
}

fn text() -> Value {
    json!({ "@type": "formattedText", "text": "", "entities": [] })
}

fn document(file_name: &str, mime: &str, file: Value) -> Value {
    json!({ "@type": "messageDocument", "caption": text(), "document": {
        "@type": "document", "file_name": file_name, "mime_type": mime, "document": file
    }})
}

/// A file id, the name it is sent under, and the content that holds it.
type Kind = (i32, &'static str, fn(Value) -> Value);

#[test]
fn every_kind_you_send_shows_from_its_original() {
    let mut sent = Sent::new("kinds");
    let kinds: [Kind; 11] = [
        (1, "a.png", |f| document("a.png", "image/png", f)),
        (2, "a.jpg", |f| document("a.jpg", "image/jpeg", f)),
        (3, "a.webp", |f| document("a.webp", "image/webp", f)),
        (4, "a.heic", |f| document("a.heic", "image/heic", f)),
        (5, "a.gif", |f| {
            json!({ "@type": "messageAnimation", "caption": text(), "animation": {
                "@type": "animation", "duration": 1, "width": 1, "height": 1,
                "file_name": "a.gif", "mime_type": "image/gif", "animation": f
            }})
        }),
        (6, "a.zip", |f| document("a.zip", "application/zip", f)),
        (7, "photo.jpg", |f| {
            json!({ "@type": "messagePhoto", "caption": text(), "photo": {
                "@type": "photo", "sizes": [{
                    "@type": "photoSize", "type": "y", "width": 10, "height": 10,
                    "photo": f, "progressive_sizes": []
                }]
            }})
        }),
        (8, "a.mp4", |f| {
            json!({ "@type": "messageVideo", "caption": text(), "video": {
                "@type": "video", "duration": 1, "width": 1, "height": 1,
                "file_name": "a.mp4", "mime_type": "video/mp4", "video": f
            }})
        }),
        (9, "a.mp3", |f| {
            json!({ "@type": "messageAudio", "caption": text(), "audio": {
                "@type": "audio", "duration": 1, "file_name": "a.mp3",
                "mime_type": "audio/mpeg", "audio": f
            }})
        }),
        (10, "a.ogg", |f| {
            json!({ "@type": "messageVoiceNote", "caption": text(), "is_listened": true,
                "voice_note": { "@type": "voiceNote", "duration": 1, "waveform": "",
                    "mime_type": "audio/ogg", "voice": f }
            })
        }),
        (11, "note.mp4", |f| {
            json!({ "@type": "messageVideoNote", "is_viewed": true, "is_secret": false,
                "video_note": { "@type": "videoNote", "duration": 1, "length": 1,
                    "waveform": "", "video": f }
            })
        }),
    ];
    for (id, name, content) in kinds {
        let path = sent.write(name);
        let content = content(file(id, &path));
        sent.apply(message(i64::from(id) * 100, 11, true, user(ME), content));
        assert!(sent.shows(id), "{name} shows from its original");
    }
}

#[test]
fn a_path_no_message_file_names_is_not_shown() {
    let mut sent = Sent::new("unnamed");
    let path = sent.write("private.png");
    // TDLib names it, but no message carries the file.
    sent.apply(json!({ "@type": "updateFile", "file": file(21, &path) }));
    assert!(!sent.shows(21));
}

/// TDLib keeps one record per remote file, so your file reports your
/// original in every message that carries it, whoever sent that message.
#[test]
fn your_file_in_a_message_that_is_not_from_you_shows_from_its_original() {
    let channel = json!({ "@type": "messageSenderChat", "chat_id": -500 });
    for (name, chat, sender) in [
        ("discussion-copy", -600, channel),
        ("forwarded-back", 11, user(11)),
        ("bots-answer", 90, user(90)),
    ] {
        let mut sent = Sent::new(name);
        let path = sent.write("mine.png");
        // Your own message with it is not loaded.
        sent.apply(message(
            100,
            chat,
            false,
            sender,
            document("mine.png", "image/png", file(26, &path)),
        ));
        assert!(sent.shows(26), "{name}");
    }
}

#[test]
fn your_file_that_is_gone_loads_from_a_message_that_is_not_from_you() {
    let mut sent = Sent::new("gone-theirs");
    let gone = sent.dir.join("gone.png");
    sent.apply(message(
        100,
        11,
        false,
        user(11),
        document("gone.png", "image/png", file(27, &gone)),
    ));
    assert!(sent.session.should_download(FileId(27)));
}

#[test]
fn a_forward_of_yours_in_saved_messages_is_yours_though_not_outgoing() {
    let mut sent = Sent::new("saved");
    let path = sent.write("kept.png");
    sent.apply(message(
        100,
        ME,
        false,
        user(ME),
        document("kept.png", "image/png", file(22, &path)),
    ));
    assert!(sent.shows(22));
}

#[test]
fn your_post_shows_in_a_channel_you_run_or_no_longer_can_post_in() {
    for (chat, status) in [
        (-100, "chatMemberStatusCreator"),
        (-200, "chatMemberStatusMember"),
    ] {
        let mut sent = Sent::new(status);
        let supergroup = -chat;
        sent.apply(json!({ "@type": "updateSupergroup", "supergroup": {
            "@type": "supergroup", "id": supergroup, "is_channel": true,
            "status": { "@type": status }
        }}));
        sent.apply(json!({ "@type": "updateNewChat", "chat": {
            "@type": "chat", "id": chat, "title": "c",
            "type": { "@type": "chatTypeSupergroup", "supergroup_id": supergroup,
                      "is_channel": true }
        }}));
        let path = sent.write("post.png");
        sent.apply(message(
            100,
            chat,
            false,
            json!({ "@type": "messageSenderChat", "chat_id": chat }),
            document("post.png", "image/png", file(23, &path)),
        ));
        assert!(sent.shows(23), "{status}");
    }
}

#[test]
fn a_picture_you_put_into_your_edited_message_shows_from_its_original() {
    let mut sent = Sent::new("edited");
    let first = sent.write("first.png");
    sent.apply(message(
        100,
        11,
        true,
        user(ME),
        document("first.png", "image/png", file(24, &first)),
    ));
    let second = sent.write("second.png");
    sent.apply(
        json!({ "@type": "updateMessageContent", "chat_id": 11, "message_id": 100,
        "new_content": document("second.png", "image/png", file(25, &second)) }),
    );
    assert!(sent.shows(25));
}

#[test]
fn an_original_gone_before_the_message_loads_counts_as_not_downloaded() {
    let mut sent = Sent::new("gone");
    let missing = sent.dir.join("removed.png");
    sent.apply(message(
        100,
        11,
        true,
        user(ME),
        document("x.png", "image/png", file(31, &missing)),
    ));
    assert!(!sent.on_disk_for_quill(31));
    assert!(sent.session.should_download(FileId(31)));
}

#[test]
fn an_original_changed_since_it_was_seen_is_dropped_and_stays_dropped() {
    let mut sent = Sent::new("changed");
    let path = sent.write("changed.png");
    let update = message(
        100,
        11,
        true,
        user(ME),
        document("changed.png", "image/png", file(32, &path)),
    );
    sent.apply(update.clone());
    std::fs::write(&path, [1_u8; 3]).expect("other bytes");
    assert!(sent.session.drop_missing_original(FileId(32)));
    // TDLib repeats the path before it has checked it.
    sent.apply(update);
    assert!(!sent.on_disk_for_quill(32));
}

#[test]
fn an_original_deleted_later_is_dropped_when_it_is_next_used() {
    let mut sent = Sent::new("deleted");
    let path = sent.write("later.png");
    sent.apply(message(
        100,
        11,
        true,
        user(ME),
        document("later.png", "image/png", file(33, &path)),
    ));
    assert!(
        !sent.session.drop_missing_original(FileId(33)),
        "still there"
    );
    std::fs::remove_file(&path).expect("delete");
    assert!(sent.session.drop_missing_original(FileId(33)));
    assert!(sent.session.should_download(FileId(33)));
}

#[test]
fn tdlib_dropping_the_gone_copy_does_not_end_the_download_asked_for_it() {
    let mut sent = Sent::new("redownload");
    let gone = sent.dir.join("gone.png");
    sent.apply(message(
        100,
        11,
        true,
        user(ME),
        document("gone.png", "image/png", file(34, &gone)),
    ));
    sent.session.begin_user_download(FileId(34));
    // TDLib finds the copy gone, says so, then downloads.
    let update = |path: &str, active: bool, done: bool| {
        let mut file: Value =
            serde_json::from_str(&media_file_json(34, path, done)).expect("file JSON");
        file["local"]["is_downloading_active"] = json!(active);
        json!({ "@type": "updateFile", "file": file })
    };
    sent.apply(update("", false, false));
    assert!(sent.session.media.downloads.is_user(34), "still asked for");
    sent.apply(update("", true, false));
    let cached = sent.dir.join("tdlib_files");
    std::fs::create_dir_all(&cached).expect("media folder");
    std::fs::write(cached.join("gone.png"), [7_u8; 24]).expect("download");
    sent.apply(update(
        &cached.join("gone.png").to_string_lossy(),
        false,
        true,
    ));
    assert!(sent.shows(34));
    assert!(
        sent.session
            .media
            .downloads
            .recent(&sent.session.media.files)
            .any(|id| id == 34)
    );
}

#[test]
fn a_scheduled_message_shows_your_original_from_the_list_answer() {
    let mut sent = Sent::new("scheduled");
    let path = sent.write("later.png");
    let extra = sent.session.request(
        crate::state::RequestPurpose::GetChatScheduledMessages,
        Some(ChatId(11)),
    );
    let mut row = message(
        100,
        11,
        true,
        user(ME),
        document("later.png", "image/png", file(41, &path)),
    )["message"]
        .clone();
    row["scheduling_state"] =
        json!({ "@type": "messageSchedulingStateSendAtDate", "send_date": 1_900_000_000 });
    sent.apply(json!({ "@type": "messages", "@extra": extra.0.to_string(),
        "total_count": 1, "messages": [row] }));
    assert!(sent.shows(41));
}

/// In a group you post as the group (anonymous admin) or as a channel of
/// yours: neither is outgoing, neither is your user.
#[test]
fn a_post_as_the_group_or_as_your_channel_shows_your_original() {
    for (name, sender) in [("anonymous-admin", -700), ("send-as", -900)] {
        let mut sent = Sent::new(name);
        let path = sent.write("mine.png");
        sent.apply(message(
            100,
            -700,
            false,
            json!({ "@type": "messageSenderChat", "chat_id": sender }),
            document("mine.png", "image/png", file(42, &path)),
        ));
        assert!(sent.shows(42), "{name}");
    }
}

#[test]
fn a_message_that_arrives_before_your_user_id_is_known_shows_your_original() {
    let mut sent = Sent::new("early");
    sent.session.my_user_id = None;
    let path = sent.write("kept.png");
    sent.apply(message(
        100,
        ME,
        false,
        user(ME),
        document("kept.png", "image/png", file(43, &path)),
    ));
    assert!(sent.shows(43));
}

/// What the sandbox itself allows, whatever the file map says.
fn allowed(sent: &Sent, path: &Path) -> Option<PathBuf> {
    crate::local_path::invalidate_display_path(&path.to_string_lossy());
    sandboxed_display_path(&path.to_string_lossy(), &[sent.dir.join("tdlib_files")])
}

fn send_own(sent: &mut Sent, id: i32, path: &Path) {
    sent.apply(message(
        i64::from(id),
        11,
        true,
        user(ME),
        document("x.png", "image/png", file(id, path)),
    ));
}

#[test]
fn a_path_is_allowed_only_once_its_file_was_found() {
    let mut sent = Sent::new("not-found");
    let path = sent.dir.join("never.png");
    send_own(&mut sent, 51, &path);
    std::fs::write(&path, [7_u8; 24]).expect("something else appears");
    assert_eq!(allowed(&sent, &path), None);
}

#[test]
fn a_path_leaves_the_list_when_its_original_counts_as_gone() {
    let mut sent = Sent::new("leaves");
    let path = sent.write("x.png");
    send_own(&mut sent, 52, &path);
    assert!(allowed(&sent, &path).is_some());
    std::fs::remove_file(&path).expect("delete");
    assert!(sent.session.drop_missing_original(FileId(52)));
    std::fs::write(&path, [7_u8; 24]).expect("something else appears");
    assert_eq!(allowed(&sent, &path), None);
}

#[cfg(unix)]
#[test]
fn a_path_that_became_a_link_is_not_followed_to_another_file() {
    let mut sent = Sent::new("relinked");
    let path = sent.write("x.png");
    let other = sent.write("secret.txt");
    send_own(&mut sent, 53, &path);
    std::fs::remove_file(&path).expect("delete");
    std::os::unix::fs::symlink(&other, &path).expect("link");
    assert_eq!(allowed(&sent, &path), None);
}

#[cfg(unix)]
#[test]
fn a_file_of_yours_sent_through_a_link_shows() {
    let mut sent = Sent::new("linked");
    let target = sent.write("target.png");
    let link = sent.dir.join("link.png");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&target, &link).expect("link");
    send_own(&mut sent, 54, &link);
    assert!(sent.shows(54));
}

/// TDLib keeps one file per path and modification time: a picture changed in
/// place and sent again is a second file under the same path.
#[test]
fn an_older_message_leaves_a_newer_ones_picture_at_the_same_path() {
    let mut sent = Sent::new("same-path");
    let path = sent.write("shot.png");
    send_own(&mut sent, 61, &path);
    std::fs::write(&path, [9_u8; 30]).expect("changed in place");
    send_own(&mut sent, 62, &path);
    // The first is looked at again while TDLib still names the path.
    send_own(&mut sent, 61, &path);
    assert!(!sent.on_disk_for_quill(61), "the old picture is gone");
    assert!(sent.shows(62), "the new one still shows");
}

/// The record of which files to look at on disk stays as small as the file
/// map, and an original still shows after its file was let go.
#[test]
fn the_record_of_message_files_stays_bounded() {
    let mut sent = Sent::new("bounded");
    let path = sent.write("kept.png");
    send_own(&mut sent, 71, &path);
    let gone = sent.dir.join("gone.png");
    send_own(&mut sent, 72, &gone);
    let many = i32::try_from(crate::state::FILES_MAX + 2_000).expect("fits");
    let cached = sent.dir.join("tdlib_files/thumb");
    for id in 1_000..1_000 + many {
        let raw = file(id, &cached);
        sent.apply(json!({ "@type": "updateFile", "file": raw.clone() }));
        send_own(&mut sent, id, &cached);
    }
    assert!(sent.session.media.originals.len() <= crate::state::FILES_MAX + 2);
    // Let go by the map, then named again with no message: still yours.
    sent.session.media.files.remove(&71);
    sent.session.media.files.remove(&72);
    sent.apply(json!({ "@type": "updateFile", "file": file(71, &path) }));
    sent.apply(json!({ "@type": "updateFile", "file": file(72, &gone) }));
    assert!(sent.shows(71));
    assert!(sent.session.should_download(FileId(72)), "still known gone");
}

#[cfg(unix)]
#[test]
fn a_cache_folder_made_later_behind_a_link_still_holds_downloads() {
    let mut sent = Sent::new("later-folder");
    let real = sent.dir.join("real");
    let link = sent.dir.join("data-link");
    std::fs::create_dir_all(&real).expect("data folder");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&real, &link).expect("link");
    // A new account: TDLib makes its sticker folder after the client starts.
    sent.session.set_media_folders(vec![link.join("stickers")]);
    std::fs::create_dir_all(real.join("stickers")).expect("made by TDLib");
    let download = real.join("stickers/a.webp").canonicalize();
    assert!(download.is_err());
    std::fs::write(real.join("stickers/a.webp"), [7_u8; 24]).expect("download");
    let download = real
        .join("stickers/a.webp")
        .canonicalize()
        .expect("TDLib names it resolved");
    send_own(&mut sent, 81, &download);
    std::fs::remove_file(&download).expect("cache cleared");
    assert!(
        !sent.session.drop_missing_original(FileId(81)),
        "a cached file is TDLib's to look after"
    );
}
