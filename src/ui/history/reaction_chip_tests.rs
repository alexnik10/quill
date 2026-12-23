//! UI tests on the `ready-reaction-chips` demo: chips take Telegram
//! Desktop's sizes, an added reaction plays once, a custom emoji loops, and
//! only photos that overlap are ringed. The sticker player's clock stands
//! still and moves only when a test moves it.

use super::reaction_chip_art::reaction_head;
use crate::ui::app::QuillApp;
use crate::ui::frame_clock::frames_over;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use quill::ids::{ChatId, MessageId};
use quill::state::ReactionChoice;
use quill::sticker_playback::player::DecodedFrames;
use std::sync::Arc;
use std::time::Duration;

const CHAT: ChatId = ChatId(11);
/// `demos/reaction_chips.rs`: ✍ chosen with my photo, a custom emoji with
/// two photos, counts with the Star, and chips under a sticker.
const MINE: i64 = 9_601;
const CUSTOM: i64 = 9_602;
const COUNTS: i64 = 9_603;
const CENTER_FILE: i32 = 7_601;
const CUSTOM_FILE: i32 = 7_602;
const CUSTOM_ID: i64 = 8_901;

pub(super) fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

pub(super) fn settle(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    for _ in 0..3 {
        frames(vcx);
        app.read_with(vcx, |app, _| app.players.stickers.settle());
        app.update(vcx, |_, cx| cx.notify());
    }
    frames(vcx);
}

pub(super) fn open(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    open_with(cx, false)
}

/// `ticking`: the clips follow the executor's clock, which the frame ticks
/// run on, instead of standing still.
pub(super) fn open_with(
    cx: &mut TestAppContext,
    ticking: bool,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-reaction-chips");
    let handle = cx.open_window(size(px(1000.), px(900.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        // One-second clips.
        for file in [CENTER_FILE, CUSTOM_FILE, 7_603, 7_605, 7_606, 7_607] {
            view.read(cx).players.stickers.set_fixture(
                file,
                Arc::new(|edge| DecodedFrames {
                    frames: (0..30u8)
                        .map(|i| vec![i; (edge as usize).pow(2) * 4])
                        .collect(),
                    fps: 30.0,
                }),
            );
        }
        if ticking {
            view.read(cx)
                .players
                .stickers
                .follow(cx.background_executor().clone());
        } else {
            view.read(cx).players.stickers.freeze();
        }
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    // In focus, as a window a reaction is picked in: what bursts out of a
    // chip ends at once in one that is not.
    vcx.update(|window, _| window.activate_window());
    settle(&app, &mut vcx);
    (app, vcx)
}

pub(super) fn play_for(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, by: Duration) {
    let step = Duration::from_millis(50);
    let mut left = by;
    while !left.is_zero() {
        let now = step.min(left);
        app.read_with(vcx, |app, _| app.players.stickers.skip(now));
        app.update(vcx, |_, cx| cx.notify());
        settle(app, vcx);
        left -= now;
    }
}

pub(super) fn bounds(vcx: &mut VisualTestContext, name: &'static str) -> Option<Bounds<Pixels>> {
    vcx.debug_bounds(name)
}

fn square(side: f32, bounds: Option<Bounds<Pixels>>) {
    let bounds = bounds.expect("drawn");
    assert_eq!(
        (bounds.size.width, bounds.size.height),
        (px(side), px(side))
    );
}

/// The frame `head` of the standard reaction's clip is at, `None` before
/// it started.
fn position(
    app: &Entity<QuillApp>,
    vcx: &VisualTestContext,
    message: i64,
    emoji: &str,
    generation: u32,
) -> Option<(Duration, Duration)> {
    app.read_with(vcx, |app, _| {
        app.players.stickers.head_progress(
            reaction_head(CHAT, MessageId(message), emoji, generation),
            CENTER_FILE,
        )
    })
}

pub(super) fn add_thumb(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        app.toggle_reaction(
            CHAT,
            MessageId(COUNTS),
            ReactionChoice::Emoji("👍".into()),
            cx,
        );
    });
    settle(app, vcx);
}

#[gpui_kit::test]
fn chips_take_telegram_desktop_sizes(cx: &mut TestAppContext) {
    let (_app, mut vcx) = open(cx);
    // 22px high around an 18px place for the glyph, which the center
    // animation overdraws at 32px and a custom emoji at 20px.
    let chip = bounds(&mut vcx, "reaction-chip-9601-0").expect("the chip");
    assert_eq!(chip.size.height, px(22.));
    assert_eq!(chip.size.width, px(45.));
    let art = bounds(&mut vcx, "reaction-art-9601-0").expect("the center animation");
    square(32., Some(art));
    assert_eq!(art.center().y, chip.center().y);
    square(20., bounds(&mut vcx, "reaction-art-9602-0"));
    square(20., bounds(&mut vcx, "reaction-userpics-9601-0-face-0"));
}

#[gpui_kit::test]
fn only_photos_that_overlap_are_ringed(cx: &mut TestAppContext) {
    let (_app, mut vcx) = open(cx);
    let one = bounds(&mut vcx, "reaction-userpics-9601-0").expect("one photo");
    assert_eq!(one.size.width, px(20.));
    assert!(bounds(&mut vcx, "reaction-userpics-9601-0-ring-0").is_none());
    // Two photos, 7px under each other; the ring is the first one's.
    let two = bounds(&mut vcx, "reaction-userpics-9602-0").expect("two photos");
    assert_eq!(two.size.width, px(33.));
    square(22., bounds(&mut vcx, "reaction-userpics-9602-0-ring-0"));
    assert!(bounds(&mut vcx, "reaction-userpics-9602-0-ring-1").is_none());
}

#[gpui_kit::test]
fn an_added_reaction_plays_once_and_rests(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    assert_eq!(
        position(&app, &vcx, COUNTS, "👍", 1),
        None,
        "a reaction that was there stays still"
    );
    add_thumb(&app, &mut vcx);
    let (at, total) = position(&app, &vcx, COUNTS, "👍", 1).expect("it started");
    assert!(at < total);
    play_for(&app, &mut vcx, Duration::from_millis(500));
    let (later, _) = position(&app, &vcx, COUNTS, "👍", 1).expect("playing");
    assert!(later > at, "it moves");
    play_for(&app, &mut vcx, Duration::from_millis(1000));
    let (end, total) = position(&app, &vcx, COUNTS, "👍", 1).expect("held");
    assert!(end >= total, "once through, then at rest");
}

#[gpui_kit::test]
fn a_reaction_from_someone_else_plays_when_it_arrives_unread(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    app.update(&mut vcx, |app, cx| {
        let sink: Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let json = r#"{"@type":"updateMessageUnreadReactions","chat_id":11,"message_id":9601,"unread_reactions":[{"@type":"unreadReaction","type":{"@type":"reactionTypeEmoji","emoji":"✍"},"sender_id":{"@type":"messageSenderUser","user_id":11},"is_big":false}],"unread_reaction_count":1}"#;
        let update = quill::telegram::client::copy_and_parse(json, &app.demo_ui.seq, &sink)
            .expect("parses");
        app.demo_session.as_mut().expect("demo").apply(update);
        cx.notify();
    });
    settle(&app, &mut vcx);
    assert!(position(&app, &vcx, MINE, "✍", 1).is_some());
}

#[gpui_kit::test]
fn a_custom_emoji_loops(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let head = crate::ui::sticker_player::HeadId::of(
        crate::ui::sticker_player::Part::Chat,
        ("reaction-emoji", CUSTOM_ID),
    );
    let at = |app: &Entity<QuillApp>, vcx: &VisualTestContext| {
        app.read_with(vcx, |app, _| {
            app.players.stickers.head_progress(head, CUSTOM_FILE)
        })
        .expect("playing")
        .0
    };
    let start = at(&app, &vcx);
    play_for(&app, &mut vcx, Duration::from_millis(500));
    assert_ne!(at(&app, &vcx), start, "it moves without anything added");
    play_for(&app, &mut vcx, Duration::from_millis(1000));
    let past = at(&app, &vcx);
    play_for(&app, &mut vcx, Duration::from_millis(300));
    assert_ne!(at(&app, &vcx), past, "and goes on past one run");
}

#[gpui_kit::test]
fn a_playing_chip_leaves_the_history_alone(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    add_thumb(&app, &mut vcx);
    for _ in 0..3 {
        vcx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        vcx.run_until_parked();
    }
    let drawn = frames_over(&mut vcx, 1);
    assert!(
        drawn.get("animation layer").is_some_and(|&draws| draws > 5),
        "it plays: {drawn:?}"
    );
    assert_eq!(drawn.get("conversation"), None, "{drawn:?}");
}

#[gpui_kit::test]
fn reduced_motion_keeps_chips_still(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    add_thumb(&app, &mut vcx);
    assert_eq!(position(&app, &vcx, COUNTS, "👍", 1), None);
    assert!(
        bounds(&mut vcx, "reaction-art-9603-1").is_some(),
        "still drawn"
    );
}

#[gpui_kit::test]
fn a_still_custom_emoji_is_decoded_at_the_chip_size(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    // A static custom emoji: its file is far larger than the 20px chip.
    app.update(&mut vcx, |app, cx| {
        let sticker = app
            .demo_session
            .as_mut()
            .expect("demo")
            .stickers
            .emoji
            .custom_emoji_stickers
            .iter()
            .find(|item| item.custom_emoji_id == Some(CUSTOM_ID))
            .cloned()
            .expect("the demo custom emoji");
        let mut still = sticker;
        still.format = quill::telegram::envelope::StickerFormat::Webp;
        app.demo_session
            .as_mut()
            .expect("demo")
            .stickers
            .emoji
            .custom_emoji_stickers
            .update(|list| {
                list.retain(|item| item.custom_emoji_id != Some(CUSTOM_ID));
                list.push(still);
            });
        cx.notify();
    });
    app.update(&mut vcx, |app, cx| {
        let path = crate::ui::demo::demo_media_allowlist().join("demo-thumb.png");
        let json = format!(
            r#"{{"@type":"updateFile","file":{}}}"#,
            crate::ui::demo::demo_file_json(CUSTOM_FILE, &path.to_string_lossy(), true)
        );
        let sink: Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let update = quill::telegram::client::copy_and_parse(&json, &app.demo_ui.seq, &sink)
            .expect("parses");
        app.demo_session.as_mut().expect("demo").apply(update);
        cx.notify();
    });
    settle(&app, &mut vcx);
    let images = app
        .read_with(&vcx, |app, _| app.slices.image_cache())
        .expect("the window's cache");
    let loaded = images.read_with(&vcx, |images, _| images.loaded_images());
    let tallest = loaded
        .iter()
        .map(|image| i32::from(image.size(0).height))
        .max();
    // Photos and the custom emoji: 20px each, at the window's scale.
    let edge = (20. * vcx.update(|window, _| window.scale_factor())) as i32;
    assert!(
        tallest.is_some_and(|tallest| tallest <= edge + edge / 4),
        "{tallest:?} for a {edge}px box"
    );
}

/// Keep only `ids` in the chat, so nothing else on screen animates.
pub(super) fn only(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, ids: &[i64]) {
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        if let Some(history) = session.histories.get_mut(&CHAT.0) {
            history.messages.retain(|id, _| ids.contains(id));
        }
        cx.notify();
    });
}

/// Draws of the animation layer over a second in an active window, once
/// the chips have had time to come to rest.
pub(super) fn layer_draws_at_rest(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> u32 {
    vcx.update(|window, _| window.activate_window());
    settle(app, vcx);
    let _ = frames_over(vcx, 1);
    settle(app, vcx);
    frames_over(vcx, 1)
        .get("animation layer")
        .copied()
        .unwrap_or(0)
}

#[gpui_kit::test]
fn a_standard_chip_at_rest_draws_nothing_on_ticks(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[MINE, COUNTS]);
    assert_eq!(layer_draws_at_rest(&app, &mut vcx), 0);
    assert!(bounds(&mut vcx, "reaction-art-9601-0").is_some());
}

#[gpui_kit::test]
fn under_reduced_motion_no_chip_draws_on_ticks(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[MINE, CUSTOM, COUNTS]);
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    assert_eq!(layer_draws_at_rest(&app, &mut vcx), 0);
    for name in ["reaction-art-9601-0", "reaction-art-9602-0"] {
        assert!(bounds(&mut vcx, name).is_some(), "{name} still drawn");
    }
}

#[gpui_kit::test]
fn with_animated_emoji_off_no_chip_draws_on_ticks(cx: &mut TestAppContext) {
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = open_with(cx, true);
    only(&app, &mut vcx, &[MINE, CUSTOM, COUNTS]);
    quill::power_saving::set(quill::power_saving::Flag::EmojiChat.bit());
    assert_eq!(layer_draws_at_rest(&app, &mut vcx), 0);
    for name in ["reaction-art-9601-0", "reaction-art-9602-0"] {
        assert!(bounds(&mut vcx, name).is_some(), "{name} still drawn");
    }
}

fn open_in_main(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, chat: ChatId) {
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| app.select_listed_chat(chat, window, cx));
    });
}

/// Leave the chat for long enough that every clip closes.
fn leave_until_the_clips_close(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    open_in_main(app, vcx, ChatId(12));
    settle(app, vcx);
    assert!(bounds(vcx, "reaction-art-9601-0").is_none(), "left");
    for _ in 0..8 {
        app.read_with(vcx, |app, _| {
            app.players.stickers.skip(Duration::from_secs(1));
        });
        vcx.executor().advance_clock(Duration::from_secs(1));
        frames(vcx);
    }
    let open = app.read_with(vcx, |app, _| app.players.stickers.engine().stats().clips);
    assert_eq!(open, 0, "every clip closed");
}

#[gpui_kit::test]
fn a_reopened_chat_shows_the_art_in_its_first_frame(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    leave_until_the_clips_close(&app, &mut vcx);
    // No clip can open again: only what was kept can be drawn.
    app.read_with(&vcx, |app, _| {
        for file in [CENTER_FILE, CUSTOM_FILE] {
            app.players.stickers.set_fixture(
                file,
                Arc::new(|_| DecodedFrames {
                    frames: Vec::new(),
                    fps: 30.0,
                }),
            );
        }
    });
    open_in_main(&app, &mut vcx, CHAT);
    vcx.update(|window, cx| window.render_frame(cx));
    for name in ["reaction-art-9601-0", "reaction-art-9602-0"] {
        assert!(bounds(&mut vcx, name).is_some(), "{name}");
    }
}

#[gpui_kit::test]
fn a_play_seen_once_does_not_run_again_when_the_chat_reopens(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    // The one frame the add draws starts the play, and nothing builds the
    // row again before the chat is left.
    app.update(&mut vcx, |app, cx| {
        app.toggle_reaction(
            CHAT,
            MessageId(COUNTS),
            ReactionChoice::Emoji("👍".into()),
            cx,
        );
    });
    vcx.run_until_parked();
    assert!(position(&app, &vcx, COUNTS, "👍", 1).is_some(), "started");
    leave_until_the_clips_close(&app, &mut vcx);
    open_in_main(&app, &mut vcx, CHAT);
    settle(&app, &mut vcx);
    assert_eq!(position(&app, &vcx, COUNTS, "👍", 1), None);
}

#[gpui_kit::test]
fn another_sizes_picture_is_not_kept_while_a_clip_opens(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    // The same head at two sizes, as when a window moves to a display of
    // another scale.
    let still = |vcx: &mut VisualTestContext, side: f32| {
        app.update(vcx, |app, cx| {
            let head = crate::ui::sticker_player::HeadId::of(
                crate::ui::sticker_player::Part::Chat,
                "still-test",
            );
            let ask = crate::ui::sticker_player::ViewAsk::sticker(
                quill::ids::FileId(CENTER_FILE),
                quill::telegram::envelope::StickerFormat::Tgs,
                head,
                quill::sticker_playback::player::PlayMode::At(Duration::ZERO),
                side,
            );
            app.sticker_still(ask, cx)
        })
    };
    let _ = still(&mut vcx, 32.);
    settle(&app, &mut vcx);
    let small = still(&mut vcx, 32.).expect("drawn");
    // The other size stays opening until the test lets it go.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = std::sync::Mutex::new(held);
    app.read_with(&vcx, |app, _| {
        app.players.stickers.set_fixture(
            CENTER_FILE,
            Arc::new(move |edge| {
                if let Ok(held) = held.lock() {
                    let _ = held.recv();
                }
                DecodedFrames {
                    frames: vec![vec![7; (edge as usize).pow(2) * 4]],
                    fps: 30.0,
                }
            }),
        );
    });
    let early = still(&mut vcx, 48.);
    drop(release);
    assert!(early.is_none(), "the other size's picture");
    settle(&app, &mut vcx);
    let large = still(&mut vcx, 48.).expect("drawn");
    assert!(large.size(0).width > small.size(0).width);
}

/// From 10 000 a chip writes the count short (Telegram Desktop
/// `FormatCountToShort`): "1.2M" takes no more room than "9999".
#[gpui_kit::test]
fn a_large_count_is_drawn_short(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    let mut width_at = |count: i32| {
        app.update(vcx, |app, cx| {
            let session = app.demo_session.as_mut().expect("demo session");
            let message = session
                .histories
                .get_mut(&CHAT.0)
                .and_then(|history| history.messages.get_mut(&COUNTS))
                .expect("the message with counts");
            let reactions = message
                .interaction_info
                .as_mut()
                .and_then(|info| info.reactions.as_mut())
                .expect("reactions");
            for chip in &mut reactions.reactions {
                chip.total_count = count;
            }
            app.history.rows.clear();
            cx.notify();
        });
        settle(&app, vcx);
        let mut first = |name| bounds(vcx, name).map(|chip| chip.size.width);
        (
            first("reaction-chip-9603-0"),
            first("paid-reaction-chip-9603"),
        )
    };
    let (four, paid_four) = width_at(9_999);
    let (million, paid_million) = width_at(1_234_567);
    assert!(million.is_some() && million <= four, "{million:?} {four:?}");
    assert!(
        paid_million.is_some() && paid_million <= paid_four,
        "{paid_million:?} {paid_four:?}"
    );
}
