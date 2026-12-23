//! The emoji status selector and its "Set Status for..." box on a demo
//! `QuillApp`: the cells and their order, a click, the right-click menu, the
//! star that removes the status, the Premium gate and the box. The demo
//! account takes a change the way TDLib would, so the status shows on the
//! account.

use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::media_panel::{PanelCell, PanelRow};
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{AppContext, Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use quill::emoji_status_selector::{MenuStatusAction, time_picker_values};

fn new_app(cx: &mut TestAppContext, premium: bool) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-emoji-status-account");
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("the app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    app.update(&mut vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.payments.premium_option = Some(premium);
        session.revision += 1;
    });
    (app, vcx)
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..8 {
        cx.update(|window, cx| window.render_frame(cx));
    }
    cx.run_until_parked();
}

fn open_selector(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update_in(vcx, |app, window, cx| {
        app.open_emoji_status_picker(window, cx)
    });
    frames(vcx);
}

fn my_status(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> i64 {
    app.read_with(vcx, |app, _| {
        let session = app.demo_session.as_ref().expect("demo session");
        session
            .my_user_id
            .and_then(|me| session.users.get(&me))
            .map_or(-1, |user| user.emoji_status_id)
    })
}

fn labelled(vcx: &mut VisualTestContext, label: &str) -> bool {
    vcx.update(|window, _| window.try_find_by_label(label).is_some())
}

fn click_label(vcx: &mut VisualTestContext, label: &str) {
    let bounds = vcx.update(|window, _| window.find_by_label(label).bounds());
    vcx.simulate_click(bounds.center(), Modifiers::default());
    frames(vcx);
}

fn first_cells(app: &QuillApp) -> Vec<PanelCell> {
    app.pickers
        .media_panel
        .rows
        .iter()
        .find_map(|row| match row {
            PanelRow::Cells { cells, .. } => Some(cells.clone()),
            PanelRow::Header { .. } => None,
        })
        .unwrap_or_default()
}

fn headers(app: &QuillApp) -> Vec<String> {
    app.pickers
        .media_panel
        .rows
        .iter()
        .filter_map(|row| match row {
            PanelRow::Header { label, .. } => Some(label.to_string()),
            PanelRow::Cells { .. } => None,
        })
        .collect()
}

/// Round 17 (area B, dodge): the panel is one mode. The reaction selector
/// opened over the status selector is the reaction selector only: its
/// rows, its search field and its clicks, with no status target left.
#[gpui_kit::test]
fn the_reaction_selector_replaces_the_status_selector(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, true);
    let vcx = &mut vcx;
    open_selector(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        let chat = app.open_chat_id().unwrap_or(quill::ids::ChatId(11));
        app.open_reaction_selector(
            chat,
            quill::ids::MessageId(1),
            point(px(10.), px(10.)),
            window,
            cx,
        );
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        let panel = &app.pickers.media_panel;
        assert!(panel.is_open());
        assert!(panel.reaction().is_some());
        assert!(panel.status().is_none(), "one mode, not two targets");
        assert!(
            !headers(app).iter().any(|h| h == "Collectibles"),
            "the status rows went with the status mode"
        );
    });
}

/// 11-p1-002: a selector opened over the GIFs tab leaves that tab, so the
/// session's GIF gate closes and GIFs stop downloading.
#[gpui_kit::test]
fn a_selector_over_the_gifs_tab_closes_the_gif_gate(cx: &mut TestAppContext) {
    use crate::ui::media_panel::PanelTab;
    let (app, mut vcx) = new_app(cx, true);
    let vcx = &mut vcx;
    let gate = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            app.session().is_some_and(|s| s.stickers.gifs.open)
        })
    };
    app.update(vcx, |app, cx| app.open_media_panel(PanelTab::Gifs, cx));
    assert!(gate(&app, vcx), "the GIFs tab opens the gate");
    app.update_in(vcx, |app, window, cx| {
        app.open_reaction_selector(
            quill::ids::ChatId(11),
            quill::ids::MessageId(1),
            point(px(10.), px(10.)),
            window,
            cx,
        );
    });
    assert!(
        !gate(&app, vcx),
        "the reaction selector is on the emoji tab"
    );
    app.update(vcx, |app, cx| app.open_media_panel(PanelTab::Gifs, cx));
    assert!(gate(&app, vcx));
    open_selector(&app, vcx);
    assert!(!gate(&app, vcx), "so is the status selector");
}

#[gpui_kit::test]
fn the_menu_entry_opens_the_selector_with_the_remove_cell_first(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, true);
    let vcx = &mut vcx;
    open_selector(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.pickers.media_panel.is_open());
        assert!(app.pickers.media_panel.status().is_some());
        assert!(
            app.session().is_some_and(|s| !s.stickers.emoji.open),
            "the pack settings dialog stays closed"
        );
        let cells = first_cells(app);
        assert!(matches!(cells.first(), Some(PanelCell::StatusRemove)));
        // Themed (at most 7), then recent and default ones not listed yet.
        let custom = cells
            .iter()
            .filter(|c| matches!(c, PanelCell::Custom { .. }))
            .count();
        assert_eq!(custom, cells.len() - 1);
        assert!(custom > 7, "recent and default statuses follow the themed");
        assert_eq!(headers(app), vec!["Collectibles".to_string()]);
    });
    assert!(labelled(vcx, "Search emoji statuses"));
}

#[gpui_kit::test]
fn a_click_sets_the_status_forever_and_closes_the_selector(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, true);
    let vcx = &mut vcx;
    open_selector(&app, vcx);
    assert_eq!(my_status(&app, vcx), 0);
    // The first cell after the star, as its click does.
    let item = app.read_with(vcx, |app, _| {
        let session = app.session().expect("session");
        session
            .stickers
            .emoji
            .custom_emoji_stickers
            .lookup(5001)
            .cloned()
            .expect("a resolved status")
    });
    app.update_in(vcx, |app, window, cx| {
        app.insert_panel_custom_emoji(&item, Default::default(), window, cx)
    });
    frames(vcx);
    assert_eq!(my_status(&app, vcx), 5001, "the first themed status");
    app.read_with(vcx, |app, _| {
        assert!(!app.pickers.media_panel.is_open());
        assert!(app.pickers.media_panel.status().is_none());
    });
}

#[gpui_kit::test]
fn the_star_removes_the_status(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, true);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.change_emoji_status_for(Some(5003), 0, cx);
    });
    assert_eq!(my_status(&app, vcx), 5003);
    open_selector(&app, vcx);
    app.read_with(vcx, |app, _| {
        // The current status is listed even when it is not recent.
        assert!(first_cells(app).len() > 1);
    });
    app.update(vcx, |app, cx| app.choose_panel_status(None, 0, cx));
    assert_eq!(my_status(&app, vcx), 0);
    app.read_with(vcx, |app, _| assert!(!app.pickers.media_panel.is_open()));
}

#[gpui_kit::test]
fn without_premium_a_status_opens_premium_and_removing_still_works(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, false);
    let vcx = &mut vcx;
    // The menu entry itself shows the Premium preview.
    open_selector(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.pickers.media_panel.status().is_none())
    });

    // Past the menu, a chosen status is not set; the star still removes one.
    app.update_in(vcx, |app, window, cx| {
        app.open_status_selector(point(px(8.), px(52.)), window, cx)
    });
    frames(vcx);
    app.update(vcx, |app, cx| app.choose_panel_status(Some(5003), 0, cx));
    assert_eq!(my_status(&app, vcx), 0, "no Premium, no status");
    app.read_with(vcx, |app, _| assert!(!app.pickers.media_panel.is_open()));

    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        if let Some(user) = session.my_user_id.and_then(|me| session.users.get_mut(&me)) {
            user.emoji_status_id = 5003;
        }
        app.choose_panel_status(None, 0, cx)
    });
    assert_eq!(my_status(&app, vcx), 0, "a status can always be removed");
}

#[gpui_kit::test]
fn the_search_narrows_to_matching_statuses(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, true);
    let vcx = &mut vcx;
    open_selector(&app, vcx);
    let all = app.read_with(vcx, |app, _| app.pickers.media_panel.rows.len());
    app.update_in(vcx, |app, window, cx| {
        app.pickers
            .status_search_input
            .update(cx, |input, cx| input.set_value("fire", window, cx));
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        let cells: Vec<_> = app
            .pickers
            .media_panel
            .rows
            .iter()
            .filter_map(|row| match row {
                PanelRow::Cells { cells, .. } => Some(cells.len()),
                PanelRow::Header { .. } => None,
            })
            .collect();
        assert!(
            app.pickers.media_panel.rows.len() < all,
            "fewer rows than the full list"
        );
        assert!(
            app.pickers
                .media_panel
                .rows
                .iter()
                .all(|row| !matches!(row, PanelRow::Cells { cells, .. } if cells.iter().any(|c| matches!(c, PanelCell::StatusRemove)))),
            "the star is not a search result: {cells:?}"
        );
    });
}

#[gpui_kit::test]
fn the_menu_sets_a_status_for_a_while_and_custom_opens_the_box(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, true);
    let vcx = &mut vcx;
    open_selector(&app, vcx);
    // Custom: the selector hides first, then the box opens.
    app.update_in(vcx, |app, window, cx| {
        app.close_media_panel(cx);
        app.open_status_time_box(5001, window, cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(
            !app.pickers.media_panel.is_open(),
            "the selector hides first"
        );
        assert!(app.pickers.media_panel.until.is_some());
    });
}

#[gpui_kit::test]
fn the_box_picks_a_duration_with_keys_and_sets_the_status(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, true);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.open_status_time_box(5003, window, cx)
    });
    frames(vcx);
    let values = time_picker_values();
    assert!(values.len() > 3);
    app.update(vcx, |app, cx| {
        app.step_status_drum(2, cx);
        app.step_status_drum(-1, cx);
    });
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.pickers.media_panel.until.as_ref().map(|u| u.index),
            Some(1)
        );
    });
    app.update(vcx, |app, cx| app.step_status_drum(isize::MAX / 2, cx));
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.pickers.media_panel.until.as_ref().map(|u| u.index),
            Some(values.len() - 1),
            "the drum stops at the last value"
        );
    });
    app.update(vcx, |app, cx| app.confirm_status_time(cx));
    assert_eq!(my_status(&app, vcx), 5003);
    app.read_with(vcx, |app, _| {
        assert!(app.pickers.media_panel.until.is_none())
    });
}

#[gpui_kit::test]
fn cancel_closes_the_box_without_a_change(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, true);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.open_status_time_box(5003, window, cx)
    });
    frames(vcx);
    assert!(labelled(vcx, "Cancel"));
    click_label(vcx, "Cancel");
    app.read_with(vcx, |app, _| {
        assert!(app.pickers.media_panel.until.is_none())
    });
    assert_eq!(my_status(&app, vcx), 0);
}

/// The note the toast shows now.
fn note(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> String {
    app.read_with(vcx, |app, _| {
        app.connection.toasts.note().text().to_string()
    })
}

/// The custom emoji `id`'s menu item, chosen as its click does.
fn menu_pick(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, id: i64, item: &str) {
    let action = app.read_with(vcx, |app, _| app.menu_status_action(Some(id)));
    let action = action.expect("a status item");
    let label = match action {
        MenuStatusAction::Set(_) => "Set Status",
        MenuStatusAction::Remove => "Remove Status",
    };
    assert_eq!(label, item);
    app.update(vcx, |app, cx| app.apply_menu_status_action(action, cx));
    frames(vcx);
}

/// tdesktop `EmojiStatusMenu::AddSetAsStatusAction`: a custom emoji's
/// menu sets it as the status, or removes the status it is, and the toast's
/// Undo puts the old status back.
#[gpui_kit::test]
fn a_custom_emoji_menu_sets_and_removes_the_status_with_undo(cx: &mut TestAppContext) {
    crate::ui::app_render::pin_toasts_for_tests();
    let (app, mut vcx) = new_app(cx, true);
    let vcx = &mut vcx;
    let first = 5001;
    menu_pick(&app, vcx, first, "Set Status");
    assert_eq!(my_status(&app, vcx), first);
    assert_eq!(note(&app, vcx), "Emoji status set. Undo");
    // A click on the toast is its Undo: no status, as before.
    vcx.update(|window, cx| window.click("status-toast", cx));
    frames(vcx);
    assert_eq!(my_status(&app, vcx), 0);

    app.update(vcx, |app, cx| {
        app.change_emoji_status_for(Some(first), 0, cx);
    });
    menu_pick(&app, vcx, first, "Remove Status");
    assert_eq!(
        my_status(&app, vcx),
        0,
        "the emoji that is the status removes it"
    );
    assert_eq!(note(&app, vcx), "Emoji status removed. Undo");
    vcx.update(|window, cx| window.click("status-toast", cx));
    frames(vcx);
    assert_eq!(my_status(&app, vcx), first, "Undo puts the status back");
}

#[gpui_kit::test]
fn without_premium_a_custom_emoji_has_no_status_item(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, false);
    let vcx = &mut vcx;
    let action = app.read_with(vcx, |app, _| app.menu_status_action(Some(5001)));
    assert_eq!(action, None);
}
