//! The send box's "HD" is chosen once: a send stores it for every later
//! send (tdesktop `SendFilesBox::saveSendWaySettings`), issue #1757.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::app::QuillApp;
use super::appearance::own_appearance_prefs;
use super::composer_sends::SendOnce;
use super::send_card::Quality;
use super::task_rig_tests::*;
use gpui_kit::TestAppContext;
use quill::ids::ChatId;
use serde_json::json;
use std::path::PathBuf;

/// A 3000 x 200 picture: "HD" is on offer for it.
fn large(dir: &std::path::Path) -> PathBuf {
    picture(dir, "large.jpg", 3000, 200)
}

fn picture(dir: &std::path::Path, name: &str, width: u32, height: u32) -> PathBuf {
    let path = dir.join(name);
    image::RgbImage::from_pixel(width, height, image::Rgb([9, 9, 9]))
        .save(&path)
        .expect("a picture");
    path
}

/// The live rig with a group and a channel that take photos.
fn rig(cx: &mut TestAppContext) -> (Live, PathBuf) {
    let mut rig = Live::new(cx);
    rig.take(json!({"@type": "updateChatPermissions", "chat_id": GROUP.0,
        "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true,
            "can_send_photos": true, "can_send_videos": true, "can_send_documents": true,
            "can_send_other_messages": true}}));
    let dir = quill::scratch::unique_dir("quill-hd-choice");
    std::fs::create_dir_all(&dir).expect("a temp dir");
    (rig, dir)
}

/// The tray of the open chat holds `files`, their headers read.
fn attach(rig: &mut Live, files: &[PathBuf]) {
    rig.app
        .update(&mut rig.vcx, |app, cx| app.attach_dropped_files(files, cx));
    frames(&mut rig.vcx);
}

fn shown(rig: &mut Live) -> Option<Quality> {
    rig.app.read_with(&rig.vcx, |app, _| {
        app.send_card_quality().map(|(current, _)| current)
    })
}

fn pick(rig: &mut Live, quality: Quality) {
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.set_send_card_quality(quality, cx)
    });
    frames(&mut rig.vcx);
}

fn send(rig: &mut Live) {
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.submit_composer(String::new(), SendOnce::default(), window, cx)
    });
    frames(&mut rig.vcx);
    let left = rig.app.read_with(&rig.vcx, |app: &QuillApp, _| {
        app.pending_attachments().len()
    });
    assert_eq!(left, 0, "the send went and took the tray");
}

fn open_with_large(rig: &mut Live, chat: ChatId, dir: &std::path::Path) {
    rig.open(chat);
    attach(rig, &[large(dir)]);
}

#[gpui_kit::test]
fn hd_chosen_for_one_send_is_chosen_for_the_next_chat(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("hd-next-chat");
    let (mut rig, dir) = rig(cx);
    open_with_large(&mut rig, GROUP, &dir);
    assert_eq!(shown(&mut rig), Some(Quality::Compressed));
    pick(&mut rig, Quality::Hd);
    send(&mut rig);

    open_with_large(&mut rig, CHANNEL, &dir);
    assert_eq!(shown(&mut rig), Some(Quality::Hd), "chosen once");
    assert!(
        rig.app
            .read_with(&rig.vcx, |app, _| app.composer_media_options().hd_photos),
        "what is shown is what is sent"
    );
}

fn stored() -> bool {
    quill::settings::flush_deferred_writes();
    quill::settings::load_chat_prefs(&QuillApp::appearance_paths()).send_large_photos
}

/// Store `hd` as an earlier send would have.
fn set_stored(rig: &mut Live, hd: bool) {
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.set_chat_prefs(cx, |prefs| prefs.send_large_photos = hd)
    });
}

/// The longer side of the file the newest photo message was sent with.
fn sent_long_side(rig: &mut Live) -> u32 {
    let sent = rig.sent("sendMessage").pop().expect("a photo went out");
    let path = sent["input_message_content"]["photo"]["photo"]["path"]
        .as_str()
        .expect("a local file")
        .to_string();
    let (width, height) = image::image_dimensions(path).expect("a picture");
    width.max(height)
}

#[gpui_kit::test]
fn only_a_send_stores_the_choice(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("hd-cancel");
    let (mut rig, dir) = rig(cx);
    open_with_large(&mut rig, GROUP, &dir);
    pick(&mut rig, Quality::Hd);
    assert!(!stored(), "picking stores nothing");
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.cancel_send_box(window, cx)
    });
    frames(&mut rig.vcx);
    assert!(!stored(), "cancelling stores nothing");
    attach(&mut rig, &[large(&dir)]);
    assert_eq!(shown(&mut rig), Some(Quality::Compressed));
}

#[gpui_kit::test]
fn a_send_with_compressed_turns_hd_off_again(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("hd-off-again");
    let (mut rig, dir) = rig(cx);
    set_stored(&mut rig, true);
    open_with_large(&mut rig, GROUP, &dir);
    assert_eq!(shown(&mut rig), Some(Quality::Hd));
    pick(&mut rig, Quality::Compressed);
    send(&mut rig);
    assert!(!stored());
    open_with_large(&mut rig, CHANNEL, &dir);
    assert_eq!(shown(&mut rig), Some(Quality::Compressed));
}

#[gpui_kit::test]
fn a_tray_without_hd_on_offer_or_sent_as_files_keeps_the_choice(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("hd-not-offered");
    let (mut rig, dir) = rig(cx);
    set_stored(&mut rig, true);
    rig.open(GROUP);

    attach(&mut rig, &[picture(&dir, "small.jpg", 640, 480)]);
    assert_eq!(shown(&mut rig), Some(Quality::Compressed));
    send(&mut rig);
    assert!(stored(), "a small photo");

    let notes = dir.join("notes.txt");
    std::fs::write(&notes, b"notes").expect("a file");
    attach(&mut rig, &[notes]);
    send(&mut rig);
    assert!(stored(), "a plain file");

    attach(&mut rig, &[large(&dir)]);
    pick(&mut rig, Quality::File);
    send(&mut rig);
    assert!(stored(), "sent as a file");

    // The same from "off": a send as a file does not turn it on.
    set_stored(&mut rig, false);
    attach(&mut rig, &[large(&dir)]);
    pick(&mut rig, Quality::Hd);
    pick(&mut rig, Quality::File);
    send(&mut rig);
    assert!(!stored(), "sent as a file after HD was picked");
}

#[gpui_kit::test]
fn the_choice_holds_for_a_second_account_and_after_a_restart(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("hd-account-restart");
    let (mut rig, dir) = rig(cx);
    open_with_large(&mut rig, GROUP, &dir);
    pick(&mut rig, Quality::Hd);
    send(&mut rig);

    rig.app.update(&mut rig.vcx, |app, _| {
        app.live.as_mut().expect("live").driver.session.account =
            quill::ids::AccountKey::new("account-1").expect("a key");
    });
    open_with_large(&mut rig, GROUP, &dir);
    assert_eq!(shown(&mut rig), Some(Quality::Hd), "another account");

    assert!(stored(), "written to disk");
    // A new app reads it, as after a restart.
    let (again, vcx) = window_with(cx, "ready-chats");
    assert!(again.read_with(&vcx, |app, _| app.chat_prefs.send_large_photos));
}

#[gpui_kit::test]
fn settings_written_before_the_choice_load_with_hd_off(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("hd-old-file");
    let paths = QuillApp::appearance_paths();
    std::fs::create_dir_all(&paths.root).expect("the folder");
    std::fs::write(
        paths.root.join("chat_prefs.json"),
        br#"{"spellcheck_enabled":false}"#,
    )
    .expect("an old file");
    let (app, vcx) = window_with(cx, "ready-chats");
    app.read_with(&vcx, |app, _| {
        assert!(!app.chat_prefs.spellcheck_enabled, "the file was read");
        assert!(!app.chat_prefs.send_large_photos);
    });
}

#[gpui_kit::test]
fn a_stored_choice_does_not_count_as_something_chosen(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("hd-empty-tray");
    let (mut rig, dir) = rig(cx);
    set_stored(&mut rig, true);
    rig.open(GROUP);
    rig.app.update(&mut rig.vcx, |app, _| {
        assert_eq!(*app.pending_send(), Default::default());
    });
    // A tray that emptied again leaves nothing behind either.
    attach(&mut rig, &[large(&dir)]);
    pick(&mut rig, Quality::Compressed);
    rig.app
        .update(&mut rig.vcx, |app, cx| app.remove_attachment(0, cx));
    rig.app.update(&mut rig.vcx, |app, _| {
        assert_eq!(*app.pending_send(), Default::default());
    });
}

/// A Send pressed while the photo editor still renders goes with what the
/// box showed, and stores it, though another send changed the stored
/// choice meanwhile and the edited file's size is not read yet.
#[gpui_kit::test]
fn a_held_send_keeps_and_stores_its_choice(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("hd-held");
    let (mut rig, dir) = rig(cx);
    let photo = picture(&dir, "edit.png", 3000, 200);
    let photo = std::fs::canonicalize(photo).expect("there");
    rig.open(GROUP);
    attach(&mut rig, std::slice::from_ref(&photo));
    pick(&mut rig, Quality::Hd);
    rig.app
        .update(&mut rig.vcx, |app, cx| app.open_photo_editor_on(&photo, cx));
    frames(&mut rig.vcx);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        assert!(app.viewer.photo_editor.is_some(), "the editor is up");
        app.photo_editor_mut(super::photo_editor::PhotoEditor::rotate, cx);
        app.save_photo_editor(window, cx);
        app.submit_composer(String::new(), SendOnce::default(), window, cx);
        assert_eq!(app.pending_attachments().len(), 1, "held");
        app.set_chat_prefs(cx, |prefs| prefs.send_large_photos = false);
        assert!(app.composer_media_options().hd_photos);
    });
    frames(&mut rig.vcx);
    assert_eq!(rig.sent("sendMessage").len(), 1, "it went");
    assert!(stored());
}

/// The file really prepared: 2560 px with HD stored, 1280 px without.
#[gpui_kit::test]
fn the_photo_is_prepared_at_the_stored_size(cx: &mut TestAppContext) {
    if !quill::media_tools::is_installed("ffmpeg") || !quill::media_tools::is_installed("ffprobe") {
        // Nothing scales a photo here.
        return;
    }
    let _prefs = own_appearance_prefs("hd-size");
    let (mut rig, dir) = rig(cx);
    open_with_large(&mut rig, GROUP, &dir);
    send(&mut rig);
    assert_eq!(sent_long_side(&mut rig), 1280);
    open_with_large(&mut rig, GROUP, &dir);
    pick(&mut rig, Quality::Hd);
    send(&mut rig);
    assert_eq!(sent_long_side(&mut rig), 2560);
    open_with_large(&mut rig, CHANNEL, &dir);
    send(&mut rig);
    assert_eq!(sent_long_side(&mut rig), 2560, "untouched, and stored");
}
