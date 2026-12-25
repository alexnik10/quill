//! Every view a settings page opens inside itself goes back one step, by
//! Escape and by the back arrow, in a wide and in a narrow window, and
//! going back saves nothing (#1726).

mod behind;
mod composer;
mod place;

use crate::ui::app::QuillApp;
use crate::ui::device_qr::DeviceLink;
use crate::ui::dialogs::data_extra::NetworkReset;
use crate::ui::dialogs::local_storage::StorageClear;
use crate::ui::notification_settings::SoundPickerTarget;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::settings_catalog::Page;
use quill::telegram::envelope::{
    Background, BackgroundFill, BackgroundType, NotificationSettingsScope,
};

const WIDE: f32 = 1100.;
const NARROW: f32 = 600.;
const ARROW: &str = "settings-page-back";

struct Ui {
    app: Entity<QuillApp>,
    vcx: VisualTestContext,
}

impl Ui {
    fn new(cx: &mut TestAppContext, width: f32) -> Self {
        // Tall enough that every control clicked here is on screen.
        Self::sized(cx, width, 3200., "ready-chats")
    }

    fn sized(cx: &mut TestAppContext, width: f32, height: f32, demo: &'static str) -> Self {
        let root = quill::scratch::process_dir("quill-settings-views");
        let _ = std::fs::create_dir_all(&root);
        quill::settings::use_isolated_app_root(root);
        cx.update(gpui_kit::init);
        cx.update(crate::ui::bind_keys);
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_in = slot.clone();
        let handle = cx.open_window(size(px(width), px(height)), move |window, cx| {
            let view = cx.new(|cx| {
                QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(demo)))
            });
            let shell = cx.new(|_| QuillShell::new(view.clone()));
            *slot_in.borrow_mut() = Some(view);
            Root::new(shell, window, cx)
        });
        let app = slot.borrow().clone().expect("app view");
        let vcx = VisualTestContext::from_window(handle.into(), cx);
        Self { app, vcx }
    }

    fn frames(&mut self) {
        self.vcx.run_until_parked();
        for _ in 0..2 {
            self.vcx.update(|window, cx| window.render_frame(cx));
        }
    }

    fn click(&mut self, id: &'static str) {
        self.vcx.update(|window, cx| window.click(id, cx));
        self.frames();
    }

    fn escape(&mut self) {
        self.vcx.simulate_keystrokes("escape");
        self.frames();
    }

    fn found(&mut self, id: &'static str) -> bool {
        self.vcx.update(|window, _| window.try_find(id).is_some())
    }

    fn read<T>(&mut self, read: impl FnOnce(&QuillApp) -> T) -> T {
        self.app.read_with(&self.vcx, |app, _| read(app))
    }

    fn set(&mut self, write: impl FnOnce(&mut QuillApp, &mut gpui_kit::Context<QuillApp>)) {
        self.app.update(&mut self.vcx, |app, cx| {
            write(app, cx);
            cx.notify();
        });
        self.frames();
    }

    fn page(&mut self) -> Option<Page> {
        self.read(|app| app.settings.page())
    }

    fn settings_open(&mut self) -> bool {
        self.read(|app| app.settings.open())
    }

    fn open_page(&mut self, page: Page) {
        self.set(|app, cx| app.demo_settings(page, cx));
    }

    fn open_data(&mut self) {
        self.app.update_in(&mut self.vcx, |app, window, cx| {
            app.demo_ready_storage_usage(window, cx)
        });
        self.frames();
    }

    fn saved(&mut self) -> String {
        self.read(|app| {
            app.session()
                .map(|s| format!("{:?}", s.settings.media_prefs))
                .unwrap_or_default()
        })
    }
}

/// One view: how to open it, how to tell it is open, its page, and whether
/// it takes the page's place (so a wide window shows the arrow).
struct Case {
    name: &'static str,
    open: fn(&mut Ui),
    is_open: fn(&QuillApp) -> bool,
    page: Page,
    replaces_page: bool,
}

fn download_box(ui: &mut Ui) {
    ui.open_data();
    ui.click("auto-download-open-channels");
}

fn download_box_open(app: &QuillApp) -> bool {
    app.settings.auto_download_editor.is_open()
}

fn download_picker(ui: &mut Ui) {
    download_box(ui);
    ui.click("auto-download-exceptions-always");
}

fn download_picker_open(app: &QuillApp) -> bool {
    matches!(
        app.settings.auto_download_editor,
        crate::ui::dialogs::auto_download::AutoDownloadEditor::Picking { .. }
    )
}

const VIEWS: &[Case] = &[
    Case {
        name: "auto download box",
        open: download_box,
        is_open: download_box_open,
        page: Page::DataStorage,
        replaces_page: true,
    },
    Case {
        name: "clear cache question",
        open: |ui| {
            ui.open_data();
            ui.click("local-storage-clear-all");
        },
        is_open: |app| app.settings.storage_confirm == Some(StorageClear::All),
        page: Page::DataStorage,
        replaces_page: false,
    },
    Case {
        name: "reset statistics question",
        open: |ui| {
            ui.open_data();
            // Arriving from the menu seeds the demo's network usage.
            ui.set(|app, cx| app.open_data_storage(cx));
            ui.click("network-usage-reset");
        },
        is_open: |app| app.privacy.extra.network_reset == NetworkReset::Confirming,
        page: Page::DataStorage,
        replaces_page: false,
    },
    Case {
        name: "block picker",
        open: |ui| {
            ui.open_page(Page::Privacy);
            ui.click("privacy-block-add");
        },
        is_open: |app| app.privacy.layer.block_picker_open(),
        page: Page::Privacy,
        replaces_page: false,
    },
    Case {
        name: "unblock question",
        open: |ui| {
            ui.set(|app, _| app.demo_blocked_users());
            ui.open_page(Page::Privacy);
            ui.click("privacy-unblock-9000");
        },
        is_open: |app| app.privacy.layer.unblock_confirm().is_some(),
        page: Page::Privacy,
        replaces_page: false,
    },
    Case {
        name: "reset notifications question",
        open: |ui| {
            ui.open_page(Page::Notifications);
            ui.click("settings-row-reset-notifications");
        },
        is_open: |app| app.notify.notifications_confirm.is_some(),
        page: Page::Notifications,
        replaces_page: false,
    },
    Case {
        name: "sound list",
        open: |ui| {
            ui.open_page(Page::Notifications);
            ui.set(|app, _| {
                app.notify.defaults_sound_picker = Some(SoundPickerTarget::Scope(
                    NotificationSettingsScope::PrivateChats,
                ));
            });
        },
        is_open: |app| app.notify.defaults_sound_picker.is_some(),
        page: Page::Notifications,
        replaces_page: false,
    },
    Case {
        name: "notification exceptions",
        open: |ui| {
            ui.open_page(Page::Notifications);
            ui.set(|app, _| {
                app.notify.defaults_exceptions_scope = Some(NotificationSettingsScope::GroupChats);
            });
        },
        is_open: |app| app.notify.defaults_exceptions_scope.is_some(),
        page: Page::Notifications,
        replaces_page: false,
    },
    Case {
        name: "link device question",
        open: |ui| {
            ui.open_page(Page::Devices);
            ui.set(|app, _| {
                app.privacy.device_link =
                    DeviceLink::Confirm(zeroize::Zeroizing::new("tg://login?token=a".into()));
            });
        },
        is_open: |app| app.privacy.device_link.is_confirming(),
        page: Page::Devices,
        replaces_page: false,
    },
    Case {
        name: "delete wallpaper question",
        open: |ui| {
            ui.set(|app, _| {
                let session = app.demo_session.as_mut().expect("demo session");
                for dark in [false, true] {
                    session
                        .chats_state
                        .installed_backgrounds
                        .theme_mut(dark)
                        .succeed(vec![Background {
                            id: 901,
                            is_default: false,
                            is_dark: dark,
                            name: "dawn".into(),
                            file: None,
                            thumbnail: None,
                            kind: BackgroundType::Fill(BackgroundFill::Solid(1)),
                        }]);
                }
            });
            ui.open_page(Page::Appearance);
            ui.set(|app, _| app.dialogs.wallpaper_remove = Some(901));
        },
        is_open: |app| app.dialogs.wallpaper_remove.is_some(),
        page: Page::Appearance,
        replaces_page: false,
    },
];

#[derive(Clone, Copy, PartialEq)]
enum By {
    Escape,
    Arrow,
}

/// Open the view, go back once, and see that only the view went.
fn goes_back(cx: &mut TestAppContext, case: &Case, width: f32, by: By) {
    let name = format!(
        "{} at {width}px by {}",
        case.name,
        if by == By::Escape { "Escape" } else { "arrow" }
    );
    let mut ui = Ui::new(cx, width);
    (case.open)(&mut ui);
    assert!(ui.read(case.is_open), "{name}: it opened");
    let saved = ui.saved();
    match by {
        By::Escape => ui.escape(),
        By::Arrow => {
            assert!(ui.found(ARROW), "{name}: the arrow shows");
            ui.click(ARROW);
        }
    }
    assert!(!ui.read(case.is_open), "{name}: it closed");
    assert!(ui.settings_open(), "{name}: Settings stays");
    assert_eq!(ui.page(), Some(case.page), "{name}: the page stays");
    assert_eq!(ui.saved(), saved, "{name}: nothing saved");
}

/// The arrows a window has: both sizes for a view in the page's place, only
/// the narrow window's own for one inside the page.
fn arrow_widths(case: &Case) -> &'static [f32] {
    if case.replaces_page {
        &[WIDE, NARROW]
    } else {
        &[NARROW]
    }
}

macro_rules! view_tests {
    ($($test:ident => $index:expr),* $(,)?) => {$(
        mod $test {
            use super::*;

            #[gpui_kit::test]
            fn escape_wide(cx: &mut TestAppContext) {
                goes_back(cx, &VIEWS[$index], WIDE, By::Escape);
            }

            #[gpui_kit::test]
            fn escape_narrow(cx: &mut TestAppContext) {
                goes_back(cx, &VIEWS[$index], NARROW, By::Escape);
            }

            #[gpui_kit::test]
            fn arrow_narrow(cx: &mut TestAppContext) {
                goes_back(cx, &VIEWS[$index], NARROW, By::Arrow);
            }
        }
    )*};
}

view_tests!(
    auto_download_box => 0,
    clear_cache_question => 1,
    reset_statistics_question => 2,
    block_picker => 3,
    unblock_question => 4,
    reset_notifications_question => 5,
    sound_list => 6,
    notification_exceptions => 7,
    link_device_question => 8,
    delete_wallpaper_question => 9,
);

#[gpui_kit::test]
fn the_arrow_returns_from_the_download_box_in_a_wide_window(cx: &mut TestAppContext) {
    assert_eq!(arrow_widths(&VIEWS[0]), [WIDE, NARROW]);
    goes_back(cx, &VIEWS[0], WIDE, By::Arrow);
}

/// A view inside the page has its own way back there: a wide window's title
/// row gets no arrow for it.
#[gpui_kit::test]
fn a_wide_window_has_no_arrow_for_a_view_inside_the_page(cx: &mut TestAppContext) {
    let case = &VIEWS[1];
    assert_eq!(arrow_widths(case), [NARROW]);
    let mut ui = Ui::new(cx, WIDE);
    (case.open)(&mut ui);
    assert!(!ui.found(ARROW));
}

/// Picker, box, page, then (narrow) list, then out: one step each.
fn walks_out(cx: &mut TestAppContext, width: f32, by: By) {
    let mut ui = Ui::new(cx, width);
    download_picker(&mut ui);
    let saved = ui.saved();
    let back = |ui: &mut Ui| match by {
        By::Escape => ui.escape(),
        By::Arrow => ui.click(ARROW),
    };
    assert!(ui.read(download_picker_open));
    back(&mut ui);
    assert!(
        !ui.read(download_picker_open) && ui.read(download_box_open),
        "to the box"
    );
    back(&mut ui);
    assert!(!ui.read(download_box_open), "to the page");
    assert_eq!(ui.page(), Some(Page::DataStorage));
    if width == NARROW {
        back(&mut ui);
        assert!(ui.settings_open() && ui.page().is_none(), "to the list");
        assert!(!ui.found(ARROW), "the list has no arrow");
        ui.escape();
    } else {
        assert!(!ui.found(ARROW), "the page has no arrow");
        ui.escape();
    }
    assert!(!ui.settings_open(), "out of Settings");
    assert_eq!(ui.saved(), saved, "nothing saved");
}

#[gpui_kit::test]
fn escape_walks_out_of_the_picker_in_a_wide_window(cx: &mut TestAppContext) {
    walks_out(cx, WIDE, By::Escape);
}

#[gpui_kit::test]
fn escape_walks_out_of_the_picker_in_a_narrow_window(cx: &mut TestAppContext) {
    walks_out(cx, NARROW, By::Escape);
}

#[gpui_kit::test]
fn the_arrow_walks_out_of_the_picker_in_a_wide_window(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx, WIDE);
    download_picker(&mut ui);
    ui.click(ARROW);
    assert!(!ui.read(download_picker_open) && ui.read(download_box_open));
    ui.click(ARROW);
    assert!(!ui.read(download_box_open));
    assert_eq!(ui.page(), Some(Page::DataStorage));
    assert!(!ui.found(ARROW));
}

#[gpui_kit::test]
fn the_arrow_walks_out_of_the_picker_in_a_narrow_window(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx, NARROW);
    download_picker(&mut ui);
    ui.click(ARROW);
    ui.click(ARROW);
    assert!(!ui.read(download_box_open));
    assert_eq!(ui.page(), Some(Page::DataStorage));
    ui.click(ARROW);
    assert!(ui.settings_open() && ui.page().is_none());
}

/// Edits in the box, and picks its picker kept, go with the way back.
#[gpui_kit::test]
fn going_back_discards_the_edits_as_cancel_does(cx: &mut TestAppContext) {
    for by in [By::Escape, By::Arrow] {
        let mut ui = Ui::new(cx, WIDE);
        download_box(&mut ui);
        let saved = ui.saved();
        ui.click("auto-download-kind-photo");
        ui.click("auto-download-exceptions-always");
        ui.set(|app, _| {
            if let crate::ui::dialogs::auto_download::AutoDownloadEditor::Picking {
                picked, ..
            } = &mut app.settings.auto_download_editor
            {
                picked.insert(12);
            }
        });
        for _ in 0..2 {
            match by {
                By::Escape => ui.escape(),
                By::Arrow => ui.click(ARROW),
            }
        }
        assert!(!ui.read(download_box_open));
        assert_eq!(ui.saved(), saved);
    }
}

/// The search field has the focus over an open box: Escape clears the
/// search, then closes the box, then leaves as before.
fn escape_from_the_search_field(cx: &mut TestAppContext, width: f32) {
    let mut ui = Ui::new(cx, width);
    download_box(&mut ui);
    ui.app.update_in(&mut ui.vcx, |app, window, cx| {
        app.focus_settings_search(Some("notif"), window, cx)
    });
    ui.frames();
    ui.escape();
    assert_eq!(ui.read(|app| app.settings.search.selected()), 0);
    assert!(ui.read(download_box_open), "the box is still there");
    ui.escape();
    assert!(!ui.read(download_box_open));
    assert_eq!(ui.page(), Some(Page::DataStorage));
}

#[gpui_kit::test]
fn escape_from_the_search_field_keeps_the_box_wide(cx: &mut TestAppContext) {
    escape_from_the_search_field(cx, WIDE);
}

/// Results that lost the focus still cover the page: Escape clears them
/// before it touches what is under them.
#[gpui_kit::test]
fn escape_clears_unfocused_results_first(cx: &mut TestAppContext) {
    // The download box and the block picker.
    for case in [&VIEWS[0], &VIEWS[3]] {
        for width in [WIDE, NARROW] {
            let name = format!("{} at {width}", case.name);
            let mut ui = Ui::new(cx, width);
            (case.open)(&mut ui);
            ui.app.update_in(&mut ui.vcx, |app, window, cx| {
                app.focus_settings_search(Some("notif"), window, cx);
                let focus = app.settings.focus.clone();
                window.focus(&focus, cx);
            });
            ui.frames();
            ui.escape();
            assert!(ui.settings_open(), "{name}: Settings stays");
            assert!(ui.read(case.is_open), "{name}: the view stays");
            assert_eq!(query(&mut ui), "", "{name}: the results are gone");
        }
    }
}

fn query(ui: &mut Ui) -> String {
    ui.app
        .read_with(&ui.vcx, |app, cx| app.settings.search.query(cx))
}

/// A view inside the page leaves typing to the search.
#[gpui_kit::test]
fn typing_searches_while_the_block_picker_is_open(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx, WIDE);
    (VIEWS[3].open)(&mut ui);
    ui.app.update_in(&mut ui.vcx, |app, window, cx| {
        let focus = app.settings.focus.clone();
        window.focus(&focus, cx);
    });
    ui.frames();
    ui.vcx.simulate_keystrokes("n");
    ui.frames();
    assert_eq!(query(&mut ui), "n");
}

#[gpui_kit::test]
fn escape_from_the_search_field_keeps_the_box_narrow(cx: &mut TestAppContext) {
    escape_from_the_search_field(cx, NARROW);
}

/// The block picker had no way back to click; in a wide window it has its
/// own Cancel, which blocks nobody.
#[gpui_kit::test]
fn the_block_picker_has_a_cancel(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx, WIDE);
    (VIEWS[3].open)(&mut ui);
    ui.click("privacy-block-cancel");
    assert!(!ui.read(|app| app.privacy.layer.block_picker_open()));
    assert_eq!(ui.page(), Some(Page::Privacy));
}

/// Whether an open kit menu or list holds the focus.
fn popup_open(ui: &mut Ui) -> bool {
    ui.vcx
        .update(|window, _| crate::ui::esc_stack::escape_belongs_to_popover(window))
}

/// Escape closes the popup alone; the next one steps back as before.
fn popup_closes_first(ui: &mut Ui, page: Page, width: f32) {
    ui.frames();
    assert!(popup_open(ui), "it opened");
    ui.escape();
    assert!(!popup_open(ui), "it closed");
    assert!(ui.settings_open(), "Settings stays");
    assert_eq!(ui.page(), Some(page), "the page stays");
    ui.escape();
    if width == NARROW {
        assert!(ui.settings_open() && ui.page().is_none(), "then the list");
    } else {
        assert!(!ui.settings_open(), "then out of Settings");
    }
}

#[gpui_kit::test]
fn escape_closes_an_open_menu_first(cx: &mut TestAppContext) {
    for width in [WIDE, NARROW] {
        let mut ui = Ui::new(cx, width);
        ui.set(|app, _| {
            app.demo_session
                .as_mut()
                .expect("demo session")
                .settings
                .scope_notification_settings
                .insert(NotificationSettingsScope::PrivateChats, Default::default());
        });
        ui.open_page(Page::Notifications);
        ui.click("scope-mute-PrivateChats");
        popup_closes_first(&mut ui, Page::Notifications, width);
    }
}

/// Focus a kit field of the Appearance page and open it with Enter.
fn open_field(ui: &mut Ui, focus: fn(&QuillApp, &gpui_kit::App) -> gpui_kit::FocusHandle) {
    ui.open_page(Page::Appearance);
    let focus = ui.app.read_with(&ui.vcx, focus);
    ui.vcx.update(|window, cx| window.focus(&focus, cx));
    ui.frames();
    assert!(!popup_open(ui), "closed, it does not take Escape");
    ui.vcx.simulate_keystrokes("enter");
}

#[gpui_kit::test]
fn escape_closes_the_open_font_list_first(cx: &mut TestAppContext) {
    use gpui_kit::Focusable;
    for width in [WIDE, NARROW] {
        let mut ui = Ui::new(cx, width);
        open_field(&mut ui, |app, cx| {
            app.preferences.font_picker.read(cx).focus_handle(cx)
        });
        popup_closes_first(&mut ui, Page::Appearance, width);
    }
}

#[gpui_kit::test]
fn escape_closes_the_open_color_picker_first(cx: &mut TestAppContext) {
    use gpui_kit::Focusable;
    for width in [WIDE, NARROW] {
        let mut ui = Ui::new(cx, width);
        open_field(&mut ui, |app, cx| {
            app.preferences.accent_picker.read(cx).focus_handle(cx)
        });
        popup_closes_first(&mut ui, Page::Appearance, width);
    }
}
