//! UI tests of the pictures in opened reaction selectors (the panel and the
//! grid of a chat without custom emoji), on the reaction chips demo: it has
//! Telegram's stickers for some emoji (❤, 👍, …) and none for others (👏).

use super::reaction_chip_tests::{bounds, frames, open, settle};
use super::reaction_strip_tests::hold_back;
use crate::ui::app::QuillApp;
use crate::ui::menu_states::MessageMenuState;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use quill::ids::{ChatId, MessageId};
use quill::state::ReactionChoice;

const CHAT: ChatId = ChatId(11);
const MESSAGE: MessageId = MessageId(9_603);
/// The file of every demo reaction's `select_animation`.
const SELECT_FILE: i32 = 7_607;

fn seed(app: &mut QuillApp, custom_emoji: bool) {
    let session = app.demo_session.as_mut().expect("demo");
    crate::ui::demos::reaction_fixtures::seed_reaction_options(session, CHAT, MESSAGE);
    if let Some(options) = session
        .stickers
        .message_reaction_options
        .ready_mut(CHAT, MESSAGE)
    {
        options.allow_custom_emoji = custom_emoji;
        options.recent = vec![ReactionChoice::Emoji("❤".into())];
        options.popular.push(ReactionChoice::Emoji("👏".into()));
    }
}

fn open_panel(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            seed(app, true);
            app.open_reaction_selector(CHAT, MESSAGE, point(px(500.), px(200.)), window, cx);
        });
    });
}

/// A chat that allows only some reactions: the menu's strip, expanded.
fn open_grid(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            seed(app, false);
            app.open_message_menu(
                MessageMenuState {
                    chat_id: CHAT,
                    message_id: MESSAGE,
                    position: point(px(500.), px(200.)),
                },
                window,
                cx,
            );
        });
    });
    settle(app, vcx);
    let more = bounds(vcx, "reaction-strip-expand").expect("Show all reactions");
    vcx.simulate_click(more.center(), Modifiers::default());
    settle(app, vcx);
}

#[gpui_kit::test]
fn the_panels_sections_and_search_draw_the_reaction_pictures(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    open_panel(&app, &mut vcx);
    settle(&app, &mut vcx);
    // ❤ is under "Recently used", 👍 under "Reactions".
    let recent = bounds(&mut vcx, "reaction-picture-moving-❤").expect("recent");
    let listed = bounds(&mut vcx, "reaction-picture-moving-👍").expect("listed");
    assert!(recent.top() < listed.top());
    assert_eq!((listed.size.width, listed.size.height), (px(26.), px(26.)));
    // A cell is still named and picked by its emoji.
    assert!(bounds(&mut vcx, "panel-emoji-👍").is_some());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.pickers.reaction_search_input.update(cx, |input, cx| {
                input.set_value("heart", window, cx);
            });
        });
    });
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-picture-moving-❤").is_some());
    assert!(bounds(&mut vcx, "panel-emoji-👍").is_none(), "searched");
}

#[gpui_kit::test]
fn an_emoji_that_is_no_reaction_keeps_the_emoji(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    open_panel(&app, &mut vcx);
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-picture-glyph-👏").is_some());
    assert!(bounds(&mut vcx, "reaction-picture-moving-👏").is_none());
}

#[gpui_kit::test]
fn a_cell_keeps_the_emoji_until_its_picture_is_there(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let release = hold_back(&app, &vcx, SELECT_FILE);
    open_panel(&app, &mut vcx);
    frames(&mut vcx);
    let cell = bounds(&mut vcx, "panel-emoji-👍").expect("drawn");
    assert!(bounds(&mut vcx, "reaction-picture-glyph-👍").is_some());
    drop(release);
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-picture-moving-👍").is_some());
    assert_eq!(bounds(&mut vcx, "panel-emoji-👍"), Some(cell));
}

#[gpui_kit::test]
fn the_panel_rests_on_the_first_frame_with_motion_off(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    open_panel(&app, &mut vcx);
    settle(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-picture-still-👍").is_some());
    assert!(bounds(&mut vcx, "reaction-picture-moving-👍").is_none());
}

#[gpui_kit::test]
fn a_chat_with_only_some_reactions_draws_their_pictures(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    open_grid(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-picture-moving-❤").is_some());
    assert!(bounds(&mut vcx, "reaction-picture-moving-👍").is_some());
    assert!(bounds(&mut vcx, "reaction-picture-glyph-👏").is_some());
}

#[gpui_kit::test]
fn power_saving_holds_the_grids_pictures(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    quill::power_saving::set(quill::power_saving::Flag::EmojiReactions.bit());
    open_grid(&app, &mut vcx);
    assert!(bounds(&mut vcx, "reaction-picture-still-👍").is_some());
    assert!(bounds(&mut vcx, "reaction-picture-moving-👍").is_none());
    quill::power_saving::set(0);
}
