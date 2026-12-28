//! What the paused row says, and the way it offers to the system's page
//! (issue #1748).

use super::{System, TEST_SYSTEM, caption, settings_page};
use crate::ui::app::QuillApp;
use crate::ui::glass::probe::SystemGlass;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, px, size};
use quill::glass::{GlassLook, Material, SolidReason};
use quill::lang::keys;
use quill::platform::os_opened_last;
use quill::settings_catalog::Page;

const SYSTEMS: [System; 3] = [System::Windows, System::Mac, System::Other];

#[test]
fn each_system_is_named_for_its_own_pause() {
    let transparency = GlassLook::Solid(SolidReason::ReduceTransparency);
    let contrast = GlassLook::Solid(SolidReason::HighContrast);
    let said = |look, theme| SYSTEMS.map(|system| caption(look, system, theme));
    assert_eq!(
        said(transparency, false),
        [
            keys::Q_PREFS_GLASS_PAUSED_TRANSPARENCY_WINDOWS,
            keys::Q_PREFS_GLASS_PAUSED_TRANSPARENCY_MACOS,
            keys::Q_PREFS_GLASS_PAUSED_TRANSPARENCY,
        ]
    );
    assert_eq!(
        said(contrast, false),
        [
            keys::Q_PREFS_GLASS_PAUSED_CONTRAST_WINDOWS,
            keys::Q_PREFS_GLASS_PAUSED_CONTRAST_MACOS,
            keys::Q_PREFS_GLASS_PAUSED_CONTRAST_SYSTEM,
        ]
    );
    // Quill's own high-contrast theme is not the system's doing.
    assert_eq!(
        said(contrast, true),
        [keys::Q_PREFS_GLASS_PAUSED_CONTRAST; 3]
    );
    for (reason, key) in [
        (SolidReason::SavingPower, keys::Q_PREFS_GLASS_PAUSED_POWER),
        (SolidReason::Unsupported, keys::Q_PREFS_GLASS_UNAVAILABLE),
        (SolidReason::Off, keys::Q_PREFS_GLASS_EFFECTS_ABOUT),
    ] {
        assert_eq!(said(GlassLook::Solid(reason), false), [key; 3]);
    }
}

#[test]
fn only_the_windows_transparency_pause_has_a_page() {
    for reason in [
        SolidReason::Off,
        SolidReason::ReduceTransparency,
        SolidReason::HighContrast,
        SolidReason::SavingPower,
        SolidReason::Unsupported,
    ] {
        for system in SYSTEMS {
            let page = settings_page(GlassLook::Solid(reason), system);
            let expected = (reason == SolidReason::ReduceTransparency && system == System::Windows)
                .then_some("ms-settings:personalization-colors");
            assert_eq!(page, expected, "{reason:?} {system:?}");
        }
    }
}

fn appearance_page(
    cx: &mut TestAppContext,
    reading: SystemGlass,
) -> (Entity<QuillApp>, VisualTestContext) {
    quill::power_saving::isolate_for_tests();
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(2400.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |a| a.material = Material::Glass);
        crate::ui::glass::set_system(reading, cx);
        app.open_settings(Some(Page::Appearance), cx);
        cx.notify();
    });
    for _ in 0..3 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
    }
    (app, vcx)
}

fn link(vcx: &mut VisualTestContext) -> bool {
    vcx.update(|window, _| {
        window
            .try_find("appearance-glass-system-settings")
            .is_some()
    })
}

#[gpui_kit::test]
fn the_link_opens_the_colors_page(cx: &mut TestAppContext) {
    TEST_SYSTEM.with(|system| system.set(Some(System::Windows)));
    let (_app, mut vcx) = appearance_page(
        cx,
        SystemGlass {
            reduce_transparency: true,
            increase_contrast: false,
        },
    );
    assert!(link(&mut vcx));
    // Nothing is launched in a test build; the target is noted.
    vcx.update(|window, cx| window.click("appearance-glass-system-settings", cx));
    vcx.run_until_parked();
    TEST_SYSTEM.with(|system| system.set(None));
    assert_eq!(
        os_opened_last().as_deref(),
        Some("ms-settings:personalization-colors")
    );
}

#[gpui_kit::test]
fn a_contrast_pause_has_no_link(cx: &mut TestAppContext) {
    TEST_SYSTEM.with(|system| system.set(Some(System::Windows)));
    let (_app, mut vcx) = appearance_page(
        cx,
        SystemGlass {
            reduce_transparency: false,
            increase_contrast: true,
        },
    );
    let shown = link(&mut vcx);
    TEST_SYSTEM.with(|system| system.set(None));
    assert!(!shown);
}
