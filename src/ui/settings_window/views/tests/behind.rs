//! Escape in Settings leaves the chat Settings covers as it is: it goes one
//! step back in Settings, and what was pending in the chat is still there.
//! Boxes and popups drawn over Settings still close first.

use super::*;
use crate::ui::forward_stage::ForwardStage;
use crate::ui::reply_options_ui::ReplyPanel;
use gpui_kit::point;
use quill::state::InfoPanelTarget;

type Setup = fn(&mut Ui);
type Held = fn(&QuillApp) -> bool;

fn keeps_the_chat(cx: &mut TestAppContext, demo: &'static str, setup: Setup, held: Held) {
    for width in [WIDE, NARROW] {
        let mut ui = Ui::sized(cx, width, 800., demo);
        ui.frames();
        setup(&mut ui);
        assert!(ui.read(held), "{demo}: the chat holds it");
        ui.open_page(Page::Account);
        assert!(ui.read(held), "{demo}: Settings only covers it");
        ui.escape();
        if width == NARROW {
            assert!(
                ui.settings_open() && ui.page().is_none(),
                "{demo}: the list"
            );
            ui.escape();
        }
        assert!(!ui.settings_open(), "{demo}: Escape steps back at {width}");
        assert!(ui.read(held), "{demo}: the chat is untouched at {width}");
    }
}

#[gpui_kit::test]
fn the_info_panel_behind_settings_stays(cx: &mut TestAppContext) {
    keeps_the_chat(
        cx,
        "ready-chats",
        |ui| {
            ui.app.update_in(&mut ui.vcx, |app, window, cx| {
                app.open_info_panel_target(InfoPanelTarget::SavedMessages, window, cx)
            });
            ui.frames();
        },
        |app| {
            app.session()
                .is_some_and(|s| s.users_state.open_info_panel.is_some())
        },
    );
}

#[gpui_kit::test]
fn a_pending_reply_behind_settings_stays(cx: &mut TestAppContext) {
    keeps_the_chat(cx, "ready-reply", |_| {}, |app| app.chat_ui.has_reply());
}

#[gpui_kit::test]
fn a_pending_edit_behind_settings_stays(cx: &mut TestAppContext) {
    keeps_the_chat(
        cx,
        "ready-edit-delete",
        |_| {},
        |app| app.chat_ui.is_editing(),
    );
}

#[gpui_kit::test]
fn a_pending_forward_behind_settings_stays(cx: &mut TestAppContext) {
    keeps_the_chat(
        cx,
        "ready-selection",
        |ui| {
            ui.set(|app, _| {
                let draft = app.share.forward.draft().expect("a selection").clone();
                let dest = app
                    .session()
                    .and_then(|s| s.open_chat_id())
                    .expect("an open chat");
                app.share.forward = ForwardStage::Bar { draft, dest };
            });
        },
        |app| matches!(app.share.forward, ForwardStage::Bar { .. }),
    );
}

#[gpui_kit::test]
fn a_message_selection_behind_settings_stays(cx: &mut TestAppContext) {
    keeps_the_chat(
        cx,
        "ready-selection",
        |_| {},
        |app| matches!(app.share.forward, ForwardStage::Selecting(_)),
    );
}

#[gpui_kit::test]
fn a_chat_search_behind_settings_stays(cx: &mut TestAppContext) {
    keeps_the_chat(
        cx,
        "ready-chats",
        |ui| {
            ui.app.update_in(&mut ui.vcx, |app, window, cx| {
                app.open_chat_search_ui(window, cx)
            });
            ui.frames();
        },
        |app| app.chat_search_is_open(),
    );
}

#[gpui_kit::test]
fn typing_in_settings_searches_with_a_reply_pending_behind(cx: &mut TestAppContext) {
    let mut ui = Ui::sized(cx, WIDE, 800., "ready-reply");
    ui.frames();
    ui.open_page(Page::Account);
    ui.app.update_in(&mut ui.vcx, |app, window, cx| {
        let focus = app.settings.focus.clone();
        window.focus(&focus, cx);
    });
    ui.frames();
    ui.vcx.simulate_keystrokes("n");
    ui.frames();
    let query = ui
        .app
        .read_with(&ui.vcx, |app, cx| app.settings.search.query(cx));
    assert_eq!(query, "n");
}

/// A menu over Settings closes first, then the box under it.
#[gpui_kit::test]
fn a_popup_over_settings_still_closes_first(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx, WIDE);
    download_box(&mut ui);
    ui.set(|app, _| app.message_ui.menu.open_archive(point(px(10.), px(10.))));
    ui.escape();
    assert!(!ui.read(|app| app.context_menu_open()), "the menu closed");
    assert!(ui.read(download_box_open), "the box is still open");
}

/// "Reply in Another Chat" is a dialog, drawn over Settings, so it is in
/// sight though the reply it came from is not.
#[gpui_kit::test]
fn the_reply_chooser_counts_over_settings(cx: &mut TestAppContext) {
    let mut ui = Ui::sized(cx, WIDE, 800., "ready-reply");
    ui.frames();
    ui.open_page(Page::Account);
    ui.app.update_in(&mut ui.vcx, |app, window, cx| {
        app.show_reply_panel(ReplyPanel::chooser(), window, cx)
    });
    assert_eq!(
        ui.read(|app| app.topmost_esc_layer().map(|layer| layer.name)),
        Some("reply-panels")
    );
}
