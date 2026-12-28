//! The send box options on a demo `QuillApp`: paid media, High quality and
//! the price box. Nothing is sent: the demo session has no sender.

use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use quill::composer::{AttachmentKind, ComposerAttachment};
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::telegram::envelope::{ChannelMemberStatus, SupergroupFullAdmin};
use std::path::PathBuf;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    new_app_sized(cx, 1100.)
}

/// The demo app in a window `width` points wide, with a chat open.
pub(in crate::ui) fn new_app_sized(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(width), px(700.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

pub(in crate::ui) fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("docs/screenshots/fixtures")
        .join(name)
}

/// Chat 13 is the demo channel; make it one the account owns that allows
/// paid media.
pub(in crate::ui) fn own_paid_channel(app: &mut QuillApp, allowed: bool) {
    let session = app.demo_session.as_mut().expect("demo session");
    session.open_chat(ChatId(13));
    let supergroup = session.chat_supergroup(ChatId(13)).expect("channel");
    session.groups.supergroup_full_infos.insert(
        supergroup,
        quill::state::SupergroupFullInfoData {
            admin: SupergroupFullAdmin {
                has_paid_media_allowed: allowed,
                ..SupergroupFullAdmin::default()
            },
            ..quill::state::SupergroupFullInfoData::default()
        },
    );
    session
        .chats
        .get_mut(&13)
        .unwrap()
        .assume_member_status(Some(ChannelMemberStatus::Creator));
}

pub(in crate::ui) fn tray(app: &mut QuillApp, files: &[(&str, AttachmentKind)]) {
    let files: Vec<_> = files
        .iter()
        .map(|(name, kind)| ComposerAttachment::pick(&fixture(name), *kind).unwrap())
        .collect();
    app.update_pending_attachments(|tray| *tray = files)
        .expect("an open chat");
}

#[gpui_kit::test]
fn paid_media_is_for_channels_that_allow_it_and_the_price_box_sets_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        own_paid_channel(app, true);
        tray(
            app,
            &[
                ("demo-thumb.png", AttachmentKind::Photo),
                ("demo-clip.mp4", AttachmentKind::Video),
            ],
        );
        app.set_composer_group_media(Some(true));
        assert!(app.paid_media_available());
        assert_eq!(app.composer_media_options().paid_stars, 0);

        app.open_price_dialog(window, cx);
        let input = app
            .composer_ui
            .send_box
            .price
            .as_ref()
            .unwrap()
            .input
            .clone();
        input.update(cx, |input, cx| input.set_value("10001", window, cx));
        assert!(!app.submit_price_dialog(cx), "over the limit stays open");
        assert!(app.price_too_high(cx));
        // Editing the price clears the refusal of the old text.
        input.update(cx, |input, cx| input.set_value("250", window, cx));
        assert!(!app.price_too_high(cx), "the line goes with the edit");
        assert!(app.submit_price_dialog(cx));
        assert!(app.composer_ui.send_box.price.is_none());
        assert_eq!(app.composer_media_options().paid_stars, 250);

        // Files can't be paid media, and neither can ungrouped media.
        app.set_composer_group_media(Some(false));
        assert_eq!(app.composer_media_options().paid_stars, 0);
        app.set_composer_group_media(Some(true));
        tray(app, &[("demo-notes.txt", AttachmentKind::Document)]);
        assert_eq!(app.composer_media_options().paid_stars, 0);

        // A channel that doesn't allow it, and a private chat.
        tray(app, &[("demo-thumb.png", AttachmentKind::Photo)]);
        assert_eq!(app.composer_media_options().paid_stars, 250);
        own_paid_channel(app, false);
        assert!(!app.paid_media_available());
        app.demo_session.as_mut().unwrap().open_chat(ChatId(11));
        assert_eq!(app.composer_media_options().paid_stars, 0);
    });
}

#[gpui_kit::test]
fn high_quality_is_offered_for_photos_over_1280_only(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("quill-send-box-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let big = dir.join("big.png");
    image::RgbImage::from_pixel(1400, 300, image::Rgb([9, 9, 9]))
        .save(&big)
        .unwrap();
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        tray(app, &[("demo-thumb.png", AttachmentKind::Photo)]);
        assert!(!app.tray_has_large_photo());
        let photo = ComposerAttachment::pick(&big, AttachmentKind::Photo).unwrap();
        app.update_pending_attachments(|tray| tray.push(photo))
            .expect("an open chat");
        // The header is read by the media check's worker, not on render.
        assert!(!app.tray_has_large_photo());
        app.check_tray_videos(cx);
    });
    vcx.run_until_parked();
    app.update_in(vcx, |app, _, _| {
        assert!(app.tray_has_large_photo());
        assert!(!app.composer_media_options().hd_photos);
        app.update_pending_send(|send| send.hd_photos = Some(true));
        assert!(app.composer_media_options().hd_photos);
        // Sent as files, the quality choice means nothing.
        app.update_pending_attachments(|tray| {
            quill::composer::ComposerAttachment::set_send_as_files(tray, true)
        })
        .expect("an open chat");
        assert!(!app.composer_media_options().hd_photos);
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// 12-D008: a photo that goes out as a converted JPEG (a picture the header
/// reader cannot open, or one with a JPEG preset) is sized by that JPEG, so
/// the High quality offer is not lost.
#[gpui_kit::test]
fn high_quality_is_offered_for_a_photo_sent_as_its_converted_jpeg(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("quill-send-box-jpeg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("shot.heic");
    std::fs::write(&source, b"a picture the header reader cannot open").unwrap();
    let converted = dir.join("shot.jpg");
    image::RgbImage::from_pixel(1400, 300, image::Rgb([9, 9, 9]))
        .save(&converted)
        .unwrap();
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        let mut photo = ComposerAttachment::pick(&source, AttachmentKind::Photo).unwrap();
        photo
            .extras
            .set_photo(quill::composer::PhotoPrep::Jpeg(converted.clone()));
        app.update_pending_attachments(|tray| tray.push(photo))
            .expect("an open chat");
        assert!(!app.tray_has_large_photo(), "not read yet");
        app.check_tray_videos(cx);
    });
    vcx.run_until_parked();
    app.update_in(vcx, |app, _, _| {
        assert!(app.tray_has_large_photo(), "sized by the JPEG it goes as");
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn a_soundless_mp4_becomes_a_gif_after_the_background_check(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("quill-send-box-gif-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("silent.mp4");
    let made = quill::media_tools::command("ffmpeg")
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=1:size=64x64:rate=5",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&clip)
        .output()
        .is_ok_and(|out| out.status.success());
    if !made {
        // Skipped where ffmpeg isn't installed.
        return;
    }
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        app.attach_dropped_files(std::slice::from_ref(&clip), cx);
        // The probe runs in the background: the tray waits for it.
        assert!(app.tray_videos_checking());
        assert!(!app.pending_attachments()[0].extras.is_gif());
    });
    vcx.run_until_parked();
    app.read_with(vcx, |app, _| {
        assert!(!app.tray_videos_checking());
        assert!(app.pending_attachments()[0].extras.is_gif());
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn a_video_read_settles_when_the_screen_moves_on_before_it_lands(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("quill-send-box-switch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("silent.mp4");
    let made = quill::media_tools::command("ffmpeg")
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=1:size=64x64:rate=5",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&clip)
        .output()
        .is_ok_and(|out| out.status.success());
    if !made {
        // Skipped where ffmpeg isn't installed.
        return;
    }
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    // The tray holds the file under its canonical path (the temp folder is
    // a link on macOS), and the read is kept by that path.
    let read = app.update_in(vcx, |app, window, cx| {
        app.attach_dropped_files(std::slice::from_ref(&clip), cx);
        let read = app.pending_attachments()[0].path.clone();
        assert!(app.composer_sends.reads.sound.is_reading(&read));
        // The account changes before the probe answers.
        app.switch_account(&quill::ids::AccountKey("other".into()), "", window, cx);
        read
    });
    vcx.run_until_parked();
    app.read_with(vcx, |app, _| {
        assert!(
            app.composer_sends.reads.sound.done(&read).is_some(),
            "the read ended with its answer, not with the screen"
        );
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn the_same_picture_added_again_still_goes_as_its_jpeg(cx: &mut TestAppContext) {
    let picture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/images/halves.jxl");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        app.attach_dropped_files(std::slice::from_ref(&picture), cx);
        assert!(
            app.tray_media_checks_pending(),
            "sending waits for the read"
        );
    });
    vcx.run_until_parked();
    app.update_in(vcx, |app, _, cx| {
        assert!(!app.tray_media_checks_pending());
        let mut again = app.pending_attachments()[0].clone();
        let jpeg = again.extras.photo_jpeg().expect("a JPEG").to_path_buf();
        again.extras.set_photo(quill::composer::PhotoPrep::AsIs);
        app.update_pending_send(|send| send.attachments.push(again));
        app.check_tray_videos(cx);
        assert_eq!(
            app.pending_attachments()[1].photo_file(),
            jpeg.as_path(),
            "read once, applied to every copy"
        );
    });
}

#[gpui_kit::test]
fn a_slot_whose_files_are_being_read_says_so_and_other_chats_are_free(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, _| {
        tray(app, &[("demo-thumb.png", AttachmentKind::Photo)]);
        let open = app.open_chat_id().expect("a chat is open");
        assert!(!app.tray_preparing());
        assert_eq!(app.send_card_status(), None);

        let slot = app.send_slot().expect("an open slot");
        let job = app.composer_sends.prep.begin(slot);
        assert!(job.is_some());
        assert!(app.tray_preparing());
        assert_eq!(
            app.send_card_status(),
            Some(tr(keys::Q_OPS_PREPARING_THE_FILES)),
            "the card says the files are being prepared"
        );

        // Another chat's composer is not held by it.
        let other = if open == ChatId(12) {
            ChatId(11)
        } else {
            ChatId(12)
        };
        app.demo_session.as_mut().unwrap().open_chat(other);
        assert!(!app.tray_preparing());
        app.demo_session.as_mut().unwrap().open_chat(open);
        assert!(app.tray_preparing(), "back in the chat it is still held");

        // The job ends: the label goes with it, nothing else stored.
        app.composer_sends.prep.finish(job.unwrap());
        assert!(!app.tray_preparing());
        assert_eq!(app.send_card_status(), None);
    });
}

/// Paste the PNG fixture into the focused composer.
fn paste_picture(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    let bytes = std::fs::read(fixture("demo-thumb.png")).expect("fixture");
    vcx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(
        &gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, bytes),
    ));
    app.update_in(vcx, |app, window, cx| {
        let focus = app.composer.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        assert!(app.paste_image_from_clipboard(window, cx));
    });
}

#[gpui_kit::test]
fn a_picture_pasted_over_a_file_stays_a_photo_beside_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, _| {
        tray(app, &[("demo-notes.txt", AttachmentKind::Document)]);
    });
    paste_picture(&app, &mut vcx);
    app.update_in(&mut vcx, |app, _, _| {
        let kinds: Vec<AttachmentKind> = app.pending_attachments().iter().map(|a| a.kind).collect();
        // tdesktop keeps it a photo; the send splits the tray by type.
        assert_eq!(kinds, [AttachmentKind::Document, AttachmentKind::Photo]);
        assert_eq!(app.pending_attachments()[0].file_name, "demo-notes.txt");
        assert!(app.connection.note().text().contains("quill-paste-"));
    });
    // Over a photo it is a photo.
    app.update_in(&mut vcx, |app, _, _| {
        tray(app, &[("demo-thumb.png", AttachmentKind::Photo)]);
    });
    paste_picture(&app, &mut vcx);
    app.update_in(&mut vcx, |app, _, _| {
        let kinds: Vec<AttachmentKind> = app.pending_attachments().iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [AttachmentKind::Photo, AttachmentKind::Photo]);
    });
}

/// `count` photos with names that sort in tray order.
fn photos(count: usize) -> Vec<ComposerAttachment> {
    let dir = quill::scratch::process_dir("quill-tray-past-ten");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    (0..count)
        .map(|ix| {
            let path = dir.join(format!("p{ix:02}.png"));
            std::fs::copy(fixture("demo-thumb.png"), &path).expect("copy");
            ComposerAttachment::pick(&path, AttachmentKind::Photo).expect("picked")
        })
        .collect()
}

/// The demo chat's newest `count` messages, oldest first: the file name
/// each sent photo came from, and its album.
fn newest_photos(app: &QuillApp, count: usize) -> Vec<(String, i64)> {
    let session = app.demo_session.as_ref().expect("demo session");
    let chat = session.open_chat_id().expect("an open chat");
    let history = session.histories.get(&chat.0).expect("history");
    let newest: Vec<_> = history.ordered().into_iter().rev().take(count).collect();
    newest
        .into_iter()
        .rev()
        .filter_map(|message| {
            let quill::telegram::envelope::MessageContent::Photo(photo) = &message.content else {
                return None;
            };
            let file = session.file(photo.sizes.first()?.file_id)?;
            let name = std::path::Path::new(file.usable_path()?)
                .file_name()?
                .to_str()?
                .to_string();
            Some((name, message.media_album_id))
        })
        .collect()
}

#[gpui_kit::test]
fn removing_cards_before_and_past_the_tenth_sends_the_rest_in_order(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, _| {
        let tray = photos(13);
        app.update_pending_attachments(|items| *items = tray)
            .expect("an open chat");
    });
    vcx.update(|window, cx| window.render_frame(cx));
    app.update_in(&mut vcx, |app, _, cx| {
        // The first card, then the eleventh as the tray now stands.
        app.remove_attachment(0, cx);
        app.remove_attachment(10, cx);
        let names: Vec<&str> = app
            .pending_attachments()
            .iter()
            .map(|att| att.file_name.as_str())
            .collect();
        let expected: Vec<String> = (1..13)
            .filter(|ix| *ix != 11)
            .map(|ix| format!("p{ix:02}.png"))
            .collect();
        assert_eq!(names, expected);
    });
    vcx.update(|window, cx| window.render_frame(cx));
    // The reads a drop starts; a Send waits for them.
    app.update_in(&mut vcx, |app, _, cx| app.check_tray_videos(cx));
    vcx.run_until_parked();
    app.update_in(&mut vcx, |app, window, cx| {
        app.set_composer_group_media(Some(true));
        app.submit_composer(String::new(), Default::default(), window, cx);
        assert!(app.pending_attachments().is_empty(), "the tray went");
        let sent = newest_photos(app, 11);
        let names: Vec<&str> = sent.iter().map(|(name, _)| name.as_str()).collect();
        let expected: Vec<String> = (1..13)
            .filter(|ix| *ix != 11)
            .map(|ix| format!("p{ix:02}.png"))
            .collect();
        assert_eq!(names, expected);
        // Ten in one album, the eleventh alone.
        let album = sent.first().map(|(_, album)| *album).unwrap_or_default();
        assert_ne!(album, 0);
        assert!(sent[..10].iter().all(|(_, id)| *id == album));
        assert_eq!(sent[10].1, 0);
    });
}
