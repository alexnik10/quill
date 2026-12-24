//! Going back from a view returns to the row the reader opened it from, by
//! the arrow, Escape and Cancel.

use super::*;
use crate::ui::dialogs::auto_download::AutoDownloadEditor;
use gpui_kit::{Pixels, ScrollDelta, ScrollEvent, point};
use quill::settings::AutoDownloadSource;

const HEIGHT: f32 = 420.;

fn offset(ui: &mut Ui, page: Page) -> Pixels {
    ui.read(|app| app.settings_scroll(page).offset().y)
}

fn scroll_to(ui: &mut Ui, page: Page, y: f32) {
    ui.set(|app, _| {
        app.settings_scroll(page).set_offset(point(px(0.), px(y)));
    });
}

struct Row {
    name: &'static str,
    page: Page,
    arrive: fn(&mut Ui),
    show: fn(&mut QuillApp, &mut gpui_kit::Context<QuillApp>),
}

const ROWS: &[Row] = &[
    Row {
        name: "download box",
        page: Page::DataStorage,
        arrive: Ui::open_data,
        show: |app, cx| app.open_auto_download(AutoDownloadSource::Channels, cx),
    },
    Row {
        name: "clear cache",
        page: Page::DataStorage,
        arrive: Ui::open_data,
        show: |app, _| app.settings.storage_confirm = Some(StorageClear::All),
    },
    Row {
        name: "reset statistics",
        page: Page::DataStorage,
        arrive: |ui| {
            ui.open_data();
            ui.set(|app, cx| app.open_data_storage(cx));
        },
        show: |app, _| app.privacy.extra.network_reset = NetworkReset::Confirming,
    },
    Row {
        name: "block picker",
        page: Page::Privacy,
        arrive: |ui| ui.open_page(Page::Privacy),
        show: |app, _| app.privacy.layer.open_block_picker(),
    },
    Row {
        name: "unblock",
        page: Page::Privacy,
        arrive: |ui| {
            ui.set(|app, _| app.demo_blocked_users());
            ui.open_page(Page::Privacy);
        },
        show: |app, _| app.privacy.layer.ask_unblock(9000),
    },
    Row {
        name: "reset notifications",
        page: Page::Notifications,
        arrive: |ui| ui.open_page(Page::Notifications),
        show: |app, _| {
            app.notify.notifications_confirm =
                Some(crate::ui::dialogs::NotificationsConfirm::ResetAll);
        },
    },
    Row {
        name: "sound list",
        page: Page::Notifications,
        arrive: |ui| ui.open_page(Page::Notifications),
        show: |app, _| {
            app.notify.defaults_sound_picker = Some(SoundPickerTarget::Scope(
                NotificationSettingsScope::PrivateChats,
            ));
        },
    },
    Row {
        name: "exceptions",
        page: Page::Notifications,
        arrive: |ui| ui.open_page(Page::Notifications),
        show: |app, _| {
            app.notify.defaults_exceptions_scope = Some(NotificationSettingsScope::GroupChats);
        },
    },
    Row {
        name: "link device",
        page: Page::Devices,
        arrive: |ui| {
            ui.app.update_in(&mut ui.vcx, |app, window, cx| {
                app.demo_ready_sessions(window, cx)
            });
            ui.frames();
        },
        show: |app, _| {
            app.privacy.device_link =
                DeviceLink::Confirm(zeroize::Zeroizing::new("tg://login?token=a".into()));
        },
    },
    Row {
        name: "delete wallpaper",
        page: Page::Appearance,
        arrive: |ui| {
            (VIEWS[9].open)(ui);
            ui.set(|app, _| app.dialogs.wallpaper_remove = None);
        },
        show: |app, _| app.dialogs.wallpaper_remove = Some(901),
    },
];

/// Open the view partway down the page, wander to the top, go back.
fn returns(cx: &mut TestAppContext, row: &Row, width: f32, by: By) {
    let name = format!("{} at {width}", row.name);
    let mut ui = Ui::sized(cx, width, HEIGHT, "ready-chats");
    (row.arrive)(&mut ui);
    scroll_to(&mut ui, row.page, -120.);
    let opened_at = offset(&mut ui, row.page);
    assert!(opened_at < px(0.), "{name}: the page scrolls");
    ui.set(row.show);
    scroll_to(&mut ui, row.page, 0.);
    match by {
        By::Escape => ui.escape(),
        By::Arrow => ui.click(ARROW),
    }
    assert!(
        ui.read(|app| app.settings_view().is_none()),
        "{name}: closed"
    );
    assert_eq!(
        offset(&mut ui, row.page),
        opened_at,
        "{name}: back at the row"
    );
}

#[gpui_kit::test]
fn escape_returns_to_the_row(cx: &mut TestAppContext) {
    for row in ROWS {
        for width in [WIDE, NARROW] {
            returns(cx, row, width, By::Escape);
        }
    }
}

#[gpui_kit::test]
fn the_arrow_returns_to_the_row(cx: &mut TestAppContext) {
    for row in ROWS {
        returns(cx, row, NARROW, By::Arrow);
    }
    returns(cx, &ROWS[0], WIDE, By::Arrow);
}

fn wheel(ui: &mut Ui, by: f32) {
    ui.vcx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(by))),
        ..Default::default()
    });
    ui.frames();
}

/// The rows clicked and the Cancel buttons, with the wheel: the page, its
/// download box and the box's picker each keep their own place.
#[gpui_kit::test]
fn cancel_returns_to_the_row_clicked(cx: &mut TestAppContext) {
    for width in [WIDE, NARROW] {
        let mut ui = Ui::sized(cx, width, 500., "ready-chats");
        ui.open_data();
        wheel(&mut ui, -100.);
        let page_row = offset(&mut ui, Page::DataStorage);
        assert!(page_row < px(0.), "the page scrolls");
        ui.click("auto-download-open-channels");
        assert!(ui.read(download_box_open));
        assert_eq!(offset(&mut ui, Page::DataStorage), px(0.), "from the top");
        wheel(&mut ui, -2000.);
        let box_row = offset(&mut ui, Page::DataStorage);
        ui.click("auto-download-exceptions-always");
        assert!(ui.read(download_picker_open));
        ui.click("auto-download-pick-cancel");
        assert_eq!(offset(&mut ui, Page::DataStorage), box_row, "{width}: box");
        ui.click("auto-download-cancel");
        assert!(ui.read(|app| {
            matches!(
                app.settings.auto_download_editor,
                AutoDownloadEditor::Closed
            )
        }));
        assert_eq!(
            offset(&mut ui, Page::DataStorage),
            page_row,
            "{width}: page"
        );
    }
}

/// Another sound list opened in place of one: going back returns to the
/// second row, the last clicked.
#[gpui_kit::test]
fn a_view_replaced_returns_to_the_later_row(cx: &mut TestAppContext) {
    let mut ui = Ui::sized(cx, WIDE, HEIGHT, "ready-chats");
    ui.open_page(Page::Notifications);
    let show = |ui: &mut Ui, scope| {
        ui.set(|app, _| {
            app.notify.defaults_sound_picker = Some(SoundPickerTarget::Scope(scope));
        });
    };
    scroll_to(&mut ui, Page::Notifications, -100.);
    show(&mut ui, NotificationSettingsScope::PrivateChats);
    scroll_to(&mut ui, Page::Notifications, -200.);
    let second = offset(&mut ui, Page::Notifications);
    show(&mut ui, NotificationSettingsScope::GroupChats);
    assert_eq!(
        offset(&mut ui, Page::Notifications),
        second,
        "replacing does not jump"
    );
    scroll_to(&mut ui, Page::Notifications, 0.);
    ui.escape();
    assert_eq!(offset(&mut ui, Page::Notifications), second);
}
