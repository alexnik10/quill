//! The story viewer's selector plays its reactions, a pick flies to the
//! heart, and the heart shows what was chosen.
use crate::ui::app::QuillApp;
use crate::ui::demo::{demo_file_json, demo_media_allowlist};
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use quill::premium_hub::PremiumFeature;
use quill::premium_hub::promo::{PreviewOpen, PromoFeature, PromoPage};
use quill::sticker_playback::player::DecodedFrames;
use std::sync::Arc;
use std::time::Duration;

const FIRE: &str = "\u{1f525}";
const CLIP: i32 = 7_601;
const BURST: i32 = 7_605;

fn sticker(file: i32, name: &str) -> String {
    let path = demo_media_allowlist().join(name);
    let file_json = demo_file_json(file, &path.to_string_lossy(), true);
    format!(
        r#"{{"@type":"sticker","id":"{file}","set_id":"0","width":512,"height":512,"emoji":"{FIRE}","format":{{"@type":"stickerFormatTgs"}},"full_type":{{"@type":"stickerFullTypeRegular","premium_animation":null}},"thumbnail":null,"sticker":{file_json}}}"#
    )
}

/// TDLib's `getEmojiReaction` answer for the reaction, with its stickers.
fn answer_fire(session: &mut quill::state::Session) {
    let extra = session.request(quill::state::RequestPurpose::GetEmojiReaction, None);
    session.stickers.reaction_art.asked(FIRE, extra);
    let clip = sticker(CLIP, "demo-reaction-center.tgs");
    let burst = sticker(BURST, "demo-star-burst.tgs");
    let json = format!(
        r#"{{"@type":"emojiReaction","@extra":"{}","emoji":"{FIRE}","title":"","is_active":true,"appear_animation":{clip},"select_animation":{clip},"center_animation":{clip},"around_animation":{burst}}}"#,
        extra.0
    );
    let sink: Arc<dyn quill::diagnostics::DiagnosticSink> =
        Arc::new(quill::diagnostics::MemorySink::new());
    let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
    let parsed = quill::telegram::client::copy_and_parse(&json, &seq, &sink);
    session.apply(parsed.expect("an answer"));
}

fn frames(vcx: &mut VisualTestContext) {
    for _ in 0..3 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

/// Frames until the clips asked for have opened and drawn: their workers are
/// real threads, which a busy machine runs late.
fn settle(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    for _ in 0..3 {
        frames(vcx);
        app.read_with(vcx, |app, _| app.players.stickers.settle());
        app.update(vcx, |_, cx| cx.notify());
    }
    frames(vcx);
}

/// A photo story with the selector open on one reaction that has stickers.
fn selector(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(900.)), move |window, cx| {
        let demo = ScreenshotDemo::named("ready-story-photo");
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        for file in [CLIP, BURST] {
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
        view.read(cx).players.stickers.freeze();
        // The photo's own seconds are real ones: a slow machine would move on
        // to the next story mid-test (as in `open_tests`).
        view.update(cx, |app, _| {
            app.stories.clock.freeze();
            if app.stories.playback.is_running() {
                let now = app.stories.clock.now();
                app.stories.playback.start(now);
            }
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    frames(&mut vcx);
    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        answer_fire(session);
        session.stories.available_reactions = quill::state::fetch::Fetch::Ready(vec![
            quill::telegram::envelope::StoryAvailableReactionView {
                kind: quill::telegram::envelope::StoryAvailableReactionKind::Emoji(FIRE.into()),
                needs_premium: false,
            },
        ]);
        app.toggle_story_reaction_picker(cx);
    });
    settle(&app, &mut vcx);
    (app, vcx)
}

#[gpui_kit::test]
fn a_picked_story_reaction_plays_flies_and_stands_in_for_the_heart(cx: &mut TestAppContext) {
    let (app, mut vcx) = selector(cx);
    assert!(
        vcx.debug_bounds("story-reaction-animated-0").is_some(),
        "the selector plays the reaction"
    );
    let option = vcx.debug_bounds("story-reaction-option-0").expect("cell");
    let heart = vcx.debug_bounds("story-heart").expect("heart");
    vcx.simulate_click(option.center(), Modifiers::default());
    settle(&app, &mut vcx);
    vcx.executor().advance_clock(Duration::from_millis(150));
    app.update(&mut vcx, |_, cx| cx.notify());
    settle(&app, &mut vcx);
    let flying = vcx
        .debug_bounds("story-reaction-flight")
        .expect("on its way");
    assert!(
        flying.center().y < option.center().y.max(heart.center().y),
        "{flying:?}"
    );
    vcx.executor().advance_clock(Duration::from_millis(200));
    app.update(&mut vcx, |_, cx| cx.notify());
    settle(&app, &mut vcx);
    assert!(vcx.debug_bounds("story-reaction-flight").is_none());
    assert!(
        vcx.debug_bounds("story-reaction-burst").is_some(),
        "it bursts at the heart"
    );
    // TDLib's update says what is chosen now.
    app.update(&mut vcx, |app, cx| {
        let key = app
            .stories
            .viewer
            .current()
            .map(|item| (item.chat_id.0, item.story_id))
            .expect("a story");
        let session = app.demo_session.as_mut().expect("demo session");
        let story = session.stories.stories.get_mut(&key).expect("loaded");
        story.chosen_reaction = Some(quill::telegram::envelope::StoryReaction::Emoji(FIRE.into()));
        cx.notify();
    });
    settle(&app, &mut vcx);
    assert!(vcx.debug_bounds("story-heart-reaction").is_some());
}

/// `by` of viewer time: the flight's clock and the sticker players' move
/// together, painted every 100 ms.
fn play(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, by: Duration) {
    let step = Duration::from_millis(100);
    let mut passed = Duration::ZERO;
    while passed < by {
        vcx.executor().advance_clock(step);
        app.update(vcx, |app, cx| {
            app.players.stickers.skip(step);
            cx.notify();
        });
        settle(app, vcx);
        passed += step;
    }
}

#[gpui_kit::test]
fn pointing_at_a_story_reaction_again_plays_it_again(cx: &mut TestAppContext) {
    let (app, mut vcx) = selector(cx);
    let cell = vcx.debug_bounds("story-reaction-option-0").expect("cell");
    let away = gpui_kit::point(px(5.), px(5.));
    let point_at = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext, at| {
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        app.update(vcx, |_, cx| cx.notify());
        settle(app, vcx);
    };
    point_at(&app, &mut vcx, cell.center());
    assert!(vcx.debug_bounds("story-reaction-selecting-0").is_some());
    play(&app, &mut vcx, Duration::from_millis(1300));
    assert!(
        vcx.debug_bounds("story-reaction-selecting-0").is_none(),
        "over"
    );
    point_at(&app, &mut vcx, away);
    point_at(&app, &mut vcx, cell.center());
    assert!(
        vcx.debug_bounds("story-reaction-selecting-0").is_some(),
        "it plays again"
    );
}

#[gpui_kit::test]
fn the_same_story_reaction_bursts_every_time(cx: &mut TestAppContext) {
    let (app, mut vcx) = selector(cx);
    for round in 0..2 {
        app.update(&mut vcx, |app, cx| {
            let from = gpui_kit::point(px(500.), px(400.));
            app.pick_story_reaction(FIRE, Some(from), cx);
        });
        settle(&app, &mut vcx);
        play(&app, &mut vcx, Duration::from_millis(500));
        assert!(
            vcx.debug_bounds("story-reaction-burst").is_some(),
            "burst {round}"
        );
        play(&app, &mut vcx, Duration::from_millis(1500));
        assert!(vcx.debug_bounds("story-reaction-burst").is_none(), "over");
    }
}

fn custom_option(app: &mut QuillApp, needs_premium: bool) {
    let session = app.demo_session.as_mut().expect("demo session");
    session.stories.custom_emoji_stickers.insert(
        42,
        quill::telegram::envelope::StickerItem {
            custom_emoji_id: Some(42),
            id: 42,
            set_id: 1,
            emoji: FIRE.into(),
            width: 100,
            height: 100,
            format: quill::telegram::envelope::StickerFormat::Tgs,
            file_id: quill::ids::FileId(CLIP),
            thumb_file_id: Some(quill::ids::FileId(999)),
            thumb_width: 100,
            thumb_height: 100,
            premium: None,
        },
    );
    session.stories.available_reactions = quill::state::fetch::Fetch::Ready(vec![
        quill::telegram::envelope::StoryAvailableReactionView {
            kind: quill::telegram::envelope::StoryAvailableReactionKind::CustomEmoji(42),
            needs_premium,
        },
    ]);
}

#[gpui_kit::test]
fn an_animated_custom_emoji_plays_in_the_story_selector(cx: &mut TestAppContext) {
    let (app, mut vcx) = selector(cx);
    app.update(&mut vcx, |app, cx| {
        custom_option(app, false);
        cx.notify();
    });
    settle(&app, &mut vcx);
    assert!(vcx.debug_bounds("story-reaction-animated-0").is_some());
}

#[gpui_kit::test]
fn a_locked_custom_emoji_opens_premium_and_does_not_fly(cx: &mut TestAppContext) {
    let (app, mut vcx) = selector(cx);
    app.update(&mut vcx, |app, cx| {
        custom_option(app, true);
        let session = app.demo_session.as_mut().expect("demo session");
        session.payments.premium_option = Some(false);
        app.pick_story_custom_emoji_reaction(42, Some(gpui_kit::point(px(500.), px(400.))), cx);
        assert!(app.stories.reaction_fx.flight.is_none(), "nothing flies");
        assert_eq!(
            app.session().map(|s| s.payments.hub.promo_page()),
            Some(PromoPage::Preview {
                feature: PromoFeature::Premium(PremiumFeature::UniqueReactions),
                opened: PreviewOpen::Box,
            })
        );
    });
}

#[gpui_kit::test]
fn a_story_reaction_that_was_not_sent_does_not_fly(cx: &mut TestAppContext) {
    let (app, mut vcx) = selector(cx);
    // A live driver that does not know the story refuses to send.
    let sink: Arc<dyn quill::diagnostics::DiagnosticSink> =
        Arc::new(quill::diagnostics::MemorySink::new());
    let dir = quill::scratch::unique_dir("quill-story-refused");
    let credentials = quill::credentials::TelegramCredentials {
        api_id: 99,
        api_hash: "unit-test-hash-not-for-network".into(),
    };
    let prepared = quill::connect::prepare_connect(
        &dir,
        quill::ids::AccountKey::primary(),
        &quill::platform::MemorySecretStore::new(),
        &credentials,
    )
    .expect("prepare");
    let (live, _answers) =
        quill::connect::LiveConnect::stub(credentials, prepared, sink).expect("stub");
    app.update(&mut vcx, |app, cx| {
        app.live = Some(live);
        app.pick_story_reaction(FIRE, Some(gpui_kit::point(px(500.), px(400.))), cx);
        assert!(app.stories.reaction_fx.flight.is_none(), "nothing flies");
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// The label of the node holding the keyboard focus.
fn focused_label(vcx: &mut VisualTestContext) -> Option<String> {
    vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        let tree = window.a11y_tree_snapshot()?;
        let node = tree.nodes.iter().find(|node| Some(node.id) == tree.focus)?;
        node.label.clone()
    })
}

#[gpui_kit::test]
fn the_chosen_story_reaction_is_removed_by_keyboard(cx: &mut TestAppContext) {
    cx.update(crate::ui::keybindings::bind_keys);
    let (app, mut vcx) = selector(cx);
    app.update(&mut vcx, |app, cx| {
        app.toggle_story_reaction_picker(cx);
        let key = app
            .stories
            .viewer
            .current()
            .map(|item| (item.chat_id.0, item.story_id))
            .expect("a story");
        let session = app.demo_session.as_mut().expect("demo session");
        let story = session.stories.stories.get_mut(&key).expect("loaded");
        story.chosen_reaction = Some(quill::telegram::envelope::StoryReaction::Emoji(FIRE.into()));
        cx.notify();
    });
    settle(&app, &mut vcx);
    let react = quill::lang::tr(quill::lang::keys::Q_MEDIA_REACT).to_string();
    let reached = (0..60).any(|_| {
        vcx.simulate_keystrokes("tab");
        frames(&mut vcx);
        focused_label(&mut vcx).as_deref() == Some(react.as_str())
    });
    assert!(reached, "Tab reaches the chosen reaction");
    app.update(&mut vcx, |app, _| {
        app.set_note(StatusNote::silent("untouched"))
    });
    vcx.simulate_keystrokes("enter");
    // A keyboard click lands on the key coming up.
    vcx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse("enter").expect("a key"),
    });
    settle(&app, &mut vcx);
    let removed = quill::lang::tr(quill::lang::keys::Q_MEDIA_DEMO_SETSTORYREACTION_RUNS_WITH_LIVE);
    app.read_with(&vcx, |app, _| {
        assert_eq!(app.screen.connection.note().text(), removed.to_string());
    });
}

#[gpui_kit::test]
fn a_story_flight_ends_with_the_viewer_and_without_focus(cx: &mut TestAppContext) {
    let (app, mut vcx) = selector(cx);
    let pick = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.update(vcx, |app, cx| {
            let from = gpui_kit::point(px(500.), px(400.));
            app.pick_story_reaction(FIRE, Some(from), cx);
        });
        settle(app, vcx);
    };
    pick(&app, &mut vcx);
    vcx.deactivate_window();
    app.update(&mut vcx, |_, cx| cx.notify());
    settle(&app, &mut vcx);
    assert!(
        vcx.debug_bounds("story-reaction-flight").is_none(),
        "unfocused"
    );
    app.read_with(&vcx, |app, _| {
        assert!(app.stories.reaction_fx.flight.is_none());
    });
    vcx.update(|window, _| window.activate_window());
    settle(&app, &mut vcx);
    pick(&app, &mut vcx);
    app.update(&mut vcx, |app, cx| {
        app.close_story_viewer(cx);
        assert!(app.stories.reaction_fx.flight.is_none(), "closed");
        assert!(app.stories.reaction_fx.heart.get().is_none());
    });
}

#[gpui_kit::test]
fn a_story_reaction_left_halfway_still_plays_on_the_next_visit(cx: &mut TestAppContext) {
    let (app, mut vcx) = selector(cx);
    let cell = vcx.debug_bounds("story-reaction-option-0").expect("cell");
    let point_at = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext, at| {
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        app.update(vcx, |_, cx| cx.notify());
        settle(app, vcx);
    };
    point_at(&app, &mut vcx, cell.center());
    play(&app, &mut vcx, Duration::from_millis(500));
    point_at(&app, &mut vcx, gpui_kit::point(px(5.), px(5.)));
    // It runs out with only the frame clock drawing it.
    for _ in 0..15 {
        app.read_with(&vcx, |app, _| {
            app.players.stickers.skip(Duration::from_millis(100));
            app.players.stickers.settle();
        });
        vcx.executor().advance_clock(Duration::from_millis(100));
        vcx.run_until_parked();
    }
    point_at(&app, &mut vcx, cell.center());
    assert!(
        vcx.debug_bounds("story-reaction-selecting-0").is_some(),
        "it plays again"
    );
}

/// Telegram Desktop paints the strip's still pictures with motion off.
#[gpui_kit::test]
fn a_story_reaction_rests_on_its_picture_with_motion_off(cx: &mut TestAppContext) {
    let (app, mut vcx) = selector(cx);
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    app.update(&mut vcx, |_, cx| cx.notify());
    settle(&app, &mut vcx);
    assert!(vcx.debug_bounds("story-reaction-animated-0").is_none());
    assert!(vcx.debug_bounds("story-reaction-still-\u{1f525}").is_some());
}
