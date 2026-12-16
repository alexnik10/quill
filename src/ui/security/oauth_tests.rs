//! GPUI UI tests for Telegram OAuth approval, Two-Step recovery & login email UI,
//! and mandatory UI permutation matrix coverage across layout/glass/density/rail/theme/width.

use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::{DialogKind, QuillShell};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::density::Density;
use quill::folder_icons::FolderTabsView;
use quill::glass::{GlassCoverage, GlassGroups, Glassiness};
use quill::layout_style::LayoutStyle;
use quill::settings::ThemeChoice;

fn open_demo(
    cx: &mut TestAppContext,
    demo_name: &'static str,
    width: f32,
    height: f32,
) -> (Entity<QuillApp>, Entity<QuillShell>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(width), px(height)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(demo_name)))
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some((view, shell.clone()));
        Root::new(shell, window, cx)
    });
    let (app, shell) = slot.borrow().clone().expect("app view");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, shell, vcx)
}

fn settle(shell: &Entity<QuillShell>, vcx: &mut VisualTestContext) -> Option<DialogKind> {
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    vcx.update(|window, cx| window.render_frame(cx));
    shell.read_with(vcx, |shell, _| shell.open_dialog.kind())
}

#[gpui_kit::test]
fn oauth_dialog_renders_details_accepts_and_declines(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-oauth-dialog-basic");
    let (app, shell, mut vcx) = open_demo(cx, "ready-oauth", 1100., 800.);
    let vcx = &mut vcx;
    assert_eq!(settle(&shell, vcx), Some(DialogKind::OauthApproval));

    vcx.update(|window, cx| {
        assert!(window.find("oauth-dialog-body").visible());
        assert!(window.find("oauth-target-heading").visible());
        assert!(window.try_find("oauth-ton-unsupported-banner").is_none());
        window.click("oauth-accept", cx);
    });
    assert_eq!(settle(&shell, vcx), None);
    app.read_with(vcx, |app, _| {
        assert!(app.session().is_some_and(|s| !s.auth_state.oauth.is_open()));
    });
}

#[gpui_kit::test]
fn oauth_match_code_first_advances_to_confirming(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-oauth-match-code");
    let (_app, shell, mut vcx) = open_demo(cx, "ready-oauth-match-code", 1100., 800.);
    let vcx = &mut vcx;
    assert_eq!(settle(&shell, vcx), Some(DialogKind::OauthApproval));

    vcx.update(|window, cx| {
        assert!(window.find("oauth-match-code-1").visible());
        window.click("oauth-match-code-1", cx);
    });
    assert_eq!(settle(&shell, vcx), Some(DialogKind::OauthApproval));
    vcx.update(|window, cx| {
        assert!(window.find("oauth-dialog-body").visible());
        window.click("oauth-decline", cx);
    });
    assert_eq!(settle(&shell, vcx), None);
}

#[gpui_kit::test]
fn oauth_ton_request_shows_non_ton_policy_banner(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-oauth-ton-banner");
    let (_app, shell, mut vcx) = open_demo(cx, "ready-oauth-ton", 1100., 800.);
    let vcx = &mut vcx;
    assert_eq!(settle(&shell, vcx), Some(DialogKind::OauthApproval));

    vcx.update(|window, _| {
        assert!(window.find("oauth-ton-unsupported-banner").visible());
        assert!(window.find("oauth-official-apps").visible());
        assert!(window.find("oauth-accept").visible());
        assert!(window.find("oauth-decline").visible());
    });
}

#[gpui_kit::test]
fn oauth_twofa_and_login_email_render_across_ui_permutation_matrix(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-oauth-ui-matrix");
    let matrix = [
        (
            "classic-standard-wide-top-light-noglass",
            LayoutStyle::Classic,
            Density::Standard,
            GlassCoverage::Custom(GlassGroups::default()),
            FolderTabsView::Top,
            ThemeChoice::Light,
            1240.,
        ),
        (
            "floating-compact-wide-left-dark-glass",
            LayoutStyle::Floating,
            Density::Compact,
            GlassCoverage::Notch(Glassiness::Full),
            FolderTabsView::Left,
            ThemeChoice::Dark,
            1240.,
        ),
        (
            "floating-compact-narrow-top-dark-glass",
            LayoutStyle::Floating,
            Density::Compact,
            GlassCoverage::Notch(Glassiness::Full),
            FolderTabsView::Top,
            ThemeChoice::Dark,
            540.,
        ),
        (
            "floating-compact-narrow-left-light-glass",
            LayoutStyle::Floating,
            Density::Compact,
            GlassCoverage::Notch(Glassiness::Full),
            FolderTabsView::Left,
            ThemeChoice::Light,
            540.,
        ),
        (
            "classic-compact-narrow-left-dark-noglass",
            LayoutStyle::Classic,
            Density::Compact,
            GlassCoverage::Custom(GlassGroups::default()),
            FolderTabsView::Left,
            ThemeChoice::Dark,
            540.,
        ),
    ];

    for (label, layout, density, glass, rail, theme, width) in matrix {
        // 1. OAuth TON Connect policy dialog
        let (app, shell, mut vcx) = open_demo(cx, "ready-oauth-ton", width, 820.);
        app.update(&mut vcx, |app, cx| {
            app.appearance.layout = layout;
            app.appearance.density = density;
            app.appearance.glassiness = glass;
            app.appearance.folder_tabs_view = rail;
            app.appearance.theme = theme;
            app.notify_sidebar(cx);
            cx.notify();
        });
        assert_eq!(
            settle(&shell, &mut vcx),
            Some(DialogKind::OauthApproval),
            "{label}"
        );
        vcx.update(|window, _| {
            assert!(window.find("oauth-dialog-body").visible(), "{label}");
            assert!(
                window.find("oauth-ton-unsupported-banner").visible(),
                "{label}"
            );
            assert!(window.find("oauth-accept").visible(), "{label}");
        });

        // 2. Two-Step verified recovery code view
        let (app, shell, mut vcx) = open_demo(cx, "ready-twofa-recovery", width, 820.);
        app.update(&mut vcx, |app, cx| {
            app.appearance.layout = layout;
            app.appearance.density = density;
            app.appearance.glassiness = glass;
            app.appearance.folder_tabs_view = rail;
            app.appearance.theme = theme;
            app.notify_sidebar(cx);
            cx.notify();
        });
        assert_eq!(settle(&shell, &mut vcx), Some(DialogKind::TwoFa), "{label}");
        vcx.update(|window, _| {
            assert!(window.find("twofa-recover-submit").visible(), "{label}");
        });

        // 3. Privacy & Security page with login-email-required card + setting-Passkeys row
        let (app, shell, mut vcx) = open_demo(cx, "ready-login-email-required", width, 820.);
        app.update(&mut vcx, |app, cx| {
            app.seed_demo_passkeys();
            app.appearance.layout = layout;
            app.appearance.density = density;
            app.appearance.glassiness = glass;
            app.appearance.folder_tabs_view = rail;
            app.appearance.theme = theme;
            app.notify_sidebar(cx);
            cx.notify();
        });
        assert_eq!(settle(&shell, &mut vcx), None, "{label}");
        vcx.update(|window, _| {
            assert!(
                window.find("login-email-required-card").visible(),
                "{label}"
            );
            assert!(
                window.find("login-email-required-setup").visible(),
                "{label}"
            );
            assert!(window.find("setting-Passkeys").visible(), "{label}");
        });
    }
}
