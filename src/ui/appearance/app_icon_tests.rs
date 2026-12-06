//! The App icon tiles in Settings › Appearance save the choice.

use super::{IconSlot, tile_selector};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::app_icon::AppIcon;
use quill::settings_catalog::Page;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    quill::settings::use_isolated_app_root(quill::scratch::process_dir("quill-app-icon-ui"));
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    // Tall enough for the Appearance page down to the App icon row.
    let handle = cx.open_window(size(px(1200.), px(4000.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    (app, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn click_tile(vcx: &mut VisualTestContext, icon: AppIcon) {
    click_tile_in(vcx, IconSlot::App, icon);
}

fn click_tile_in(vcx: &mut VisualTestContext, slot: IconSlot, icon: AppIcon) {
    let bounds = vcx.debug_bounds(tile_selector(slot, icon)).expect("tile");
    vcx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
}

#[gpui_kit::test]
fn a_tile_saves_the_icon_for_the_next_launch(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-app-icon-picker");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    assert_eq!(QuillApp::load_appearance().app_icon, AppIcon::Classic);

    app.update(vcx, |app, cx| app.open_settings(Some(Page::Appearance), cx));
    frames(vcx);
    click_tile(vcx, AppIcon::Midnight);
    frames(vcx);
    assert_eq!(QuillApp::load_appearance().app_icon, AppIcon::Midnight);
    assert_eq!(
        app.read_with(vcx, |app, _| app.appearance.app_icon),
        AppIcon::Midnight
    );

    click_tile(vcx, AppIcon::Classic);
    frames(vcx);
    assert_eq!(QuillApp::load_appearance().app_icon, AppIcon::Classic);
}

/// With a custom picture saved, its tile picks it like any other icon,
/// and another icon keeps the picture for later.
#[gpui_kit::test]
fn the_custom_tile_picks_the_saved_picture(cx: &mut TestAppContext) {
    use quill::app_icon::custom;
    let _prefs = own_appearance_prefs("quill-app-icon-custom");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let png = std::iter::repeat_n([12u8, 140, 90, 255], 64)
        .flatten()
        .collect::<Vec<u8>>();
    let mut encoded = Vec::new();
    image::RgbaImage::from_raw(8, 8, png)
        .expect("8x8")
        .write_to(
            &mut std::io::Cursor::new(&mut encoded),
            image::ImageFormat::Png,
        )
        .expect("png");
    let folder = super::custom_folder();
    std::fs::create_dir_all(&folder).expect("folder");
    let name = custom::file_name(&encoded);
    std::fs::write(folder.join(&name), &encoded).expect("picture");
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |a| a.app_icon_custom = name.clone());
        app.open_settings(Some(Page::Appearance), cx);
    });
    frames(vcx);

    click_tile(vcx, AppIcon::Custom);
    frames(vcx);
    let saved = QuillApp::load_appearance();
    assert_eq!(
        (saved.app_icon, saved.app_icon_custom.as_str()),
        (AppIcon::Custom, name.as_str())
    );

    click_tile(vcx, AppIcon::Mint);
    frames(vcx);
    let saved = QuillApp::load_appearance();
    assert_eq!(
        (saved.app_icon, saved.app_icon_custom.as_str()),
        (AppIcon::Mint, name.as_str())
    );
}

/// The tray row chooses the tray's picture on its own, and a color tray
/// icon turns the monochrome tray icon off.
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn the_tray_row_chooses_the_tray_icon(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-tray-icon-picker");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    assert!(QuillApp::load_appearance().tray_icon_monochrome);
    app.update(vcx, |app, cx| app.open_settings(Some(Page::Appearance), cx));
    frames(vcx);
    let before = quill::tray::color_icon::revision();

    click_tile_in(vcx, IconSlot::Tray, AppIcon::Violet);
    frames(vcx);
    let saved = QuillApp::load_appearance();
    assert_eq!(
        (saved.tray_icon, saved.app_icon),
        (AppIcon::Violet, AppIcon::Classic)
    );
    assert!(
        !saved.tray_icon_monochrome,
        "a color tray icon needs the color tray"
    );
    assert!(
        quill::tray::color_icon::revision() > before,
        "the tray picture changed"
    );

    click_tile_in(vcx, IconSlot::Tray, AppIcon::Classic);
    frames(vcx);
    let saved = QuillApp::load_appearance();
    assert_eq!(saved.tray_icon, AppIcon::Classic);
    assert!(!saved.tray_icon_monochrome);

    // Re-enabling monochrome leaves color tray icon off; choosing Classic again
    // must turn monochrome back off.
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |a| a.tray_icon_monochrome = true);
    });
    frames(vcx);
    click_tile_in(vcx, IconSlot::Tray, AppIcon::Classic);
    frames(vcx);
    let saved = QuillApp::load_appearance();
    assert_eq!(saved.tray_icon, AppIcon::Classic);
    assert!(
        !saved.tray_icon_monochrome,
        "choosing Classic tray turns monochrome off"
    );
}

#[gpui_kit::test]
fn missing_custom_file_falls_back_to_classic_artwork(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-app-icon-missing-file");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.app_icon = AppIcon::Custom;
            a.app_icon_custom = "custom-deadbeefdeadbeef.png".into();
        });
        app.open_settings(Some(Page::Appearance), cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(super::custom_file(&app.appearance), None);
        assert_eq!(
            super::app_icon_artwork(&app.appearance),
            quill::app_icon::Artwork::Shipped(AppIcon::Classic)
        );
    });
}
