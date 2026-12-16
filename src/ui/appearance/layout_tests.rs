//! The layout choice in the UI: the Appearance picker saves it, every
//! window reads its chrome from its own width, and a narrow window draws
//! Classic whatever was chosen.

use super::tile_selector;
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::layout_style::{CLASSIC, Chrome, FLOATING, LayoutStyle};
use quill::settings_catalog::Page;

/// A tile is a radio's content, found by its debug selector.
fn click_tile(vcx: &mut VisualTestContext, style: LayoutStyle) {
    let bounds = vcx.debug_bounds(tile_selector(style)).expect("tile");
    vcx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
}

fn new_app(cx: &mut TestAppContext, width: f32) -> (Entity<QuillApp>, VisualTestContext) {
    quill::settings::use_isolated_app_root(quill::scratch::process_dir("quill-layout-ui"));
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    // Tall enough for the Appearance page down to the layout row.
    let handle = cx.open_window(size(px(width), px(1900.)), move |window, cx| {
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

fn chrome(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Chrome {
    app.read_with(vcx, |app, _| app.chrome())
}

#[gpui_kit::test]
fn the_picker_saves_the_layout_and_the_window_follows_it(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-layout-picker");
    let (app, mut vcx) = new_app(cx, 1200.);
    let vcx = &mut vcx;
    assert_eq!(chrome(&app, vcx), Chrome::CLASSIC);

    app.update(vcx, |app, cx| app.open_settings(Some(Page::Appearance), cx));
    frames(vcx);
    click_tile(vcx, LayoutStyle::Floating);
    frames(vcx);
    assert_eq!(QuillApp::load_appearance().layout, LayoutStyle::Floating);
    assert_eq!(chrome(&app, vcx).metrics, &FLOATING);

    click_tile(vcx, LayoutStyle::Classic);
    frames(vcx);
    assert_eq!(QuillApp::load_appearance().layout, LayoutStyle::Classic);
    assert_eq!(chrome(&app, vcx), Chrome::CLASSIC);
}

#[gpui_kit::test]
fn a_window_of_600_or_under_draws_classic_with_floating_chosen(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-layout-narrow");
    let (app, mut vcx) = new_app(cx, 600.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| appearance.layout = LayoutStyle::Floating);
    });
    frames(vcx);
    assert_eq!(chrome(&app, vcx), Chrome::CLASSIC);

    // Each window answers from its own width: the cell the render wrote.
    let metrics = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.update(vcx, |app, _| app.chrome_metrics())
    };
    app.update(vcx, |app, _| app.slices.window.width.set(px(1200.)));
    assert_eq!(metrics(&app, vcx), &FLOATING);
    app.update(vcx, |app, _| app.slices.window.width.set(px(601.)));
    assert_eq!(metrics(&app, vcx), &FLOATING);
    app.update(vcx, |app, _| app.slices.window.width.set(px(600.)));
    assert_eq!(metrics(&app, vcx), &CLASSIC);
    // Rows follow the window too: Quill's at 600, Web K's from 601.
    let rows = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.update(vcx, |app, _| app.row_density().row_base)
    };
    assert_eq!(rows(&app, vcx), quill::density::STANDARD.row_base);
    app.update(vcx, |app, _| app.slices.window.width.set(px(601.)));
    assert_eq!(rows(&app, vcx), quill::density::STANDARD_WEBK.row_base);
}

/// A layout change goes through the step that lays the open lists out
/// again (`appearance_layout_changed`): Floating's rows have other sizes.
#[test]
fn the_layout_is_a_row_layout_setting() {
    use crate::ui::appearance::density::RowLayout;
    let classic = quill::settings::AppearancePrefs::default();
    let floating = quill::settings::AppearancePrefs {
        layout: LayoutStyle::Floating,
        ..classic.clone()
    };
    assert!(RowLayout::of(&classic) != RowLayout::of(&floating));
}

/// The wallpaper offer: only with Floating chosen and no wallpaper at all;
/// pressing it sets the account's wallpaper and the row goes; Classic has
/// none. No state of its own.
#[gpui_kit::test]
fn floating_without_a_wallpaper_offers_one(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-layout-offer");
    let (app, mut vcx) = new_app(cx, 1200.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| app.open_settings(Some(Page::Appearance), cx));
    frames(vcx);
    assert!(
        vcx.debug_bounds("layout-wallpaper-offer").is_none(),
        "Classic"
    );

    click_tile(vcx, LayoutStyle::Floating);
    frames(vcx);
    let offer = vcx.debug_bounds("layout-wallpaper-offer").expect("offered");
    let picker = vcx
        .debug_bounds(tile_selector(LayoutStyle::Floating))
        .expect("picker");
    assert!(offer.top() > picker.top(), "under the picker");

    vcx.update(|window, cx| window.click("layout-wallpaper-use", cx));
    frames(vcx);
    assert_eq!(
        QuillApp::load_appearance().wallpaper,
        quill::settings::WallpaperSource::Telegram
    );
    assert!(
        vcx.debug_bounds("layout-wallpaper-offer").is_none(),
        "taken"
    );

    // A wallpaper chosen another way hides it too; back to the theme's
    // and Classic, it stays hidden.
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.wallpaper = quill::settings::WallpaperSource::Theme
        });
    });
    frames(vcx);
    assert!(vcx.debug_bounds("layout-wallpaper-offer").is_some());
    click_tile(vcx, LayoutStyle::Classic);
    frames(vcx);
    assert!(vcx.debug_bounds("layout-wallpaper-offer").is_none());
}

/// The battery saver flattens Floating's cards: no shadow while the system
/// forces power saving, the shadow back once it stops.
#[gpui_kit::test]
fn battery_saving_flattens_floating(cx: &mut TestAppContext) {
    use quill::layout_style::Elevation;
    quill::power_saving::isolate_for_tests();
    let _prefs = own_appearance_prefs("quill-layout-battery");
    let (app, mut vcx) = new_app(cx, 1200.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| appearance.layout = LayoutStyle::Floating);
    });
    frames(vcx);
    let roomy = chrome(&app, vcx);
    assert_eq!(roomy.metrics, &FLOATING);
    assert!(roomy.elevation != Elevation::Flat, "shadowed at rest");

    // The watcher refreshes the windows on a change; the next frame
    // resolves the chrome again.
    quill::battery_saving::set_state(Some(true));
    vcx.update(|_, cx| cx.refresh_windows());
    frames(vcx);
    let saving = chrome(&app, vcx);
    assert_eq!(saving.metrics, &FLOATING);
    assert_eq!(saving.elevation, Elevation::Flat);

    quill::battery_saving::set_state(Some(false));
    vcx.update(|_, cx| cx.refresh_windows());
    frames(vcx);
    assert_eq!(chrome(&app, vcx), roomy);
}

#[gpui_kit::test]
fn custom_ui_scale_slider_applies_and_persists_intermediate_steps(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-scale-slider");
    let (app, mut vcx) = new_app(cx, 1200.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| app.open_settings(Some(Page::Appearance), cx));
    frames(vcx);

    // Move the slider to 120% (intermediate step not in old fixed presets).
    let slider = app.read_with(vcx, |app, _| {
        app.preferences
            .scale_slider
            .as_ref()
            .expect("scale slider built")
            .1
            .clone()
    });
    vcx.update(|window, cx| {
        slider.update(cx, |s, cx| {
            s.set_value(120.0, window, cx);
            cx.emit(gpui_kit::component::slider::SliderEvent::Change(
                gpui_kit::component::slider::SliderValue::Single(120.0),
            ));
        });
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(app.appearance.interface_scale_pct, 120);
    });
    assert_eq!(QuillApp::load_appearance().interface_scale_pct, 120);
}

#[gpui_kit::test]
fn disable_chat_wallpaper_toggle_clears_wallpaper_across_modes(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-disable-wallpaper");
    let (app, mut vcx) = new_app(cx, 1200.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.wallpaper = quill::settings::WallpaperSource::Color(0x112233);
        });
    });
    frames(vcx);
    app.read_with(vcx, |app, cx| {
        assert!(app.chat_look(None, cx).wallpaper.is_some());
    });

    for (dark, layout, material) in [
        (false, LayoutStyle::Classic, quill::glass::Material::Solid),
        (true, LayoutStyle::Floating, quill::glass::Material::Glass),
    ] {
        app.update(vcx, |app, cx| {
            app.set_appearance(cx, |a| {
                a.theme = if dark {
                    quill::settings::ThemeChoice::Dark
                } else {
                    quill::settings::ThemeChoice::Light
                };
                a.layout = layout;
                a.material = material;
                a.disable_chat_wallpaper = true;
            });
        });
        frames(vcx);
        app.read_with(vcx, |app, cx| {
            assert!(
                app.chat_look(None, cx).wallpaper.is_none(),
                "wallpaper must be disabled in dark={dark} layout={layout:?} material={material:?}"
            );
        });
    }
    assert!(QuillApp::load_appearance().disable_chat_wallpaper);

    // Explicitly selecting a wallpaper swatch re-enables wallpapers.
    app.update(vcx, |app, cx| app.open_settings(Some(Page::Appearance), cx));
    frames(vcx);
    vcx.update(|window, cx| window.click("appearance-wallpaper-17212b", cx));
    frames(vcx);
    app.read_with(vcx, |app, cx| {
        assert!(!app.appearance.disable_chat_wallpaper);
        assert_eq!(
            app.appearance.wallpaper,
            quill::settings::WallpaperSource::Color(0x17212b)
        );
        assert!(app.chat_look(None, cx).wallpaper.is_some());
    });
    assert!(!QuillApp::load_appearance().disable_chat_wallpaper);

    // Settings search finds the disable chat wallpapers entry.
    let ctx = quill::settings_catalog::SearchContext {
        text: &quill::lang::tr,
        english: &quill::lang::english,
        platform: quill::settings_catalog::Platforms::current(),
        recent: &[],
        agent_access: false,
    };
    let hits = quill::settings_catalog::search("Disable chat wallpapers", &ctx);
    assert!(
        hits.iter()
            .any(|hit| hit.target.id() == "appearance.disable_chat_wallpaper"),
        "expected appearance.disable_chat_wallpaper in settings search hits"
    );
}
