//! Every emoji pack of a message is offered, not only the first.

use crate::ui::app::QuillApp;
use crate::ui::task_rig_tests::*;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, point, px};
use quill::ids::{FileId, MessageId};
use quill::state::PackTitle;
use quill::telegram::envelope::{MessageContent, StickerFormat, StickerItem, TextContent};
use quill::text::{TextEntity, TextEntityKind};

const MESSAGE: MessageId = MessageId(101);

fn emoji(id: i64, set_id: i64) -> StickerItem {
    StickerItem {
        custom_emoji_id: Some(id),
        set_id,
        file_id: FileId(0),
        format: StickerFormat::Webp,
        ..sticker(id)
    }
}

/// The demo chat's message 101 holds one custom emoji of each set in
/// `sets`, and the menu is open on it.
fn menu_on(cx: &mut TestAppContext, sets: &[i64]) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = demo_app(cx);
    let sets = sets.to_vec();
    app.update_in(&mut vcx, |app, window, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        session.stickers.emoji.custom_emoji_stickers = sets
            .iter()
            .map(|&set| emoji(set * 10, set))
            .collect::<Vec<_>>()
            .into();
        for &set in &sets {
            session
                .stickers
                .emoji_pack_titles
                .insert(set, PackTitle::Known(format!("Pack {set}")));
        }
        let message = session
            .histories
            .get_mut(&CHAT.0)
            .and_then(|history| history.messages.get_mut(&MESSAGE.0))
            .expect("message 101");
        message.content = MessageContent::Text(TextContent {
            text: "a".repeat(sets.len()),
            entities: sets
                .iter()
                .enumerate()
                .map(|(at, &set)| TextEntity {
                    utf8_start: at,
                    utf8_end: at + 1,
                    kind: TextEntityKind::CustomEmoji {
                        custom_emoji_id: set * 10,
                    },
                })
                .collect(),
            link_preview: None,
            link_preview_options: None,
            animated: None,
        });
        app.open_message_menu(
            crate::ui::menu_states::MessageMenuState {
                chat_id: CHAT,
                message_id: MESSAGE,
                position: point(px(500.), px(100.)),
            },
            window,
            cx,
        );
        cx.notify();
    });
    frames(&mut vcx);
    (app, vcx)
}

fn click(vcx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    vcx.update(|window, cx| window.click(id, cx));
    frames(vcx);
}

fn shown(vcx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    vcx.update(|window, _| window.try_find(id).is_some())
}

#[gpui_kit::test]
fn several_packs_are_listed_and_each_opens(cx: &mut TestAppContext) {
    let (app, mut vcx) = menu_on(cx, &[70, 71, 72]);
    click(&mut vcx, "menu-emoji-packs");
    for set in [70u64, 71, 72] {
        assert!(shown(&mut vcx, ("emoji-pack", set)), "pack {set}");
    }
    click(&mut vcx, ("emoji-pack", 72u64));
    app.read_with(&vcx, |app, _| {
        assert!(app.sticker_set_open(), "the pack's box opens");
        assert!(app.chat_ui.emoji_packs.is_some(), "over the list");
    });
    // Closing the pack's box comes back to the list.
    app.update(&mut vcx, |app, cx| app.close_sticker_set_dialog(cx));
    frames(&mut vcx);
    assert!(shown(&mut vcx, ("emoji-pack", 71u64)), "the list again");
}

#[gpui_kit::test]
fn one_pack_opens_at_once(cx: &mut TestAppContext) {
    let (app, mut vcx) = menu_on(cx, &[70]);
    click(&mut vcx, "menu-emoji-packs");
    app.read_with(&vcx, |app, _| {
        assert!(app.sticker_set_open());
        assert!(app.chat_ui.emoji_packs.is_none(), "no list of one");
    });
}

#[gpui_kit::test]
fn the_list_goes_with_its_chat(cx: &mut TestAppContext) {
    let (app, mut vcx) = menu_on(cx, &[70, 71]);
    click(&mut vcx, "menu-emoji-packs");
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(OTHER, window, cx)
    });
    frames(&mut vcx);
    app.read_with(&vcx, |app, _| assert!(app.chat_ui.emoji_packs.is_none()));
    assert!(!shown(&mut vcx, ("emoji-pack", 70u64)));
}
