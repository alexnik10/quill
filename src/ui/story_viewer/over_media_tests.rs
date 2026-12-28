//! The story viewer opens over the media viewer (a story link in a photo's
//! caption) and keeps its own time there: it advances, ends and clears its
//! toast as it does without the media viewer. Nothing reaches Telegram.

use super::open_tests::{frames, open_app};
use crate::ui::app::QuillApp;
use crate::ui::frame_clock::frames_over;
use crate::ui::story_stealth_ui::ShownStealthToast;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Entity, TestAppContext, VisualTestContext, point, px, size};
use quill::ids::{ChatId, FileId, MessageId};
use quill::story_stealth::StealthToast;
use quill::story_viewer::StoryOpenScope;
use quill::telegram::envelope::{MessageContent, PhotoContent, PhotoSizeView};
use std::time::Duration;

const PHOTO: i64 = 900;

/// The media viewer, faded in over chat 11.
fn open_media_viewer(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let history = session.histories.get_mut(&11).expect("history");
        let mut message = history
            .ordered()
            .first()
            .copied()
            .expect("a message")
            .clone();
        message.id = MessageId(PHOTO);

        message.content = MessageContent::Photo(PhotoContent {
            caption: String::new(),
            caption_entities: Vec::new(),
            show_caption_above_media: false,
            sizes: vec![PhotoSizeView {
                type_name: "m".into(),
                width: 100,
                height: 100,
                file_id: FileId(PHOTO as i32),
            }],
            is_secret: false,
            has_spoiler: false,
            has_stickers: false,
            minithumbnail: None,
        });
        history.messages.insert(PHOTO, message);
        app.open_media_viewer(ChatId(11), MessageId(PHOTO), cx);
    });
    frames(vcx);
    let _ = frames_over(vcx, 20);
    assert!(app.read_with(vcx, |app, _| app.viewer.state.is_open()));
}

fn shown(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Option<(i64, i32)> {
    app.read_with(vcx, |app, _| {
        app.stories
            .viewer
            .current()
            .map(|item| (item.chat_id.0, item.story_id))
    })
}

/// Open the demo's story again from `window`, and what is shown after each
/// time its five seconds pass, moved on by the frame clock alone.
fn watch(cx: &mut TestAppContext, over_media: bool, from_chat_window: bool) -> Vec<(i64, i32)> {
    let (app, mut vcx) = open_app(cx, "ready-story-viewer");
    let vcx = &mut vcx;
    let (chat, story) = shown(&app, vcx).expect("the demo's story");
    app.update(vcx, |app, cx| app.close_story_viewer(cx));
    frames(vcx);
    let window = from_chat_window.then_some(ChatId(12));
    if window.is_some() {
        // Beside the main window, which keeps drawing.
        let bounds = Bounds::new(point(px(1200.), px(0.)), size(px(700.), px(700.)));
        app.update_in(vcx, |app, window, cx| {
            app.open_chat_window_at(ChatId(12), Some(bounds), window, cx);
        });
        frames(vcx);
    }
    if over_media {
        open_media_viewer(&app, vcx);
    }
    app.update(vcx, |app, cx| {
        app.in_window_scope(window, cx, |app, cx| {
            app.open_story_viewer(ChatId(chat), story, StoryOpenScope::Tray, cx);
        });
    });
    frames(vcx);
    let mut seen = Vec::new();
    for _ in 0..12 {
        let Some(now) = shown(&app, vcx) else {
            return seen;
        };
        seen.push(now);
        app.update(vcx, |app, _| app.stories.clock.skip(Duration::from_secs(6)));
        let _ = frames_over(vcx, 1);
    }
    panic!("the story never ended: {seen:?}");
}

#[gpui_kit::test]
fn a_story_over_the_media_viewer_advances_and_ends(cx: &mut TestAppContext) {
    let alone = watch(cx, false, false);
    assert!(!alone.is_empty());
    assert_eq!(watch(cx, true, false), alone);
}

#[gpui_kit::test]
fn a_story_pressed_in_a_chat_window_runs_over_the_media_viewer(cx: &mut TestAppContext) {
    let alone = watch(cx, false, true);
    assert!(!alone.is_empty());
    assert_eq!(watch(cx, true, true), alone);
}

#[gpui_kit::test]
fn a_stealth_toast_over_the_media_viewer_ends(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_app(cx, "ready-story-viewer");
    let vcx = &mut vcx;
    let (chat, story) = shown(&app, vcx).expect("the demo's story");
    app.update(vcx, |app, cx| app.close_story_viewer(cx));
    frames(vcx);
    open_media_viewer(&app, vcx);
    app.update(vcx, |app, cx| {
        app.open_story_viewer(ChatId(chat), story, StoryOpenScope::Tray, cx);
    });
    frames(vcx);
    app.update(vcx, |app, cx| {
        app.toggle_story_pause(cx);
    });
    let _ = frames_over(vcx, 2);
    let toast = |until| ShownStealthToast {
        toast: StealthToast::cooldown(),
        until,
    };
    app.update(vcx, |app, cx| {
        assert!(app.stories.viewer.is_open(), "a story to hold");
        let until = quill::clock::Instant::now() + Duration::from_secs(3600);
        app.stories
            .with_viewer_ui(|open| open.stealth_toast = Some(toast(until)));
        app.frame.animation_demand.set(0);
        cx.notify();
    });
    // The viewer's wall-clock fade asks for frames of its own here, so look
    // at what the frame clock was asked: the held story waits on its toast.
    vcx.update(|window, cx| window.render_frame(cx));
    assert!(app.read_with(vcx, |app, _| app.frame.animation_demand.get() > 0));
    app.update(vcx, |app, _| {
        let past = quill::clock::Instant::now();
        app.stories
            .with_viewer_ui(|open| open.stealth_toast = Some(toast(past)));
    });
    let _ = frames_over(vcx, 1);
    assert!(app.read_with(vcx, |app, _| {
        app.stories.viewer_ui().stealth_toast.is_none()
    }));
}
