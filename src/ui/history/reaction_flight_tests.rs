//! UI tests of a picked reaction flying to its chip, on the same demo.

use super::reaction_chip_art::reaction_head;
use super::reaction_chip_tests::{bounds, open, open_with, settle};
use crate::ui::app::QuillApp;
use crate::ui::frame_clock::frames_over;
use crate::ui::menu_states::MessageMenuState;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, point, px};
use quill::ids::{ChatId, FileId, MessageId};
use quill::state::ReactionChoice;
use quill::telegram::envelope::{MessageContent, PhotoContent, PhotoSizeView};
use std::time::Duration;

const CHAT: ChatId = ChatId(11);
const PHOTO: i64 = 9_700;
const COUNTS: i64 = 9_603;
const CENTER_FILE: i32 = 7_601;

fn pick_thumb(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        app.pick_reaction(
            CHAT,
            MessageId(COUNTS),
            ReactionChoice::Emoji("👍".into()),
            point(px(700.), px(300.)),
            cx,
        );
    });
    settle(app, vcx);
}

fn started(app: &Entity<QuillApp>, vcx: &VisualTestContext) -> bool {
    app.read_with(vcx, |app, _| {
        app.players
            .stickers
            .head_progress(reaction_head(CHAT, MessageId(COUNTS), "👍", 1), CENTER_FILE)
            .is_some()
    })
}

fn advance(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, by: u64) {
    vcx.executor().advance_clock(Duration::from_millis(by));
    app.update(vcx, |_, cx| cx.notify());
    settle(app, vcx);
}

#[gpui_kit::test]
fn a_picked_reaction_flies_to_its_chip_and_then_plays(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|window, _| window.activate_window());
    pick_thumb(&app, &mut vcx);
    let chip = bounds(&mut vcx, "reaction-chip-9603-0").expect("the chip");
    let leaving = bounds(&mut vcx, "reaction-flight").expect("in the air");
    assert!(
        leaving.center().x > chip.center().x,
        "from where it was picked"
    );
    assert!(!started(&app, &vcx), "the chip waits");
    advance(&app, &mut vcx, 150);
    let midway = bounds(&mut vcx, "reaction-flight").expect("still flying");
    assert!(midway.center().x < leaving.center().x);
    advance(&app, &mut vcx, 200);
    assert!(bounds(&mut vcx, "reaction-flight").is_none(), "landed");
    assert!(started(&app, &vcx), "and plays");
}

#[gpui_kit::test]
fn a_click_in_the_menu_strip_starts_the_flight(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            if let Some(session) = app.demo_session.as_mut() {
                crate::ui::demos::reaction_fixtures::seed_reaction_options(
                    session,
                    CHAT,
                    MessageId(COUNTS),
                );
            }
            app.open_message_menu(
                MessageMenuState {
                    chat_id: CHAT,
                    message_id: MessageId(COUNTS),
                    position: point(px(500.), px(300.)),
                },
                window,
                cx,
            );
        });
    });
    vcx.update(|window, _| window.activate_window());
    settle(&app, &mut vcx);
    // The second quick reaction is 👍.
    vcx.update(|window, cx| window.click("reaction-strip-1", cx));
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-flight").is_some());
}

#[gpui_kit::test]
fn under_reduced_motion_nothing_flies(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    pick_thumb(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-flight").is_none());
}

#[gpui_kit::test]
fn a_flight_leaves_the_history_alone(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    vcx.update(|window, _| window.activate_window());
    pick_thumb(&app, &mut vcx);
    let _ = crate::ui::frame_clock::take_slice_renders();
    for _ in 0..8 {
        vcx.executor().advance_clock(Duration::from_millis(30));
        vcx.run_until_parked();
        vcx.update(|window, cx| window.simulate_next_frame(cx));
        vcx.run_until_parked();
    }
    let drawn = crate::ui::frame_clock::take_slice_renders();
    let history = drawn.get("conversation").copied().unwrap_or(0);
    // At most the one redraw that hands over to the chip.
    assert!(history <= 2, "{drawn:?}");
    assert!(
        drawn.get("app").copied().unwrap_or(0) > 4,
        "it moved: {drawn:?}"
    );
}

/// The flight is painted above the media viewer, so it lands there too,
/// moved on by the frame clock alone.
#[gpui_kit::test]
fn a_flight_over_the_media_viewer_lands(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    vcx.update(|window, _| window.activate_window());
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let history = session.histories.get_mut(&CHAT.0).expect("history");
        let mut message = history.messages.get(&COUNTS).expect("a message").clone();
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
        app.open_media_viewer(CHAT, MessageId(PHOTO), cx);
    });
    settle(&app, vcx);
    let _ = frames_over(vcx, 20);
    assert!(app.read_with(vcx, |app, _| app.viewer.state.is_open()));
    pick_thumb(&app, vcx);
    assert!(bounds(vcx, "reaction-flight").is_some(), "in the air");
    // The viewer's wall-clock fade asks for frames of its own here, so look
    // at what the frame clock was asked: the flight's 60 a second.
    app.update(vcx, |app, cx| {
        app.frame.animation_demand.set(0);
        cx.notify();
    });
    vcx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        app.read_with(vcx, |app, _| app.frame.animation_demand.get()),
        60
    );
    advance(&app, vcx, 350);
    assert!(bounds(vcx, "reaction-flight").is_none(), "landed");
}
