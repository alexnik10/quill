//! The scrollbar of the settings window's scroll areas (issue 1768), read
//! from what the frame painted and taken with real pointer events.

use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::scroll_bar::tests::{
    bounds, drag_scrolls, frames, init_with_bars, show_bars, thumb,
};
use crate::ui::shell::QuillShell;
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size,
};
use quill::density::Density;
use quill::layout_style::LayoutStyle;
use quill::settings_catalog::Page;

fn open(cx: &mut TestAppContext, width: f32, height: f32) -> (Entity<QuillApp>, VisualTestContext) {
    let root = quill::scratch::process_dir("quill-settings-window");
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    init_with_bars(cx, ScrollbarMode::Always);
    cx.update(crate::ui::bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(width), px(height)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn show_page(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, page: Page) {
    app.update(vcx, |app, cx| {
        app.demo_settings(page, cx);
        app.show_settings_page(page, cx);
    });
    frames(vcx);
}

fn offset(app: &Entity<QuillApp>, vcx: &VisualTestContext, page: Page) -> f32 {
    app.read_with(vcx, |app, _| {
        f32::from(app.settings_scroll(page).offset().y)
    })
}

/// Every area on screen: a long page, a long sub page, long search results.
fn long_areas(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, case: &str) {
    show_page(app, vcx, Page::Appearance);
    assert_eq!(offset(app, vcx, Page::Appearance), 0.);
    drag_scrolls(vcx, "settings-page-appearance", &format!("{case}: a page"));
    let scrolled = offset(app, vcx, Page::Appearance);
    assert!(scrolled < -20., "{case}: the page scrolled {scrolled}");
    // Another page starts at its top, as before.
    show_page(app, vcx, Page::Chats);
    show_page(app, vcx, Page::Appearance);
    assert_eq!(offset(app, vcx, Page::Appearance), 0., "{case}");

    // A page keeps its place under its sub page, which has its own.
    show_page(app, vcx, Page::Advanced);
    drag_scrolls(vcx, "settings-page-advanced", &format!("{case}: a parent"));
    let parent = offset(app, vcx, Page::Advanced);
    let sub = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.update(vcx, |app, cx| {
            app.show_settings_sub(super::SubPage::Experimental, cx);
        });
        frames(vcx);
    };
    sub(app, vcx);
    assert_eq!(offset(app, vcx, Page::Advanced), 0., "{case}: at its top");
    drag_scrolls(
        vcx,
        "settings-page-advanced",
        &format!("{case}: a sub page"),
    );
    app.update(vcx, |app, cx| app.show_settings_page(Page::Advanced, cx));
    frames(vcx);
    assert_eq!(offset(app, vcx, Page::Advanced), parent, "{case}: kept");

    show_page(app, vcx, Page::Account);
    app.update_in(vcx, |app, window, cx| {
        app.focus_settings_search(Some("e"), window, cx)
    });
    frames(vcx);
    drag_scrolls(vcx, "settings-search-results", &format!("{case}: search"));
    app.update_in(vcx, |app, window, cx| app.clear_settings_search(window, cx));
    frames(vcx);
}

fn dress(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    layout: LayoutStyle,
    density: Density,
) {
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.layout = layout;
            a.density = density;
        });
    });
    frames(vcx);
}

#[gpui_kit::test]
fn a_long_page_has_a_scrollbar_that_drags(cx: &mut TestAppContext) {
    // The Advanced page has the Agent access row only while the process's
    // one switch is off: hold it, or the page changes height mid-test.
    let _switch = quill::locks::lock_or_recover(&crate::ui::agent_state::TEST_LOCK);
    let _prefs = own_appearance_prefs("quill-settings-bar-long");
    for layout in [LayoutStyle::Classic, LayoutStyle::Floating] {
        for (width, density) in [(1400., Density::Standard), (380., Density::Compact)] {
            // Low enough that every one of the three runs over.
            let (app, mut vcx) = open(cx, width, 340.);
            let vcx = &mut vcx;
            dress(&app, vcx, layout, density);
            show_bars(vcx);
            let case = format!("{layout:?} {width} {density:?}");
            long_areas(&app, vcx, &case);
        }
    }
}

#[gpui_kit::test]
fn a_page_that_fits_has_none(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-settings-bar-short");
    for layout in [LayoutStyle::Classic, LayoutStyle::Floating] {
        for width in [1400., 380.] {
            let (app, mut vcx) = open(cx, width, 6000.);
            let vcx = &mut vcx;
            dress(&app, vcx, layout, Density::Standard);
            show_bars(vcx);
            let case = format!("{layout:?} {width}");
            show_page(&app, vcx, Page::Power);
            let area = bounds(vcx, "settings-page-power");
            assert_eq!(thumb(vcx, area), None, "{case}: a page");
            app.update(vcx, |app, cx| {
                app.show_settings_page(Page::Advanced, cx);
                app.show_settings_sub(super::SubPage::Experimental, cx);
            });
            frames(vcx);
            let area = bounds(vcx, "settings-page-advanced");
            assert_eq!(thumb(vcx, area), None, "{case}: a sub page");
            app.update_in(vcx, |app, window, cx| {
                app.focus_settings_search(Some("zoom"), window, cx)
            });
            frames(vcx);
            let area = bounds(vcx, "settings-search-results");
            assert_eq!(thumb(vcx, area), None, "{case}: search");
        }
    }
}

#[gpui_kit::test]
fn a_privacy_screen_has_the_same_bar(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-settings-bar-privacy");
    for layout in [LayoutStyle::Classic, LayoutStyle::Floating] {
        for (height, long) in [(260., true), (2000., false)] {
            let (app, mut vcx) = open(cx, 1100., 2000.);
            let vcx = &mut vcx;
            dress(&app, vcx, layout, Density::Standard);
            show_bars(vcx);
            show_page(&app, vcx, Page::Privacy);
            vcx.update(|window, cx| window.click("privacy-rule-userPrivacySettingShowStatus", cx));
            frames(vcx);
            vcx.simulate_resize(size(px(1100.), px(height)));
            frames(vcx);
            let case = format!("{layout:?} {height}");
            if long {
                drag_scrolls(vcx, "privacy-dialog-body", &case);
                assert!(
                    app.read_with(vcx, |app, _| app.privacy.layer.editor().is_some()),
                    "{case}: the drag keeps the screen open"
                );
            } else {
                let area = bounds(vcx, "privacy-dialog-body");
                assert_eq!(thumb(vcx, area), None, "{case}");
            }
        }
    }
}

/// A click beside the bar, at the right end of a row, still opens the row,
/// with the widest bar a style file can ask for.
#[gpui_kit::test]
fn a_wide_bar_leaves_the_rows_to_the_pointer(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-settings-bar-wide");
    let dir = quill::scratch::process_dir("quill-style-settings-bar");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("mine.quill-style");
    for base in ["classic", "floating"] {
        for width in [1400., 380.] {
            let (app, mut vcx) = open(cx, width, 340.);
            let vcx = &mut vcx;
            let body =
                format!("format: 1;\nbase: {base}; scrollbar.width: 14; scrollbar.inset: 8;");
            std::fs::write(&file, body).expect("write");
            let path = file.clone();
            app.update(vcx, |app, cx| app.follow_named_file(path, cx));
            frames(vcx);
            show_bars(vcx);
            let case = format!("{base} {width}");
            show_page(&app, vcx, Page::Account);
            drag_scrolls(vcx, "settings-page-account", &case);
            let area = bounds(vcx, "settings-page-account");
            let bar = thumb(vcx, area).expect("a bar");
            assert!(bar.size.width >= 13., "{case}: {bar:?}");
            // The row's last pixels, scrolled into view.
            app.update(vcx, |app, cx| {
                let scroll = app.settings_scroll(Page::Account);
                scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
            });
            frames(vcx);
            let row = |vcx: &mut VisualTestContext| {
                vcx.update(|window, _| window.find("settings-row-name").bounds())
            };
            let below = row(vcx).bottom() - area.bottom() + px(20.);
            app.update(vcx, |app, cx| {
                let scroll = app.settings_scroll(Page::Account);
                scroll.set_offset(point(px(0.), -below.max(px(0.))));
                cx.notify();
            });
            frames(vcx);
            let row = row(vcx);
            assert!(
                f32::from(row.right()) < bar.origin.x,
                "{case}: the row ends before the bar ({row:?}, {bar:?})"
            );
            vcx.simulate_click(
                point(row.right() - px(3.), row.center().y),
                Modifiers::default(),
            );
            frames(vcx);
            assert!(
                vcx.update(|window, cx| window.has_active_dialog(cx)),
                "{case}: the row opened"
            );
        }
    }
}
