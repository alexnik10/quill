//! Settings, "Quick reaction": Premium accounts can pick a custom emoji.
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;

use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use quill::ids::{ChatId, MessageId};
use quill::settings_catalog::Page;
use quill::state::ReactionChoice;

fn frames(vcx: &mut VisualTestContext) {
    for _ in 0..3 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

/// Settings, Chats, with installed custom emoji packs.
fn settings(cx: &mut TestAppContext, premium: bool) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(2400.)), move |window, cx| {
        let demo = ScreenshotDemo::named("ready-chats");
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.payments.premium_option = Some(premium);
        // One installed pack with its sticker, as TDLib brings them.
        let sticker = quill::telegram::envelope::StickerItem {
            custom_emoji_id: Some(10),
            id: 10,
            set_id: 1,
            emoji: "\u{1f600}".into(),
            width: 100,
            height: 100,
            format: quill::telegram::envelope::StickerFormat::Webp,
            file_id: quill::ids::FileId(0),
            thumb_file_id: None,
            thumb_width: 0,
            thumb_height: 0,
            premium: None,
        };
        session.stickers.emoji.lists.installed.succeed(vec![
            quill::telegram::envelope::StickerSetInfo {
                id: 1,
                title: "Faces".into(),
                name: "faces".into(),
                size: 1,
                is_installed: true,
                is_official: false,
                is_owned: false,
                covers: vec![sticker.clone()],
                cover_files: Vec::new(),
                is_viewed: true,
            },
        ]);
        session.media.media_library.insert(1, vec![sticker]);
        app.close_media_panel(cx);
        app.open_settings(Some(Page::Chats), cx);
        cx.notify();
    });
    frames(&mut vcx);
    (app, vcx)
}

#[gpui_kit::test]
fn a_premium_account_picks_a_custom_quick_reaction(cx: &mut TestAppContext) {
    let (app, mut vcx) = settings(cx, true);
    let more = vcx
        .debug_bounds("quick-reaction-more")
        .expect("Show all reactions");
    vcx.simulate_click(more.center(), Modifiers::default());
    frames(&mut vcx);
    let custom = vcx
        .debug_bounds("panel-custom-emoji-10")
        .expect("a custom emoji of the first pack");
    vcx.simulate_click(custom.center(), Modifiers::default());
    frames(&mut vcx);
    app.read_with(&vcx, |app, _| {
        let session = app.session().expect("session");
        assert_eq!(
            session.stickers.default_reaction,
            Some(quill::state::ReactionChoice::CustomEmoji(10))
        );
        assert!(!app.pickers.media_panel.is_open(), "the panel closes");
    });
    assert!(vcx.debug_bounds("quick-reaction-current").is_some());
}

#[gpui_kit::test]
fn an_account_without_premium_is_offered_no_custom_emoji(cx: &mut TestAppContext) {
    let (_app, mut vcx) = settings(cx, false);
    assert!(vcx.debug_bounds("quick-reaction-strip").is_some());
    assert!(vcx.debug_bounds("quick-reaction-more").is_none());
}

/// The cell draws "❤\u{fe0f}"; TDLib knows the reaction without U+FE0F.
#[gpui_kit::test]
fn the_heart_picked_in_the_selector_is_the_reaction_tdlib_knows(cx: &mut TestAppContext) {
    let (app, mut vcx) = settings(cx, true);
    let more = vcx.debug_bounds("quick-reaction-more").expect("more");
    vcx.simulate_click(more.center(), Modifiers::default());
    frames(&mut vcx);
    let heart = vcx.debug_bounds("panel-emoji-\u{2764}").expect("the heart");
    vcx.simulate_click(heart.center(), Modifiers::default());
    frames(&mut vcx);
    app.read_with(&vcx, |app, _| {
        assert_eq!(
            app.session()
                .and_then(|s| s.stickers.default_reaction.clone()),
            Some(ReactionChoice::Emoji("\u{2764}".into()))
        );
    });
}

const CHAT: ChatId = ChatId(11);

/// The newest message of the open demo chat, and its chips' emoji.
fn chips(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> (MessageId, Vec<String>) {
    app.read_with(vcx, |app, _| {
        let message = app
            .session()
            .and_then(|s| s.histories.get(&CHAT.0))
            .and_then(|h| h.messages.values().next_back())
            .expect("a message");
        let chips = message
            .reaction_chips()
            .iter()
            .filter_map(|chip| chip.reaction_type.emoji_text().map(str::to_string))
            .collect();
        (message.id, chips)
    })
}

#[gpui_kit::test]
fn the_heart_picked_for_a_message_is_the_reaction_tdlib_knows(cx: &mut TestAppContext) {
    let (app, mut vcx) = settings(cx, true);
    app.update_in(&mut vcx, |app, window, cx| {
        app.close_settings();
        app.select_listed_chat(CHAT, window, cx);
    });
    frames(&mut vcx);
    let (message, _) = chips(&app, &mut vcx);
    app.update_in(&mut vcx, |app, window, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        crate::ui::demos::reaction_fixtures::seed_reaction_options(session, CHAT, message);
        app.open_reaction_selector(
            CHAT,
            message,
            gpui_kit::point(px(300.), px(300.)),
            window,
            cx,
        );
    });
    frames(&mut vcx);
    let heart = vcx.debug_bounds("panel-emoji-\u{2764}").expect("the heart");
    vcx.simulate_click(heart.center(), Modifiers::default());
    frames(&mut vcx);
    let (_, chips) = chips(&app, &mut vcx);
    assert!(chips.iter().any(|emoji| emoji == "\u{2764}"), "{chips:?}");
}

/// Telegram Desktop `toggleFavoriteReaction`: a quick reaction the message
/// does not allow does nothing.
#[gpui_kit::test]
fn a_double_click_with_a_reaction_not_allowed_does_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx) = settings(cx, false);
    app.update_in(&mut vcx, |app, window, cx| {
        app.close_settings();
        app.select_listed_chat(CHAT, window, cx);
    });
    frames(&mut vcx);
    let (message, before) = chips(&app, &mut vcx);
    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.stickers.default_reaction = Some(ReactionChoice::Emoji("\u{1f525}".into()));
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
            std::sync::Arc::new(quill::diagnostics::MemorySink::new());
        let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
        let update = quill::telegram::client::copy_and_parse(
            r#"{"@type":"updateChatAvailableReactions","chat_id":11,"available_reactions":{"@type":"chatAvailableReactionsSome","reactions":[{"@type":"reactionTypeEmoji","emoji":"👍"}],"max_reaction_count":11}}"#,
            &seq,
            &sink,
        )
        .expect("the update");
        session.apply(update);
        app.quick_react(CHAT, message, cx);
    });
    frames(&mut vcx);
    assert_eq!(chips(&app, &mut vcx).1, before);
}

#[gpui_kit::test]
fn the_settings_picker_and_its_selector_draw_the_reaction_pictures(cx: &mut TestAppContext) {
    use quill::sticker_playback::player::DecodedFrames;
    use quill::telegram::envelope::{StickerFormat, StickerItem};
    let (app, mut vcx) = settings(cx, true);
    assert!(
        vcx.debug_bounds("reaction-picture-glyph-\u{1f44d}")
            .is_some(),
        "the emoji until Telegram's picture is known"
    );
    app.update(&mut vcx, |app, cx| {
        app.players.stickers.set_fixture(
            41,
            std::sync::Arc::new(|edge| DecodedFrames {
                frames: vec![vec![0; (edge as usize).pow(2) * 4]],
                fps: 30.0,
            }),
        );
        app.players.stickers.freeze();
        let session = app.demo_session.as_mut().expect("demo session");
        let request = quill::ids::RequestId(9_999);
        let art = &mut session.stickers.reaction_art;
        art.asked("\u{1f44d}", request);
        art.answered(
            Some(request),
            quill::reaction_art::ReactionStickers {
                select: Some(StickerItem {
                    custom_emoji_id: None,
                    id: 41,
                    set_id: 0,
                    emoji: "\u{1f44d}".into(),
                    width: 512,
                    height: 512,
                    format: StickerFormat::Tgs,
                    file_id: quill::ids::FileId(41),
                    thumb_file_id: None,
                    thumb_width: 0,
                    thumb_height: 0,
                    premium: None,
                }),
                ..Default::default()
            },
        );
        cx.notify();
    });
    let settle = |vcx: &mut VisualTestContext| {
        for _ in 0..3 {
            frames(vcx);
            app.read_with(vcx, |app, _| app.players.stickers.settle());
            app.update(vcx, |_, cx| cx.notify());
        }
        frames(vcx);
    };
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("reaction-picture-still-\u{1f44d}")
            .is_some(),
        "the settings picker rests"
    );
    let more = vcx
        .debug_bounds("quick-reaction-more")
        .expect("Show all reactions");
    vcx.simulate_click(more.center(), Modifiers::default());
    settle(&mut vcx);
    let cell = vcx
        .debug_bounds("panel-emoji-\u{1f44d}")
        .expect("in the selector");
    let picture = vcx
        .debug_bounds("reaction-picture-moving-\u{1f44d}")
        .expect("its picture");
    assert!(cell.contains(&picture.center()));
}
