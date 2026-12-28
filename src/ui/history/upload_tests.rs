//! A media message on its way up (tdesktop `history_view_gif.cpp`): the
//! bubble shows the picture, a ring that follows `updateFile`, a cross that
//! asks before cancelling, "Failed" with a retry, one progress per album
//! item, and a neutral placeholder where there is no picture.

use crate::ui::app::QuillApp;
use crate::ui::history::upload_demo::{
    UPLOAD_SIZE, pending_document, pending_video, pending_voice, upload_progress_update,
    uploading_file, video_content,
};
use crate::ui::keybindings::bind_keys;
use crate::ui::message_media::upload_ui;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use quill::ids::{ChatId, MessageId};
use quill::upload_view::UploadView;

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn open(cx: &mut TestAppContext, updates: Vec<String>) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-albums");
    let handle = cx.open_window(size(px(1100.), px(1000.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    receive(&app, &mut vcx, updates);
    (app, vcx)
}

fn receive(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, updates: Vec<String>) {
    app.update(vcx, |app, cx| app.apply_demo_uploads(updates, cx));
    frames(vcx);
    app.update(vcx, |app, cx| app.jump_to_latest_messages(cx));
    frames(vcx);
}

/// What the bubble of message `id` in chat 11 draws.
fn drawn(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, id: i64) -> Option<UploadView> {
    app.read_with(vcx, |app, _| {
        let session = app.session()?;
        let message = session.loaded_message(ChatId(11), MessageId(id))?;
        upload_ui(message, Some(session)).map(|upload| upload.view)
    })
}

fn has(vcx: &mut VisualTestContext, selector: &'static str) -> bool {
    vcx.debug_bounds(selector).is_some()
}

#[gpui_kit::test]
fn a_video_going_up_shows_its_ring_and_follows_update_file(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, vec![pending_video(941, 0, 941, 0, false, "")]);
    let vcx = &mut vcx;
    assert!(has(vcx, "upload-disc-941"), "no ring before the first byte");
    assert_eq!(
        drawn(&app, vcx, 941),
        Some(UploadView::Queued { total: UPLOAD_SIZE })
    );
    receive(
        &app,
        vcx,
        vec![upload_progress_update(941, UPLOAD_SIZE / 2)],
    );
    assert_eq!(
        drawn(&app, vcx, 941),
        Some(UploadView::Progress {
            done: UPLOAD_SIZE / 2,
            total: UPLOAD_SIZE
        })
    );
    assert!(has(vcx, "upload-status-941"));
}

#[gpui_kit::test]
fn the_cross_asks_before_cancelling(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, vec![pending_video(941, 0, 941, 1024, false, "")]);
    let vcx = &mut vcx;
    let disc = vcx.debug_bounds("upload-disc-941").expect("the ring");
    vcx.simulate_click(disc.center(), Modifiers::default());
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.cancel_upload_asked()));
    assert!(!app.read_with(vcx, |app, _| app.viewer.state.is_open()));
    // "No" closes the box and the upload goes on.
    app.update(vcx, |app, cx| app.keep_uploading(cx));
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.cancel_upload_asked()));
    assert!(has(vcx, "upload-disc-941"));
}

#[gpui_kit::test]
fn a_failed_upload_says_so_and_offers_a_retry(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, vec![pending_video(943, 0, 943, 0, true, "")]);
    let vcx = &mut vcx;
    assert_eq!(
        drawn(&app, vcx, 943),
        Some(UploadView::Failed { can_retry: true })
    );
    assert!(has(vcx, "upload-disc-943"));
}

#[gpui_kit::test]
fn every_album_item_has_its_own_progress(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(
        cx,
        vec![
            pending_video(951, 9500, 951, UPLOAD_SIZE / 2, false, ""),
            pending_video(952, 9500, 952, UPLOAD_SIZE / 4, false, ""),
            pending_document(954, 9600, 954, UPLOAD_SIZE / 8),
            pending_document(955, 9600, 955, 0),
            pending_voice(956, 956, 1),
        ],
    );
    let vcx = &mut vcx;
    let done = |view: Option<UploadView>| view.and_then(|view| view.fraction());
    assert_eq!(done(drawn(&app, vcx, 951)), Some(0.5));
    assert_eq!(done(drawn(&app, vcx, 952)), Some(0.25));
    assert_eq!(done(drawn(&app, vcx, 954)), Some(0.125));
    assert_eq!(done(drawn(&app, vcx, 955)), None);
    // Each tile and row has its own ring (tiles key theirs by message × 64).
    for selector in [
        "upload-disc-60864",
        "upload-disc-60928",
        "upload-disc-954",
        "upload-disc-956",
    ] {
        assert!(has(vcx, selector), "{selector} is missing");
    }
}

#[gpui_kit::test]
fn a_video_with_no_picture_is_a_neutral_placeholder(cx: &mut TestAppContext) {
    // As TDLib sends a video Quill could not make a thumbnail for, and one
    // received with none: the clip is on disk and is not a picture.
    let file = uploading_file(961, 0);
    let content = video_content(&file, None, "");
    let update = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":961,"chat_id":11,"is_outgoing":false,"date":1790640000,"content":{content}}}}}"#
    );
    let (_app, mut vcx) = open(cx, vec![update]);
    let vcx = &mut vcx;
    assert!(
        has(vcx, "media-placeholder-961"),
        "the clip was drawn as a picture"
    );
}

#[gpui_kit::test]
fn a_sent_video_drops_the_ring_and_keeps_its_picture(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, vec![pending_video(941, 0, 941, 1024, false, "")]);
    let vcx = &mut vcx;
    // The server's message: a new id, the same clip, a thumbnail not yet
    // downloaded.
    let clip = crate::ui::demo::demo_file_json(941, "", false);
    let content = video_content(&clip, None, "");
    let sent = format!(
        r#"{{"@type":"updateMessageSendSucceeded","old_message_id":941,"message":{{"id":2000,"chat_id":11,"is_outgoing":true,"date":1790640000,"content":{content}}}}}"#
    );
    receive(&app, vcx, vec![sent]);
    assert_eq!(drawn(&app, vcx, 2000), None);
    assert!(!has(vcx, "upload-disc-941"));
    assert!(
        !has(vcx, "media-placeholder-2000"),
        "the picture it went out with is gone"
    );
}

/// `pending` with a spoiler over its media.
fn under_spoiler(pending: String) -> String {
    pending.replace("\"has_spoiler\":false", "\"has_spoiler\":true")
}

#[gpui_kit::test]
fn a_spoiler_going_up_keeps_its_ring(cx: &mut TestAppContext) {
    let video = under_spoiler(pending_video(941, 0, 941, 1024, false, ""));
    let (_app, mut vcx) = open(cx, vec![video]);
    assert!(has(&mut vcx, "upload-disc-941"), "no way to cancel");
}

#[gpui_kit::test]
fn a_spoiler_album_tile_going_up_keeps_its_ring(cx: &mut TestAppContext) {
    let tiles = vec![
        under_spoiler(pending_video(951, 9500, 951, 1024, false, "")),
        pending_video(952, 9500, 952, 1024, false, ""),
    ];
    let (_app, mut vcx) = open(cx, tiles);
    assert!(has(&mut vcx, "upload-disc-60864"), "no way to cancel");
}

fn paid(id: i64, items: &[i32]) -> String {
    let media: Vec<String> = items
        .iter()
        .map(|&file_id| {
            let file = uploading_file(file_id, UPLOAD_SIZE / 2);
            format!(
                r#"{{"@type":"paidMediaPhoto","video":null,"photo":{{"@type":"photo","has_stickers":false,"minithumbnail":null,"sizes":[{{"@type":"photoSize","type":"x","width":800,"height":600,"progressive_sizes":[],"photo":{file}}}]}}}}"#
            )
        })
        .collect();
    let media = media.join(",");
    format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":11,"is_outgoing":true,"date":1790640000,"sending_state":{{"@type":"messageSendingStatePending","sending_id":1}},"content":{{"@type":"messagePaidMedia","star_count":5,"show_caption_above_media":false,"caption":{{"@type":"formattedText","text":"","entities":[]}},"media":[{media}]}}}}}}"#
    )
}

/// One paid item is an ordinary photo or video message.
#[gpui_kit::test]
fn a_single_paid_item_going_up_shows_its_ring(cx: &mut TestAppContext) {
    let (_app, mut vcx) = open(cx, vec![paid(971, &[971])]);
    assert!(has(&mut vcx, "upload-disc-971"));
}

#[gpui_kit::test]
fn every_paid_item_going_up_shows_its_ring(cx: &mut TestAppContext) {
    let (_app, mut vcx) = open(cx, vec![paid(981, &[981, 982])]);
    // Tiles key their rings by message x 64 plus the item.
    assert!(has(&mut vcx, "upload-disc-62784"), "first item");
    assert!(has(&mut vcx, "upload-disc-62785"), "second item");
}

/// A media edit of message 941 whose file is all up: nothing to press.
fn edit_all_up(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("a demo session");
        let request = session.request_for_message(
            quill::state::RequestPurpose::EditMessage,
            ChatId(11),
            MessageId(941),
        );
        session.media.edit_uploads.start(
            quill::state::EditUpload {
                request,
                chat_id: ChatId(11),
                message_id: MessageId(941),
                kind: quill::composer::EditMediaKind::Video,
                path: "/nowhere/new.mp4".into(),
                file: Some(quill::ids::FileId(999)),
                stage: Default::default(),
            },
            &session.requests,
        );
        cx.notify();
    });
    let mut done = uploading_file(999, UPLOAD_SIZE);
    done = done.replace("\"unique_id\":\"\"", "\"unique_id\":\"z\"");
    let update = format!(r#"{{"@type":"updateFile","file":{done}}}"#);
    receive(app, vcx, vec![update]);
}

fn buttons_named(vcx: &mut VisualTestContext, label: &str) -> usize {
    vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        window
            .a11y_tree_snapshot()
            .expect("an a11y tree")
            .nodes
            .iter()
            .filter(|node| {
                node.role == gpui_kit::Role::Button && node.label.as_deref() == Some(label)
            })
            .count()
    })
}

#[gpui_kit::test]
fn an_edit_that_cannot_be_cancelled_is_plain_progress(cx: &mut TestAppContext) {
    let sent = video_content(&crate::ui::demo::demo_file_json(941, "", false), None, "");
    let message = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":941,"chat_id":11,"is_outgoing":true,"date":1790640000,"content":{sent}}}}}"#
    );
    let (app, mut vcx) = open(cx, vec![message]);
    let vcx = &mut vcx;
    edit_all_up(&app, vcx);
    assert!(has(vcx, "upload-disc-941"), "the progress stays");
    assert_eq!(
        buttons_named(vcx, "Uploading"),
        0,
        "a button that does nothing"
    );
}

#[gpui_kit::test]
fn the_disc_shows_the_keyboard_focus_ring(cx: &mut TestAppContext) {
    let (_app, mut vcx) = open(cx, vec![pending_video(941, 0, 941, 1024, false, "")]);
    let vcx = &mut vcx;
    let disc = vcx.debug_bounds("upload-disc-941").expect("the ring");
    let ringed = |vcx: &mut VisualTestContext| {
        vcx.update(|window, _| {
            let scale = window.scale_factor();
            window.rendered_scene().shadows.iter().any(|shadow| {
                shadow.bounds.origin.x.as_f32() == f32::from(disc.origin.x) * scale
                    && shadow.bounds.origin.y.as_f32() == f32::from(disc.origin.y) * scale
            })
        })
    };
    let found = (0..200).any(|_| {
        vcx.simulate_keystrokes("tab");
        frames(vcx);
        ringed(vcx)
    });
    assert!(found, "Tab never rings the disc");
}

/// The new file had already left when the cancel was confirmed: TDLib still
/// answers the older edit with "canceled", and the message changes anyway.
#[gpui_kit::test]
fn an_edit_that_already_went_out_is_not_called_cancelled(cx: &mut TestAppContext) {
    use crate::ui::message_media::UploadTarget;
    use serde_json::json;
    const CHANNEL: ChatId = ChatId(-1_000_018);
    let mut rig = crate::ui::task_rig_tests::Live::new(cx);
    rig.open(CHANNEL);
    let clip = crate::ui::demo::demo_file_json(941, "", false);
    let content: serde_json::Value =
        serde_json::from_str(&video_content(&clip, None, "")).expect("content");
    rig.take(json!({"@type": "updateNewMessage", "message": {"id": 941,
        "chat_id": CHANNEL.0, "is_outgoing": true, "date": 1790640000, "content": content}}));
    let held = rig.app.update(&mut rig.vcx, |app, _| {
        let session = &mut app.live.as_mut().expect("live").driver.session;
        let request = session.request_for_message(
            quill::state::RequestPurpose::EditMessage,
            CHANNEL,
            MessageId(941),
        );
        session.media.edit_uploads.start(
            quill::state::EditUpload {
                request,
                chat_id: CHANNEL,
                message_id: MessageId(941),
                kind: quill::composer::EditMediaKind::Video,
                path: "/nowhere/new.mp4".into(),
                file: None,
                stage: Default::default(),
            },
            &session.requests,
        );
        request
    });
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.ask_cancel_upload(UploadTarget::Edit(CHANNEL, MessageId(941)), cx);
        app.confirm_cancel_upload(cx);
    });
    // The message may still change: the person has to see that said.
    rig.app.read_with(&rig.vcx, |app, _| {
        let note = app.connection.toasts.note();
        assert_eq!(note.kind(), crate::ui::status_note::NoteKind::Info);
        assert!(note.text().contains("Stopping"), "{}", note.text());
    });
    assert_eq!(rig.sent("editMessageMedia").len(), 1);
    // The edit lands, then the two answers.
    let newer: serde_json::Value =
        serde_json::from_str(&video_content(&clip, None, "new")).expect("content");
    rig.take(
        json!({"@type": "updateMessageContent", "chat_id": CHANNEL.0,
        "message_id": 941, "new_content": newer}),
    );
    rig.take(
        json!({"@type": "error", "@extra": held.as_extra(), "code": 400,
        "message": "Canceled by new edit message request"}),
    );
    let note = rig
        .app
        .read_with(&rig.vcx, |app, _| app.connection.note().text().to_string());
    assert!(note.contains("still changes"), "{note}");
    assert!(!note.to_lowercase().contains("canceled"), "{note}");
}
