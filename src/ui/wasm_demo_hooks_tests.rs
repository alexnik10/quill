#![cfg(test)]
#![cfg(feature = "demo-capture")]
//! Deterministic GPUI UI tests for the interactive WASM demo tour hooks:
//! hero Dark Floating Glass setup, sidebar filter/search coherence,
//! scroll-row positioning above floating header + pinned bar, idempotent
//! reply replay, and loop reset.

use super::{DEMO_REPLY_MESSAGE_ID, DEMO_REPLY_TEXT, demo_spec};
use crate::ui::app::{ChatListFilter, QuillApp};
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::chat_list_state::SidebarTab;
use crate::ui::shell::QuillShell;
use crate::ui::showcase_demo::{HIKERS, HIKERS_PHOTO_MESSAGE, MAYA};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::density::Density;
use quill::glass::Material;
use quill::ids::{ChatId, MessageId};
use quill::layout_style::LayoutStyle;
use quill::settings::{AutoNight, NewsfeedViewMode, ThemeChoice};
use std::cell::Cell;
use std::rc::Rc;

fn frames(vcx: &mut VisualTestContext) {
    for _ in 0..5 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn open(cx: &mut TestAppContext, prefix: &str) -> (impl Drop, Entity<QuillApp>, VisualTestContext) {
    let prefs = own_appearance_prefs(prefix);
    cx.update(gpui_kit::init);
    let slot: Rc<Cell<Option<Entity<QuillApp>>>> = Rc::new(Cell::new(None));
    let slot_in = slot.clone();
    let demo = demo_spec();
    let handle = cx.open_window(size(px(1100.), px(660.)), move |window, cx| {
        let view = cx.new(|cx| {
            let mut app = QuillApp::new_with_demo(window, cx, None, demo);
            app.setup_wasm_website_demo(cx);
            app
        });
        slot_in.set(Some(view.clone()));
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.take().expect("QuillApp entity was created");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    (prefs, app, vcx)
}

#[gpui_kit::test]
fn setup_defaults_to_dark_floating_glass_with_coherent_hikers_chat(cx: &mut TestAppContext) {
    let (_prefs, app, vcx) = open(cx, "quill-wasm-demo-setup");
    app.read_with(&vcx, |app, _| {
        assert_eq!(app.appearance.theme, ThemeChoice::Dark);
        assert_eq!(app.appearance.auto_night, AutoNight::Off);
        assert_eq!(app.appearance.layout, LayoutStyle::Floating);
        assert_eq!(app.appearance.density, Density::Compact);
        assert_eq!(app.appearance.material, Material::Glass);
        assert_eq!(app.chat_list.view.filter(), ChatListFilter::All);
        assert_eq!(app.chat_list.view.folder(), None);
        assert_eq!(app.chat_list.tab, SidebarTab::Chats);
        assert!(!app.search_is_open());
        assert_eq!(app.open_chat_id(), Some(ChatId(HIKERS)));
        assert_eq!(app.connection.status_note(), "");
        assert!(!app.history.rows.is_empty());
    });
}

#[gpui_kit::test]
fn tour_cleans_user_sidebar_chaos_clears_header_and_resets_loop(cx: &mut TestAppContext) {
    let (_prefs, app, mut vcx) = open(cx, "quill-wasm-demo-tour-loop");

    // Simulate a visitor who opened Contacts/Unread/Search right before the tour resumes.
    app.update_in(&mut vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        app.close_search_ui(window, cx);
        assert_eq!(app.connection.status_note(), "Search closed");
        app.set_chat_list_view(ChatListFilter::Unread, None);
        app.open_contacts_tab(cx);
        app.wasm_tour_scroll_history(window, cx);
    });
    frames(&mut vcx);

    app.read_with(&vcx, |app, _| {
        assert_eq!(app.chat_list.view.filter(), ChatListFilter::All);
        assert_eq!(app.chat_list.tab, SidebarTab::Chats);
        assert!(!app.search_is_open());
        assert_eq!(app.open_chat_id(), Some(ChatId(HIKERS)));
        assert_eq!(app.connection.status_note(), "");

        let target_ix = app
            .history
            .rows
            .iter()
            .position(|row| row.contains(MessageId(HIKERS_PHOTO_MESSAGE)));
        assert!(target_ix.is_some(), "Hikers album row present");
        let readable_top = app.history.viewport.get().map(|v| v.readable.top());
        let hit_snapshot: Vec<_> = app
            .history
            .hit_rows
            .try_borrow()
            .map(|rows| rows.iter().map(|(at, b)| (*at, b.top())).collect())
            .unwrap_or_default();
        let painted_top = target_ix.and_then(|ix| {
            hit_snapshot
                .iter()
                .find(|(at, _)| *at == ix)
                .map(|(_, top)| *top)
        });
        if let (Some(readable), Some(row_top)) = (readable_top, painted_top) {
            assert!(
                row_top >= readable - px(1.),
                "scrolled row {row_top:?} must clear floating header + pinned bar {readable:?}"
            );
        } else {
            panic!(
                "scrolled row bounds missing: target={target_ix:?} readable={readable_top:?} hit_rows={hit_snapshot:?} rows={}",
                app.history.rows.len()
            );
        }
    });

    app.update_in(&mut vcx, |app, window, cx| {
        app.wasm_tour_switch_chat(window, cx);
    });
    frames(&mut vcx);
    app.read_with(&vcx, |app, _| {
        assert_eq!(app.open_chat_id(), Some(ChatId(MAYA)));
    });

    app.update_in(&mut vcx, |app, window, cx| {
        app.wasm_tour_type_reply(window, cx);
        assert_eq!(app.composer.read(cx).value().as_ref(), DEMO_REPLY_TEXT);
        app.wasm_tour_submit_reply(window, cx);
        // Submitting twice in a row must remain idempotent.
        app.wasm_tour_submit_reply(window, cx);
    });
    frames(&mut vcx);

    app.read_with(&vcx, |app, cx| {
        assert_eq!(app.composer.read(cx).value().as_ref(), "");
        let Some(session) = app.session() else {
            panic!("demo session missing");
        };
        let Some(maya_history) = session.histories.get(&MAYA) else {
            panic!("Maya history missing");
        };
        let matches: Vec<_> = maya_history
            .messages
            .iter()
            .filter(|(id, _)| **id == DEMO_REPLY_MESSAGE_ID)
            .collect();
        assert_eq!(matches.len(), 1);
        let newest = maya_history.messages.iter().last().map(|(id, _)| *id);
        assert_eq!(newest, Some(DEMO_REPLY_MESSAGE_ID));
        assert_eq!(app.connection.status_note(), "");
    });

    app.update_in(&mut vcx, |app, window, cx| {
        app.wasm_tour_open_pinned(window, cx);
        assert!(app.pinned_view_open_for(ChatId(HIKERS)));
        app.wasm_tour_close_pinned(window, cx);
        assert!(!app.pinned_view_open_for(ChatId(HIKERS)));
        app.wasm_tour_open_newsfeed(window, cx);
        assert!(app.newsfeed.is_open());
        assert_eq!(
            app.chat_prefs.newsfeed_view_mode,
            NewsfeedViewMode::Collapsed
        );
        app.wasm_tour_toggle_newsfeed_expanded(window, cx);
        assert_eq!(
            app.chat_prefs.newsfeed_view_mode,
            NewsfeedViewMode::Expanded
        );
        app.wasm_tour_toggle_layout(window, cx);
        assert!(!app.newsfeed.is_open());
        assert_eq!(app.appearance.layout, LayoutStyle::Classic);
        assert_eq!(app.appearance.theme, ThemeChoice::Dark);
        app.wasm_tour_toggle_theme(window, cx);
        assert_eq!(app.appearance.layout, LayoutStyle::Floating);
        assert_eq!(app.appearance.theme, ThemeChoice::Light);
        app.wasm_tour_welcome(window, cx);
    });
    frames(&mut vcx);

    app.read_with(&vcx, |app, _| {
        assert_eq!(app.appearance.theme, ThemeChoice::Dark);
        assert_eq!(app.appearance.layout, LayoutStyle::Floating);
        assert_eq!(app.appearance.density, Density::Compact);
        assert_eq!(app.appearance.material, Material::Glass);
        assert_eq!(app.chat_list.view.filter(), ChatListFilter::All);
        assert_eq!(app.chat_list.tab, SidebarTab::Chats);
        assert_eq!(app.open_chat_id(), Some(ChatId(HIKERS)));
        assert_eq!(app.connection.status_note(), "");
        let Some(session) = app.session() else {
            panic!("demo session missing");
        };
        assert!(
            session
                .histories
                .get(&MAYA)
                .is_none_or(|history| history.messages.get(&DEMO_REPLY_MESSAGE_ID).is_none()),
            "loop reset removes the temporary scripted reply cleanly"
        );
    });
}
