//! Replacing the picture of a message being edited (issue 1689): pasted,
//! dropped or picked pictures go as photos, Save is never ignored, and
//! nothing done while a save runs is lost. Through the real window over a
//! live driver whose `tdjson` only records.

use super::edit_format_tests::{ALICE, Chat, formatted};
use gpui_kit::{ClipboardItem, Image, ImageFormat};
use quill::composer::ReplacementProbe;
use quill::ids::{AccountKey, ChatId};
use serde_json::{Value, json};
use std::path::PathBuf;

const MESSAGE: i64 = 1_048_576;
const OTHER: i64 = ALICE + 1;

fn photo(caption: &str, spoiler: bool) -> Value {
    json!({"@type": "messagePhoto", "has_spoiler": spoiler,
        "caption": formatted(caption, &[]),
        "photo": {"@type": "photo", "sizes": [{"@type": "photoSize", "type": "x",
            "width": 40, "height": 30,
            "photo": {"@type": "file", "id": 901, "size": 100,
                "local": {"@type": "localFile", "path": "", "is_downloading_completed": false},
                "remote": {"@type": "remoteFile", "id": "r", "unique_id": "u"}}}]}})
}

fn picture_bytes(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30]))
        .write_to(&mut bytes, format)
        .expect("encode a test picture");
    bytes.into_inner()
}

fn file_named(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = quill::scratch::unique_dir("quill-edit-picture");
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("write a fixture");
    path
}

fn png(name: &str) -> PathBuf {
    file_named(name, &picture_bytes(40, 30, image::ImageFormat::Png))
}

/// Put a picture on the clipboard and paste it into the composer.
fn paste(chat: &mut Chat, format: ImageFormat, bytes: Vec<u8>) {
    let image = Image::from_bytes(format, bytes);
    chat.0
        .vcx
        .write_to_clipboard(ClipboardItem::new_image(&image));
    chat.keys("secondary-v");
}

fn paste_png(chat: &mut Chat, width: u32) {
    let bytes = picture_bytes(width, 30, image::ImageFormat::Png);
    paste(chat, ImageFormat::Png, bytes);
}

/// The staged replacement's file the send would take.
fn staged(chat: &mut Chat) -> Option<PathBuf> {
    chat.0.app.read_with(&chat.0.vcx, |app, _| {
        let replacement = app
            .chat_ui
            .pending_edit()?
            .media_edit
            .replacement
            .as_ref()?;
        Some(match &replacement.probe {
            ReplacementProbe::Picture(path) => path.clone(),
            _ => replacement.path.clone(),
        })
    })
}

fn staged_width(chat: &mut Chat) -> Option<u32> {
    let path = staged(chat)?;
    image::image_dimensions(path).ok().map(|(width, _)| width)
}

fn editing(chat: &mut Chat) -> bool {
    chat.0
        .app
        .read_with(&chat.0.vcx, |app, _| app.chat_ui.is_editing())
}

fn note(chat: &mut Chat) -> String {
    chat.0.app.read_with(&chat.0.vcx, |app, _| {
        app.connection.note().text().to_string()
    })
}

/// Every edit request sent so far.
#[derive(Default)]
struct Edits(Vec<Value>);

impl Edits {
    fn read(&mut self, chat: &mut Chat) -> &[Value] {
        // `sent` returns everything since the start.
        self.0 = chat.0.sent();
        self.0.retain(|request| {
            request["@type"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("editMessage"))
        });
        &self.0
    }
}

fn sent_path(request: &Value) -> PathBuf {
    fn find(value: &Value) -> Option<&str> {
        let map = value.as_object()?;
        map.get("path")
            .and_then(Value::as_str)
            .or_else(|| map.values().find_map(find))
    }
    let path = find(&request["input_message_content"]);
    PathBuf::from(path.expect("a file in the request"))
}

/// The size an ordinary send of `picture` has on this machine: scaled down
/// where `ffmpeg` is there to do it, as picked where it is not.
fn sent_size(picture: &std::path::Path) -> (u32, u32) {
    let sent = quill::composer::photo_for_send(picture, false);
    image::image_dimensions(sent).expect("a picture")
}

fn answer_error(chat: &mut Chat, request: &Value, message: &str) {
    chat.0
        .take(json!({"@type": "error", "code": 400, "message": message,
        "@extra": request["@extra"].clone()}));
}

fn answer_ok(chat: &mut Chat, request: &Value) {
    answer_with(chat, request, photo("", false));
}

fn answer_with(chat: &mut Chat, request: &Value, content: Value) {
    let mut message = chat.message_json(MESSAGE, content);
    if let Some(map) = message.as_object_mut() {
        map.insert("@extra".into(), request["@extra"].clone());
    }
    chat.0.take(message);
}

fn editing_photo(cx: &mut gpui_kit::TestAppContext, caption: &str) -> Chat {
    let mut chat = Chat::with(cx, photo(caption, false));
    chat.edit();
    chat
}

/// The video of the report: a photo without a caption, a pasted PNG, Save.
#[gpui_kit::test]
fn save_with_a_pasted_png_and_no_caption_sends_one_media_edit(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1, "one edit goes out");
    assert_eq!(sent[0]["@type"], "editMessageMedia");
    assert_eq!(
        sent[0]["input_message_content"]["@type"],
        "inputMessagePhoto"
    );
}

#[gpui_kit::test]
fn the_save_button_saves_without_a_caption(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.act(|app, window, cx| {
        app.submit_from_send_button(crate::ui::composer_sends::SendOnce::default(), window, cx)
    });
    assert_eq!(edits.read(&mut chat).len(), 1);
}

#[gpui_kit::test]
fn a_pasted_bmp_goes_as_a_photo_made_into_a_jpeg(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let bytes = picture_bytes(40, 30, image::ImageFormat::Bmp);
    paste(&mut chat, ImageFormat::Bmp, bytes);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["input_message_content"]["@type"],
        "inputMessagePhoto"
    );
    let path = sent_path(&sent[0]);
    let format = image::ImageReader::open(&path)
        .and_then(|reader| reader.with_guessed_format())
        .expect("the file is there")
        .format();
    assert_eq!(format, Some(image::ImageFormat::Jpeg));
}

#[gpui_kit::test]
fn an_album_item_takes_a_bmp(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::in_album(cx, photo("", false));
    chat.edit();
    let mut edits = Edits::default();
    let bytes = picture_bytes(40, 30, image::ImageFormat::Bmp);
    paste(&mut chat, ImageFormat::Bmp, bytes);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1, "{}", note(&mut chat));
    assert_eq!(
        sent[0]["input_message_content"]["@type"],
        "inputMessagePhoto"
    );
}

#[gpui_kit::test]
fn a_large_picture_is_scaled_as_an_ordinary_send_scales_it(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let picked = file_named(
        "large.png",
        &picture_bytes(2000, 1000, image::ImageFormat::Png),
    );
    let original = picked.clone();
    chat.act(move |app, _, cx| app.set_edit_replacement(&picked, cx));
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    let size = image::image_dimensions(sent_path(&sent[0])).expect("a picture");
    assert_eq!(size, sent_size(&original));
}

#[gpui_kit::test]
fn an_extreme_proportion_goes_as_a_file_and_is_refused_in_an_album(
    cx: &mut gpui_kit::TestAppContext,
) {
    let narrow = || {
        file_named(
            "narrow.png",
            &picture_bytes(210, 10, image::ImageFormat::Png),
        )
    };
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let picked = narrow();
    chat.act(move |app, _, cx| app.set_edit_replacement(&picked, cx));
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["input_message_content"]["@type"],
        "inputMessageDocument"
    );

    let mut chat = Chat::in_album(cx, photo("", false));
    chat.edit();
    let picked = narrow();
    chat.act(move |app, _, cx| app.set_edit_replacement(&picked, cx));
    assert_eq!(staged(&mut chat), None);
    assert_eq!(note(&mut chat), quill::composer::EDIT_MEDIA_ALBUM_ERROR);
}

#[gpui_kit::test]
fn send_as_a_document_sends_the_original_file(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let bytes = picture_bytes(40, 30, image::ImageFormat::Bmp);
    paste(&mut chat, ImageFormat::Bmp, bytes);
    chat.act(|app, _, cx| app.toggle_edit_replace_as_file(cx));
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["input_message_content"]["@type"],
        "inputMessageDocument"
    );
    assert!(sent_path(&sent[0]).extension().is_some_and(|e| e == "bmp"));
}

#[gpui_kit::test]
fn a_picture_that_cannot_be_read_keeps_the_original(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "cap");
    let mut edits = Edits::default();
    let broken = file_named("broken.png", b"not a picture");
    chat.act(move |app, _, cx| app.set_edit_replacement(&broken, cx));
    assert_eq!(staged(&mut chat), None);
    assert_eq!(note(&mut chat), quill::composer::EDIT_MEDIA_INVALID_FILE);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["@type"], "editMessageCaption", "the media stays");
}

#[gpui_kit::test]
fn three_pastes_show_and_send_the_last(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    for width in [40, 50, 60] {
        paste_png(&mut chat, width);
    }
    assert_eq!(staged_width(&mut chat), Some(60));
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        image::image_dimensions(sent_path(&sent[0])).ok(),
        Some((60, 30))
    );
}

#[gpui_kit::test]
fn save_waits_for_the_picture_being_read(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let (first, second) = (png("first.png"), png("second.png"));
    let wanted = second.clone();
    chat.act(move |app, window, cx| {
        app.set_edit_replacement(&first, cx);
        app.set_edit_replacement(&second, cx);
        app.submit_edit(window, cx);
    });
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1, "sent once, when the picture was read");
    assert_eq!(
        sent_path(&sent[0]).file_name(),
        wanted.file_name(),
        "the later picture"
    );
}

/// Save pressed for one picture never sends the next one.
#[gpui_kit::test]
fn a_picture_pasted_while_save_waits_is_not_sent(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let (first, second) = (png("first.png"), png("second.png"));
    let wanted = second.clone();
    chat.act(move |app, window, cx| {
        app.set_edit_replacement(&first, cx);
        app.submit_edit(window, cx);
        assert!(app.chat_ui.save_waits_for().is_some());
        app.set_edit_replacement(&second, cx);
    });
    assert_eq!(edits.read(&mut chat).len(), 0, "nothing was sent");
    assert!(editing(&mut chat));
    chat.act(|app, _, _| assert!(app.chat_ui.save_waits_for().is_none()));
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent_path(&sent[0]).file_name(), wanted.file_name());
}

/// A Save waiting for a picture that turns out unreadable is off.
#[gpui_kit::test]
fn a_save_waiting_for_an_unreadable_picture_sends_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "cap");
    let mut edits = Edits::default();
    let broken = file_named("broken.png", b"not a picture");
    chat.act(move |app, window, cx| {
        app.set_edit_replacement(&broken, cx);
        app.submit_edit(window, cx);
    });
    assert_eq!(edits.read(&mut chat).len(), 0);
    assert!(editing(&mut chat));
    assert_eq!(note(&mut chat), quill::composer::EDIT_MEDIA_INVALID_FILE);
}

/// An earlier picture's slow read answers after a later one was staged.
#[gpui_kit::test]
fn a_late_read_of_an_earlier_picture_changes_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let (first, second) = (png("first.png"), png("second.png"));
    let (early, late) = (first.clone(), second.clone());
    chat.act(move |app, _, cx| {
        app.set_edit_replacement(&early, cx);
        let token = match app
            .chat_ui
            .pending_edit()
            .and_then(|e| e.media_edit.replacement.as_ref())
            .map(|r| &r.probe)
        {
            Some(ReplacementProbe::Probing { job }) => job.token().clone(),
            _ => panic!("the first picture is being read"),
        };
        app.set_edit_replacement(&late, cx);
        app.finish_edit_replacement_read(
            &early,
            &token,
            crate::ui::composer::edit_picture::Read::Unreadable,
            cx,
        );
    });
    let canonical = |path: Option<PathBuf>| path.and_then(|p| std::fs::canonicalize(p).ok());
    assert_eq!(canonical(staged(&mut chat)), canonical(Some(second)));
}

#[gpui_kit::test]
fn removing_the_replacement_brings_the_original_back(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.act(|app, _, cx| app.clear_edit_replacement(cx));
    assert_eq!(staged(&mut chat), None);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["@type"], "editMessageCaption", "the media stays");
}

#[gpui_kit::test]
fn the_spoiler_choice_is_kept_from_the_message_and_between_pictures(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut chat = Chat::with(cx, photo("", true));
    chat.edit();
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    paste_png(&mut chat, 50);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent[0]["input_message_content"]["has_spoiler"], true);

    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.act(|app, _, cx| app.toggle_edit_replace_spoiler(cx));
    paste_png(&mut chat, 50);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent[0]["input_message_content"]["has_spoiler"], true);
}

/// A slow upload: the edit stays, a second Enter sends nothing more, and
/// the answer closes it.
#[gpui_kit::test]
fn a_slow_answer_is_waited_for(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.keys("enter");
    chat.keys("enter");
    chat.keys("escape");
    assert!(editing(&mut chat));
    assert_eq!(
        note(&mut chat),
        quill::lang::tr(quill::lang::keys::Q_CHAT_SAVING_EDIT)
    );
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    answer_ok(&mut chat, &sent[0]);
    assert!(!editing(&mut chat));
}

#[gpui_kit::test]
fn a_failed_save_says_so_and_keeps_the_caption_and_the_picture(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.keys("h i enter");
    let sent = edits.read(&mut chat).to_vec();
    answer_error(&mut chat, &sent[0], "MEDIA_PREV_INVALID");
    assert!(editing(&mut chat));
    assert_eq!(chat.field().trim(), "hi");
    assert_eq!(staged_width(&mut chat), Some(40));
    let said = quill::lang::tr(quill::lang::keys::Q_CHAT_COULD_NOT_EDIT_MESSAGE);
    assert!(note(&mut chat).starts_with(said), "{}", note(&mut chat));
    chat.keys("enter");
    assert_eq!(edits.read(&mut chat).len(), 2, "Save tries again");
}

#[gpui_kit::test]
fn not_modified_counts_as_saved(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    answer_error(&mut chat, &sent[0], "MESSAGE_NOT_MODIFIED");
    assert!(!editing(&mut chat));
}

/// Paste and type while the save runs: nothing of it is dropped when the
/// first picture is saved.
#[gpui_kit::test]
fn what_is_done_during_a_save_is_not_lost(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.keys("enter");
    paste_png(&mut chat, 50);
    chat.keys("x enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    answer_ok(&mut chat, &sent[0]);
    assert!(editing(&mut chat), "there is something left to save");
    assert_eq!(chat.field().trim(), "x");
    assert_eq!(staged_width(&mut chat), Some(50));
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 2);
    answer_ok(&mut chat, &sent[1]);
    assert!(!editing(&mut chat));
}

/// The picture is already uploading: removing it cannot call it back.
#[gpui_kit::test]
fn the_picture_being_saved_cannot_be_removed(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    paste_png(&mut chat, 40);
    chat.keys("enter");
    chat.act(|app, _, cx| app.clear_edit_replacement(cx));
    assert_eq!(staged_width(&mut chat), Some(40));
    assert_eq!(
        note(&mut chat),
        quill::lang::tr(quill::lang::keys::Q_CHAT_SAVING_EDIT)
    );
}

/// X during the upload closes the bar, the save goes on, and the same
/// message can't be given a second upload that would cancel the first.
#[gpui_kit::test]
fn closing_the_bar_leaves_the_save_running(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.keys("enter");
    chat.act(|app, window, cx| app.clear_edit(window, cx));
    assert!(!editing(&mut chat));
    assert_eq!(
        note(&mut chat),
        quill::lang::tr(quill::lang::keys::Q_CHAT_SAVING_EDIT)
    );
    chat.edit();
    assert!(!editing(&mut chat), "one upload at a time for a message");
    let sent = edits.read(&mut chat).to_vec();
    answer_error(&mut chat, &sent[0], "MEDIA_PREV_INVALID");
    chat.edit();
    assert!(editing(&mut chat));
}

/// Another chat on screen when the save fails: it is still said.
#[gpui_kit::test]
fn a_failure_after_leaving_the_chat_is_said(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    chat.0.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": OTHER,
            "title": "Bob", "unread_count": 0,
            "type": {"@type": "chatTypePrivate", "user_id": OTHER},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "98", "is_pinned": false}]}}),
    );
    chat.act(|app, window, cx| app.select_listed_chat(ChatId(OTHER), window, cx));
    assert!(!editing(&mut chat));
    answer_error(&mut chat, &sent[0], "MEDIA_PREV_INVALID");
    let said = quill::lang::tr(quill::lang::keys::Q_CHAT_COULD_NOT_EDIT_MESSAGE);
    assert!(note(&mut chat).starts_with(said), "{}", note(&mut chat));
}

/// The same in a chat's own window: the edit there is that window's.
#[gpui_kit::test]
fn a_chat_window_saves_a_pasted_picture(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, photo("", false));
    let mut edits = Edits::default();
    let main = chat.0.vcx.update(|window, _| window.window_handle());
    chat.act(|app, window, cx| app.open_chat_in_new_window(ChatId(ALICE), window, cx));
    let own = chat
        .0
        .vcx
        .windows()
        .into_iter()
        .find(|window| window.window_id() != main.window_id())
        .expect("the chat window");
    let app = chat.0.app.clone();
    let mut vcx = gpui_kit::VisualTestContext::from_window(own, &chat.0.vcx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, window, cx| {
                let edit = app
                    .session()
                    .and_then(|s| s.last_editable_message(ChatId(ALICE)))
                    .expect("an own message to edit");
                app.begin_edit(edit, window, cx);
                cx.notify();
            });
        });
    });
    vcx.run_until_parked();
    let bytes = picture_bytes(40, 30, image::ImageFormat::Png);
    vcx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
        ImageFormat::Png,
        bytes,
    )));
    vcx.simulate_keystrokes("secondary-v");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["@type"], "editMessageMedia");
    answer_ok(&mut chat, &sent[0]);
    vcx.run_until_parked();
    let still_editing = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, _, _| app.chat_ui.is_editing())
        })
    });
    assert_eq!(still_editing, Some(false), "the window's edit is over");
}

fn staged_replacement<R>(
    chat: &mut Chat,
    read: impl FnOnce(&quill::composer::EditMediaReplacement) -> R,
) -> Option<R> {
    chat.0.app.read_with(&chat.0.vcx, |app, _| {
        app.chat_ui
            .pending_edit()?
            .media_edit
            .replacement
            .as_ref()
            .map(read)
    })
}

fn said_failed(chat: &mut Chat) -> bool {
    let said = quill::lang::tr(quill::lang::keys::Q_CHAT_COULD_NOT_EDIT_MESSAGE);
    note(chat).starts_with(said)
}

fn add_other_chat(chat: &mut Chat) {
    chat.0.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": OTHER,
        "title": "Bob", "unread_count": 0,
        "type": {"@type": "chatTypePrivate", "user_id": OTHER},
        "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
            "order": "98", "is_pinned": false}]}}),
    );
}

/// A chat window for `ALICE` with the message open for editing.
fn window_editing(chat: &mut Chat) -> gpui_kit::VisualTestContext {
    let main = chat.0.vcx.update(|window, _| window.window_handle());
    chat.act(|app, window, cx| app.open_chat_in_new_window(ChatId(ALICE), window, cx));
    let own = chat
        .0
        .vcx
        .windows()
        .into_iter()
        .find(|window| window.window_id() != main.window_id())
        .expect("the chat window");
    let app = chat.0.app.clone();
    let mut vcx = gpui_kit::VisualTestContext::from_window(own, &chat.0.vcx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, window, cx| {
                let edit = app
                    .session()
                    .and_then(|s| s.last_editable_message(ChatId(ALICE)))
                    .expect("an own message to edit");
                app.begin_edit(edit, window, cx);
                cx.notify();
            });
        });
    });
    vcx.run_until_parked();
    vcx
}

/// Paste A, Save, drop a broken picture during the upload, paste B, Save.
#[gpui_kit::test]
fn a_refused_file_during_an_upload_brings_back_the_sent_one(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.keys("enter");
    let broken = file_named("broken.png", b"not a picture");
    chat.act(move |app, _, cx| app.attach_dropped_files(std::slice::from_ref(&broken), cx));
    assert_eq!(staged_width(&mut chat), Some(40), "the file on its way");
    chat.act(|app, _, _| assert!(app.chat_ui.edit_sending().is_some()));
    paste_png(&mut chat, 50);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1, "no second upload");
    answer_ok(&mut chat, &sent[0]);
    chat.act(|app, _, _| assert!(app.chat_ui.edit_sending().is_none()));
    assert!(editing(&mut chat));
    assert_eq!(staged_width(&mut chat), Some(50), "still to be saved");
}

/// The same message open in both windows: save in one, then in the other.
#[gpui_kit::test]
fn a_second_window_cannot_start_a_second_upload(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, photo("", false));
    let mut edits = Edits::default();
    let mut vcx = window_editing(&mut chat);
    chat.0.vcx.update(|window, _| window.activate_window());
    chat.act(|app, window, cx| app.select_listed_chat(ChatId(ALICE), window, cx));
    chat.edit();
    chat.act(|app, window, cx| {
        app.composer
            .update(cx, |input, cx| input.set_value("x", window, cx));
    });
    assert!(editing(&mut chat), "the main window edits it too");
    let app = chat.0.app.clone();
    let picked = png("window.png");
    vcx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, _, cx| {
                app.set_edit_replacement(&picked, cx)
            });
        });
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, window, cx| app.submit_edit(window, cx));
        });
    });
    vcx.run_until_parked();
    assert_eq!(edits.read(&mut chat).len(), 1);
    chat.0.vcx.update(|window, _| window.activate_window());
    chat.act(|app, window, cx| app.submit_edit(window, cx));
    assert_eq!(edits.read(&mut chat).len(), 1, "nothing more goes out");
    assert!(editing(&mut chat));
    assert_eq!(chat.field().trim(), "x");
    assert_eq!(
        note(&mut chat),
        quill::lang::tr(quill::lang::keys::Q_CHAT_SAVING_EDIT)
    );
}

/// Paste a large picture, Save, open another chat at once.
#[gpui_kit::test]
fn a_waiting_save_finishes_after_leaving_the_chat(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "cap");
    let mut edits = Edits::default();
    add_other_chat(&mut chat);
    let large = file_named(
        "large.png",
        &picture_bytes(2000, 1000, image::ImageFormat::Png),
    );
    let original = large.clone();
    chat.act(move |app, window, cx| {
        app.set_edit_replacement(&large, cx);
        app.submit_edit(window, cx);
        assert!(app.chat_ui.save_waits_for().is_some());
        app.select_listed_chat(ChatId(OTHER), window, cx);
    });
    assert!(!editing(&mut chat));
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["chat_id"], ALICE);
    assert_eq!(sent[0]["input_message_content"]["caption"]["text"], "cap");
    assert_eq!(
        image::image_dimensions(sent_path(&sent[0])).ok(),
        Some(sent_size(&original))
    );
    answer_error(&mut chat, &sent[0], "MEDIA_PREV_INVALID");
    assert!(said_failed(&mut chat), "{}", note(&mut chat));
}

#[gpui_kit::test]
fn a_waiting_save_finishes_after_its_window_closes(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, photo("", false));
    let mut edits = Edits::default();
    let mut vcx = window_editing(&mut chat);
    let app = chat.0.app.clone();
    let picked = png("window.png");
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, window, cx| {
                app.set_edit_replacement(&picked, cx);
                app.submit_edit(window, cx);
                assert!(app.chat_ui.save_waits_for().is_some());
            });
        });
        window.remove_window();
    });
    chat.0.vcx.run_until_parked();
    chat.act(|_, _, _| {});
    assert_eq!(edits.read(&mut chat).len(), 1);
}

#[gpui_kit::test]
fn escape_does_not_drop_a_waiting_save(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let picked = png("escape.png");
    chat.act(move |app, window, cx| {
        app.set_edit_replacement(&picked, cx);
        app.submit_edit(window, cx);
        app.request_cancel_edit(window, cx);
        assert!(app.chat_ui.save_waits_for().is_some());
    });
    assert_eq!(edits.read(&mut chat).len(), 1);
}

/// One message per failure: the bar says it, the session only without one.
#[gpui_kit::test]
fn a_failure_is_said_once(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    chat.0.app.update(&mut chat.0.vcx, |app, _| {
        let live = app.live.as_mut().expect("live");
        assert!(
            live.driver
                .session
                .messages
                .message_action_note
                .take_all()
                .is_empty()
        );
    });
    answer_error(&mut chat, &sent[0], "MEDIA_PREV_INVALID");
    assert!(said_failed(&mut chat));
    chat.0.app.read_with(&chat.0.vcx, |app, _| {
        let live = app.live.as_ref().expect("live");
        assert!(live.driver.session.messages.save_failed_note.is_empty());
    });
}

/// Paste a 210x10 picture, then a normal screenshot.
#[gpui_kit::test]
fn a_picture_forced_to_a_file_does_not_tick_send_as_a_document(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let narrow = picture_bytes(210, 10, image::ImageFormat::Png);
    paste(&mut chat, ImageFormat::Png, narrow);
    paste_png(&mut chat, 40);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(
        sent[0]["input_message_content"]["@type"],
        "inputMessagePhoto"
    );
}

fn paste_bmp(chat: &mut Chat) -> PathBuf {
    let bytes = picture_bytes(40, 30, image::ImageFormat::Bmp);
    paste(chat, ImageFormat::Bmp, bytes);
    let copy = staged(chat).expect("a converted copy");
    assert!(copy.exists() && copy.extension().is_some_and(|e| e == "jpg"));
    copy
}

#[gpui_kit::test]
fn files_made_for_a_picture_go_unless_it_was_sent(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let replaced = paste_bmp(&mut chat);
    let removed = paste_bmp(&mut chat);
    assert!(!replaced.exists(), "replaced before it was sent");
    chat.act(|app, _, cx| app.clear_edit_replacement(cx));
    assert!(!removed.exists(), "removed before it was sent");
    let sent_copy = paste_bmp(&mut chat);
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    chat.act(|app, window, cx| app.clear_edit(window, cx));
    assert!(sent_copy.exists(), "TDLib is reading it");
    answer_ok(&mut chat, &sent[0]);
}

/// A file with a video's name. Its read is answered by the test, so nothing
/// needs `ffmpeg` or `ffprobe`.
fn clip() -> PathBuf {
    file_named("clip.mp4", b"a video, by its name")
}

/// Answer the read of the staged replacement before it runs.
fn answer_read(
    app: &mut crate::ui::app::QuillApp,
    read: crate::ui::composer::edit_picture::Read,
    cx: &mut gpui_kit::Context<crate::ui::app::QuillApp>,
) {
    let (path, token) = match app
        .chat_ui
        .pending_edit()
        .and_then(|edit| edit.media_edit.replacement.as_ref())
        .map(|rep| (rep.path.clone(), &rep.probe))
    {
        Some((path, ReplacementProbe::Probing { job })) => (path, job.token().clone()),
        _ => panic!("the replacement is being read"),
    };
    app.finish_edit_replacement_read(&path, &token, read, cx);
}

fn video_read(frame: Option<quill::scratch::TempFile>) -> crate::ui::composer::edit_picture::Read {
    let probe = quill::video::VideoProbe {
        duration: 1,
        width: 64,
        height: 48,
        supports_streaming: true,
    };
    crate::ui::composer::edit_picture::Read::Video(Ok(probe), frame, None)
}

#[gpui_kit::test]
fn a_video_preview_frame_goes_with_the_replacement(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let picked = clip();
    let frame = png("frame.png");
    let made = frame.clone();
    chat.act(move |app, _, cx| {
        app.set_edit_replacement(&picked, cx);
        answer_read(
            app,
            video_read(Some(quill::scratch::TempFile::new(made))),
            cx,
        );
    });
    assert!(frame.exists());
    chat.act(|app, _, cx| app.clear_edit_replacement(cx));
    // The bar keeps a copy while it slides shut.
    chat.act(|_, _, _| {});
    assert!(!frame.exists());
}

#[gpui_kit::test]
fn save_waits_for_a_video_being_read(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let picked = clip();
    chat.act(move |app, window, cx| {
        app.set_edit_replacement(&picked, cx);
        app.submit_edit(window, cx);
        assert!(app.chat_ui.save_waits_for().is_some());
        answer_read(app, video_read(None), cx);
    });
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["input_message_content"]["@type"],
        "inputMessageVideo"
    );
}

/// Save A with a spoiler, type during the upload, paste B.
#[gpui_kit::test]
fn the_next_picture_keeps_the_saved_spoiler(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    paste_png(&mut chat, 40);
    chat.act(|app, _, cx| app.toggle_edit_replace_spoiler(cx));
    chat.keys("enter");
    chat.keys("x");
    let sent = edits.read(&mut chat).to_vec();
    chat.0
        .take(json!({"@type": "updateMessageContent", "chat_id": ALICE,
        "message_id": MESSAGE, "new_content": photo("", true)}));
    answer_with(&mut chat, &sent[0], photo("", true));
    assert!(editing(&mut chat));
    paste_png(&mut chat, 50);
    assert_eq!(staged_replacement(&mut chat, |rep| rep.spoiler), Some(true));
}

/// The bar's ✕ while a Save waits for its picture: as Escape, it lets it go.
#[gpui_kit::test]
fn closing_the_bar_does_not_drop_a_waiting_save(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let picked = png("close.png");
    chat.act(move |app, window, cx| {
        app.set_edit_replacement(&picked, cx);
        app.submit_edit(window, cx);
        app.close_edit_bar(window, cx);
        assert!(app.chat_ui.save_waits_for().is_some());
    });
    assert_eq!(edits.read(&mut chat).len(), 1);
}

/// A second account signed in and waiting in the background, so the real
/// switch brings it forward.
fn second_account(chat: &mut Chat) -> AccountKey {
    use crate::ui::background_accounts::{BackgroundClient, ClientStage};
    use quill::notify_accounts::AccountUnread;
    let root = quill::scratch::unique_dir("quill-edit-switch");
    let key = quill::settings::add_account(&root, "Work").expect("a second account");
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
        std::sync::Arc::new(quill::diagnostics::MemorySink::new());
    let credentials = quill::credentials::TelegramCredentials {
        api_id: 99,
        api_hash: "unit-test-hash-not-for-network".into(),
    };
    let prepared = quill::connect::prepare_connect(
        &root,
        key.clone(),
        &quill::platform::MemorySecretStore::new(),
        &credentials,
    )
    .expect("prepare");
    let (mut live, answers) =
        quill::connect::LiveConnect::stub(credentials.clone(), prepared, sink.clone())
            .expect("stub");
    live.driver.session.account = key.clone();
    let ready = json!({"@type": "updateAuthorizationState",
        "authorization_state": {"@type": "authorizationStateReady"}});
    let seq = std::sync::atomic::AtomicU64::new(0);
    let parsed =
        quill::telegram::client::copy_and_parse(&ready.to_string(), &seq, &sink).expect("parsed");
    let _ = live.driver.ingest(parsed);
    // The bridge lives as long as the client does.
    std::mem::forget(answers);
    let other = key.clone();
    chat.act(move |app, _, _| {
        app.credentials = Some(credentials);
        app.background.test_root = Some(root);
        app.background.clients_mut().push(BackgroundClient {
            key: other,
            stage: ClientStage::Ready(live),
            unread: AccountUnread::default(),
        });
    });
    key
}

/// The media edits `account`'s client has sent, on screen or behind.
fn edits_of(chat: &mut Chat, account: &AccountKey) -> Vec<Value> {
    let account = account.clone();
    chat.0.app.update(&mut chat.0.vcx, |app, _| {
        let live = if app
            .live
            .as_ref()
            .is_some_and(|live| live.driver.session.account == account)
        {
            app.live.as_ref()
        } else {
            app.background.live_of(&account).map(|live| &*live)
        };
        live.map(|live| live.stub_sent())
            .unwrap_or_default()
            .iter()
            .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
            .filter(|request| request["@type"] == "editMessageMedia")
            .collect()
    })
}

fn screen_account(chat: &mut Chat) -> Option<AccountKey> {
    chat.0.app.read_with(&chat.0.vcx, |app, _| {
        app.live
            .as_ref()
            .map(|live| live.driver.session.account.clone())
    })
}

/// Paste on account A, Save, switch to B at once; `reading` says whether the
/// read had started by then.
fn save_then_switch(cx: &mut gpui_kit::TestAppContext, reading: bool) {
    let mut chat = editing_photo(cx, "cap");
    add_other_chat(&mut chat);
    let a = AccountKey::primary();
    let b = second_account(&mut chat);
    let large = file_named(
        "large.png",
        &picture_bytes(2000, 1000, image::ImageFormat::Png),
    );
    let other = b.clone();
    chat.act(move |app, window, cx| {
        app.set_edit_replacement(&large, cx);
        app.submit_edit(window, cx);
        assert!(app.chat_ui.save_waits_for().is_some());
        if reading {
            app.select_listed_chat(ChatId(OTHER), window, cx);
            app.start_parked_saves(cx);
        }
        app.switch_account(&other, "", window, cx);
    });
    assert_eq!(
        screen_account(&mut chat),
        Some(b.clone()),
        "B is on screen: {}",
        note(&mut chat)
    );
    chat.act(|_, _, _| {});
    let sent = edits_of(&mut chat, &a);
    assert_eq!(sent.len(), 1, "once, through A's client");
    assert_eq!(sent[0]["chat_id"], ALICE);
    assert_eq!(sent[0]["message_id"], MESSAGE);
    assert!(edits_of(&mut chat, &b).is_empty());
    // A refusal is A's: nothing of it shows on B's screen.
    let extra = sent[0]["@extra"].clone();
    chat.0.app.update(&mut chat.0.vcx, |app, cx| {
        let live = app.background.live_of(&a).expect("A in the background");
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
            std::sync::Arc::new(quill::diagnostics::MemorySink::new());
        let seq = std::sync::atomic::AtomicU64::new(1_000);
        let error = json!({"@type": "error", "code": 400, "message": "MEDIA_PREV_INVALID",
            "@extra": extra});
        let parsed = quill::telegram::client::copy_and_parse(&error.to_string(), &seq, &sink)
            .expect("parsed");
        let _ = live.driver.ingest(parsed);
        // What coming back to A forgets leaves it.
        live.driver.session.forget_screen_outcomes();
        assert!(
            !live.driver.session.messages.save_failed_note.is_empty(),
            "kept for A"
        );
        cx.notify();
    });
    chat.act(|_, _, _| {});
    assert!(!said_failed(&mut chat), "{}", note(&mut chat));
}

#[gpui_kit::test]
fn a_waiting_save_goes_out_after_an_account_switch(cx: &mut gpui_kit::TestAppContext) {
    save_then_switch(cx, false);
}

#[gpui_kit::test]
fn a_save_being_read_goes_out_after_an_account_switch(cx: &mut gpui_kit::TestAppContext) {
    save_then_switch(cx, true);
}

#[gpui_kit::test]
fn logging_out_drops_the_parked_save(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    add_other_chat(&mut chat);
    let picked = png("logout.png");
    chat.act(move |app, window, cx| {
        app.set_edit_replacement(&picked, cx);
        app.submit_edit(window, cx);
        app.select_listed_chat(ChatId(OTHER), window, cx);
        app.forget_account_sends(&AccountKey::primary());
    });
    assert!(edits.read(&mut chat).is_empty());
    chat.act(|app, _, _| {
        assert!(app.composer_sends.accounts_with_parked().is_empty());
    });
}

/// Window 1 waits for its file, window 2 saves another picture for the same
/// message, window 1 closes.
#[gpui_kit::test]
fn a_parked_save_never_starts_a_second_upload(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = Chat::with(cx, photo("", false));
    let mut edits = Edits::default();
    let mut vcx = window_editing(&mut chat);
    chat.0.vcx.update(|window, _| window.activate_window());
    chat.act(|app, window, cx| app.select_listed_chat(ChatId(ALICE), window, cx));
    chat.edit();
    let app = chat.0.app.clone();
    let (first, second) = (png("one.png"), png("two.png"));
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, window, cx| {
                app.set_edit_replacement(&first, cx);
                app.submit_edit(window, cx);
                assert!(app.chat_ui.save_waits_for().is_some());
            });
            // The main window's save goes out before window 1's file is read.
            app.set_edit_replacement(&second, cx);
            let token = match app
                .chat_ui
                .pending_edit()
                .and_then(|e| e.media_edit.replacement.as_ref())
                .map(|r| (r.path.clone(), &r.probe))
            {
                Some((path, ReplacementProbe::Probing { job })) => (path, job.token().clone()),
                _ => panic!("the second picture is being read"),
            };
            app.finish_edit_replacement_read(
                &token.0,
                &token.1,
                crate::ui::composer::edit_picture::Read::Picture,
                cx,
            );
            app.submit_edit(window, cx);
        });
        // Before window 1's file is read.
        window.remove_window();
    });
    chat.0.vcx.run_until_parked();
    chat.act(|_, _, _| {});
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1, "one upload");
    assert_eq!(
        sent_path(&sent[0]).file_name().and_then(|n| n.to_str()),
        Some("two.png")
    );
    assert!(said_failed(&mut chat), "{}", note(&mut chat));
}

/// Replying to another message while a Save waits.
#[gpui_kit::test]
fn a_reply_does_not_drop_a_waiting_save(cx: &mut gpui_kit::TestAppContext) {
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let picked = png("reply.png");
    chat.act(move |app, window, cx| {
        app.set_edit_replacement(&picked, cx);
        app.submit_edit(window, cx);
        app.begin_reply_to(
            quill::composer::ComposerReplyTo::new(ChatId(ALICE), quill::ids::MessageId(MESSAGE)),
            window,
            cx,
        );
    });
    assert!(!editing(&mut chat));
    chat.act(|_, _, _| {});
    assert_eq!(edits.read(&mut chat).len(), 1);
}

/// A replacement photo is prepared with the send box's stored "HD".
#[gpui_kit::test]
fn a_replacement_follows_the_stored_hd_choice(cx: &mut gpui_kit::TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("edit-hd");
    let mut chat = editing_photo(cx, "");
    let mut edits = Edits::default();
    let picked = file_named(
        "large-hd.png",
        &picture_bytes(2000, 1000, image::ImageFormat::Png),
    );
    chat.act(move |app, _, cx| {
        app.set_chat_prefs(cx, |prefs| prefs.send_large_photos = true);
        app.set_edit_replacement(&picked, cx);
    });
    chat.keys("enter");
    let sent = edits.read(&mut chat).to_vec();
    assert_eq!(sent.len(), 1);
    let size = image::image_dimensions(sent_path(&sent[0])).expect("a picture");
    assert_eq!(size, (2000, 1000), "under 2560, so it is not scaled down");
}
