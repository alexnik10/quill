//! GPUI tests for the 2-step login 2FA password recovery flow across UI permutations.

use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::density::Density;
use quill::glass::{GlassCoverage, GlassGroups, Glassiness};
use quill::layout_style::LayoutStyle;
use quill::settings::ThemeChoice;
use quill::state::PasswordRecovery;

fn open_signin(
    cx: &mut TestAppContext,
    demo_name: &'static str,
    width: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(width), px(760.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(demo_name)))
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("app view");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn render(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(100));
    vcx.update(|window, cx| window.render_frame(cx));
}

#[gpui_kit::test]
fn wait_password_recovery_shows_verify_then_complete_across_matrix(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-auth-recovery-ui");
    for (layout, density, glass, theme, width) in [
        (
            LayoutStyle::Classic,
            Density::Standard,
            GlassCoverage::Custom(GlassGroups::default()),
            ThemeChoice::Light,
            1100.,
        ),
        (
            LayoutStyle::Floating,
            Density::Compact,
            GlassCoverage::Notch(Glassiness::Full),
            ThemeChoice::Dark,
            540.,
        ),
    ] {
        let (app, mut vcx) = open_signin(cx, "wait-password-recovery-verified", width);
        let vcx = &mut vcx;
        render(vcx);

        app.update(vcx, |app, cx| {
            app.appearance.layout = layout;
            app.appearance.density = density;
            app.appearance.glassiness = glass;
            app.appearance.theme = theme;
            cx.notify();
        });
        render(vcx);

        // Verified stage shows Complete recovery + Back.
        vcx.update(|window, _| {
            assert!(window.find("submit-recovery-code").visible());
            assert!(window.find("cancel-recovery").visible());
            assert!(window.try_find("verify-recovery-code").is_none());
        });

        // Stepping back to CodeSent shows Verify code + Resend + Back.
        app.update(vcx, |app, cx| {
            if let Some(session) = app.demo_session.as_mut() {
                session.auth_state.password_recovery = PasswordRecovery::CodeSent;
            }
            cx.notify();
        });
        render(vcx);
        vcx.update(|window, _| {
            assert!(window.find("verify-recovery-code").visible());
            assert!(window.find("resend-recovery-code").visible());
            assert!(window.try_find("submit-recovery-code").is_none());
        });
    }
}
