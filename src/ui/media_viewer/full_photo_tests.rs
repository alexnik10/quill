//! "Save" in the viewer before the photo has finished downloading
//! . tdesktop `OverlayWidget::saveAs` returns while the large
//! photo is not loaded; it never writes a smaller size as the photo.
use super::wheel_ui_tests::{new_app, open};
use crate::ui::app::QuillApp;
use crate::ui::demo::demo_media_allowlist;
use gpui_kit::{Entity, VisualTestContext};
use quill::ids::{FileId, MessageId};
use quill::telegram::envelope::{
    LocalFileState, MessageContent, ParsedFile, PhotoContent, PhotoSizeView,
};

const SMALL: i32 = 9201;
const LARGE: i32 = 9202;

fn size(type_name: &str, width: i32, file_id: i32) -> PhotoSizeView {
    PhotoSizeView {
        type_name: type_name.into(),
        width,
        height: width,
        file_id: FileId(file_id),
    }
}

/// The viewer open on a photo whose 320 px size alone is on disk.
fn open_on_a_half_loaded_photo(
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut context) = new_app(cx);
    let vcx = &mut context;
    let small_path = demo_media_allowlist().join("demo-gif-still-photo.jpg");
    app.update_in(vcx, |app, _, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.media.files.insert(ParsedFile {
            id: FileId(SMALL),
            size: 100,
            expected_size: 100,
            remote_unique_id: String::new(),
            local: LocalFileState::from_parts(small_path.to_string_lossy(), true, false, true, 100),
        });
        let history = session.histories.get_mut(&11).expect("history");
        let mut message = history
            .ordered()
            .into_iter()
            .next()
            .expect("a message")
            .clone();
        message.id = MessageId(9200);
        message.content = MessageContent::Photo(PhotoContent {
            caption: String::new(),
            caption_entities: Vec::new(),
            show_caption_above_media: false,
            sizes: vec![size("m", 320, SMALL), size("y", 1280, LARGE)],
            is_secret: false,
            has_spoiler: false,
            has_stickers: false,
            minithumbnail: None,
        });
        history.messages.insert(9200, message);
        cx.notify();
    });
    open(&app, vcx, 9200);
    (app, context)
}

#[gpui_kit::test]
fn save_does_not_write_the_thumbnail_as_the_photo(cx: &mut gpui_kit::TestAppContext) {
    let (app, mut vcx) = open_on_a_half_loaded_photo(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| app.save_viewer_media(cx));
    let saved = app.read_with(vcx, |app, _| {
        app.viewer.extra.saved_toast.toast().map(|toast| {
            format!(
                "{}{}{}",
                toast.text.before, toast.text.folder, toast.text.after
            )
        })
    });
    assert_eq!(
        saved, None,
        "the 320 px size was saved and reported as saved"
    );
}

/// Copy and the message menu's Save / Copy wait for the full photo too.
#[gpui_kit::test]
fn copy_does_not_take_the_thumbnail_for_the_photo(cx: &mut gpui_kit::TestAppContext) {
    let (app, mut vcx) = open_on_a_half_loaded_photo(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| app.copy_viewer_photo(cx));
    vcx.run_until_parked();
    assert!(vcx.read_from_clipboard().is_none());
    let menu = app.read_with(vcx, |app, _| {
        app.menu_media_local(quill::ids::ChatId(11), MessageId(9200))
    });
    assert_eq!(menu, None);
}

/// "Show in chat" leaves the chat under the viewer: a recording there is
/// asked about, with the viewer still up.
#[gpui_kit::test]
fn show_in_chat_from_the_viewer_asks(cx: &mut gpui_kit::TestAppContext) {
    let (app, mut vcx) = open_on_a_half_loaded_photo(cx);
    let vcx = &mut vcx;
    // Another chat under the viewer, with the recording.
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(quill::ids::ChatId(12), window, cx)
    });
    crate::ui::task_rig_tests::frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.viewer.state.is_open()));
    let other = quill::ids::ChatId(12);
    crate::ui::task_rig_tests::record(&app, vcx);
    app.update_in(vcx, |app, window, cx| app.show_viewer_in_chat(window, cx));
    crate::ui::task_rig_tests::frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.recording.question().is_some());
        assert_eq!(app.open_chat_id(), Some(other));
        assert!(app.viewer.state.is_open(), "the viewer stays");
    });
}
