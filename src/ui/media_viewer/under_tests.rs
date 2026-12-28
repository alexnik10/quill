//! What the window builds itself, outside the slices, asks for no ticks
//! once the viewer has faded in over it; the viewer's own content still
//! does. Over the forum demo; nothing reaches Telegram.

use crate::ui::app::QuillApp;
use crate::ui::frame_clock::frames_over;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Entity, TestAppContext, VisualTestContext, point, px, size,
};
use quill::ids::{ChatId, FileId, MessageId};
use quill::sticker_playback::player::DecodedFrames;
use quill::telegram::envelope::{
    MessageContent, MessageSelfDestruct, PhotoContent, PhotoSizeView, SelfDestructClock,
    SelfDestructKind, StickerFormat, StickerItem,
};
use std::collections::BTreeMap;
use std::sync::Arc;

const FORUM: ChatId = ChatId(16);
const PHOTO: i64 = 900;
const ICON_FILE: i32 = 44;
const ICON_EMOJI: i64 = 7_700;

fn count(drawn: &BTreeMap<&'static str, u32>, kind: &str) -> u32 {
    drawn.get(kind).copied().unwrap_or(0)
}

/// The forum's topics beside an active 1100 × 800 window, one with an
/// animated icon and an animated emoji in its preview.
fn open(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-forum-topics");
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        view.read(cx)
            .players
            .stickers
            .follow(cx.background_executor().clone());
        view.read(cx).players.stickers.set_fixture(
            ICON_FILE,
            Arc::new(|edge| DecodedFrames {
                frames: (0..30u8)
                    .map(|i| vec![i; (edge as usize).pow(2) * 4])
                    .collect(),
                fps: 30.0,
            }),
        );
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    app.update(&mut vcx, |app, cx| {
        let path = crate::ui::demo::demo_media_allowlist().join("demo-sticker.tgs");
        let file = crate::ui::demo::demo_file_json(ICON_FILE, &path.to_string_lossy(), true);
        let file = format!(r#"{{"@type":"updateFile","file":{file}}}"#);
        let session = app.demo_session.as_mut().expect("demo session");
        let sink: Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        app.demo_ui
            .seq
            .store(session.last_seq, std::sync::atomic::Ordering::SeqCst);
        if let Some(owned) = quill::telegram::client::copy_and_parse(&file, &app.demo_ui.seq, &sink)
        {
            session.apply(owned);
        }
        session
            .stickers
            .emoji
            .custom_emoji_stickers
            .push(StickerItem {
                custom_emoji_id: Some(ICON_EMOJI),
                id: ICON_EMOJI,
                set_id: 77,
                emoji: "😀".into(),
                width: 100,
                height: 100,
                format: StickerFormat::Tgs,
                file_id: FileId(ICON_FILE),
                thumb_file_id: None,
                thumb_width: 0,
                thumb_height: 0,
                premium: None,
            });
        let mut topics = session
            .threads
            .forum_topics
            .get(&FORUM.0)
            .cloned()
            .expect("topics");
        for topic in &mut topics {
            topic.icon_custom_emoji_id = ICON_EMOJI;
            if let Some(last) = topic.last_message.as_mut() {
                last.style.entities.push(quill::text::TextEntity {
                    utf8_start: 0,
                    utf8_end: 1,
                    kind: quill::text::TextEntityKind::CustomEmoji {
                        custom_emoji_id: ICON_EMOJI,
                    },
                });
            }
        }
        session.threads.forum_topics.insert(FORUM.0, topics);
        cx.notify();
    });
    for _ in 0..4 {
        vcx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        vcx.run_until_parked();
        app.read_with(&vcx, |app, _| app.players.stickers.settle());
        app.update(&mut vcx, |_, cx| cx.notify());
    }
    vcx.run_until_parked();
    (app, vcx)
}

/// A photo in chat 11; `timed` gives it a countdown ring.
fn add_photo(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, timed: bool) {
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
            is_secret: timed,
            has_spoiler: false,
            has_stickers: false,
            minithumbnail: None,
        });
        if timed {
            message.self_destruct = Some(MessageSelfDestruct {
                kind: SelfDestructKind::Timer { secs: 600 },
                clock: SelfDestructClock::from_ms(600_000, quill::state::unix_ms_now()),
            });
        }
        history.messages.insert(PHOTO, message);
        cx.notify();
    });
}

/// Open the viewer in `window`'s state and let the fade and the one-off
/// redraws after it pass.
fn open_viewer(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, window: Option<ChatId>) {
    app.update(vcx, |app, cx| {
        app.in_window_scope(window, cx, |app, cx| {
            app.open_media_viewer(ChatId(11), MessageId(PHOTO), cx);
        });
    });
    vcx.run_until_parked();
    let _ = frames_over(vcx, 20);
}

fn close_viewer(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, window: Option<ChatId>) {
    app.update(vcx, |app, cx| {
        app.in_window_scope(window, cx, |app, cx| app.close_media_viewer(cx));
    });
    vcx.run_until_parked();
}

/// A chat window of the forum over the whole main window.
fn open_forum_window(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1100.), px(800.)));
    app.update_in(vcx, |app, window, cx| {
        app.open_chat_window_at(FORUM, Some(bounds), window, cx);
    });
    vcx.run_until_parked();
    let _ = frames_over(vcx, 2);
}

#[gpui_kit::test]
fn animated_topics_hold_still_behind_the_viewer(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    let playing = frames_over(vcx, 2);
    assert!(count(&playing, "app") > 10, "the icons play: {playing:?}");
    add_photo(&app, vcx, false);
    open_viewer(&app, vcx, None);
    let hidden = frames_over(vcx, 2);
    assert_eq!(hidden, BTreeMap::new(), "nothing draws");
    close_viewer(&app, vcx, None);
    let back = frames_over(vcx, 2);
    assert!(count(&back, "app") > 10, "they play again: {back:?}");
}

#[gpui_kit::test]
fn a_chat_windows_animated_topics_hold_still_behind_its_viewer(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    add_photo(&app, vcx, false);
    open_forum_window(&app, vcx);
    let playing = frames_over(vcx, 2);
    let total = |drawn: &BTreeMap<&'static str, u32>| drawn.values().sum::<u32>();
    assert!(total(&playing) > 10, "the icons play: {playing:?}");
    open_viewer(&app, vcx, Some(FORUM));
    let hidden = frames_over(vcx, 2);
    assert_eq!(hidden, BTreeMap::new(), "nothing draws");
    close_viewer(&app, vcx, Some(FORUM));
    let back = frames_over(vcx, 2);
    assert!(total(&back) > 10, "they play again: {back:?}");
}

/// The countdown ring is the viewer's own: it moves over a still window.
#[gpui_kit::test]
fn the_viewers_countdown_ring_moves(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    add_photo(&app, vcx, true);
    open_viewer(&app, vcx, None);
    let ringing = frames_over(vcx, 2);
    assert!(count(&ringing, "viewer-chrome") > 10, "{ringing:?}");
    assert_eq!(count(&ringing, "sidebar"), 0, "{ringing:?}");
}

#[gpui_kit::test]
fn a_chat_window_viewers_countdown_ring_moves(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    add_photo(&app, vcx, true);
    open_forum_window(&app, vcx);
    open_viewer(&app, vcx, Some(FORUM));
    let ringing = frames_over(vcx, 2);
    let total: u32 = ringing.values().sum();
    assert!(total > 10, "{ringing:?}");
}
