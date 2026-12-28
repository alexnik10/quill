//! Issue #1410: "Proxy settings" on the sign-in screen opened Settings,
//! which the sign-in screen never draws.

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, px, size};

fn sign_in_via_proxy(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("wait-phone-proxy")),
            )
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("the window built the app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    // The connection pill waits out the start's quiet.
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.executor()
        .advance_clock(crate::ui::connection_pill::START_QUIET);
    (app, vcx)
}

#[gpui_kit::test]
fn the_pill_link_opens_the_proxy_list_over_sign_in(cx: &mut TestAppContext) {
    let (app, mut vcx) = sign_in_via_proxy(cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.update(|window, cx| window.click("proxy-strip-settings", cx));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    app.read_with(&vcx, |app, _| {
        assert!(app.auth_ui.proxy_list_open);
        assert!(!app.settings.open(), "no Settings window while signed out");
    });
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(vcx.update(|window, _| window.try_find("proxy-add").is_some()));

    vcx.update(|window, cx| window.click("proxy-add", cx));
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        assert!(app.settings.proxy.editor.is_some(), "the edit box opens");
    });
}

/// The box belongs to the sign-in screen: once the account is Ready it
/// is gone, and does not return if the pane connects again.
#[gpui_kit::test]
fn the_proxy_list_box_ends_with_the_sign_in_screen(cx: &mut TestAppContext) {
    let (app, mut vcx) = sign_in_via_proxy(cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.update(|window, cx| window.click("proxy-strip-settings", cx));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    assert!(app.read_with(&vcx, |app, _| app.proxy_list_box_shown()));

    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.session_mut() {
            session.auth = quill::telegram::envelope::AuthorizationState::Ready;
        }
        // What the poll does when the authorization moves on.
        app.auth_ui
            .follow_auth(&quill::telegram::envelope::AuthorizationState::Ready);
        cx.notify();
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    assert!(!app.read_with(&vcx, |app, _| app.proxy_list_box_shown()));
    assert!(!app.read_with(&vcx, |app, _| app.auth_ui.proxy_list_open));
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.session_mut() {
            session.auth = quill::telegram::envelope::AuthorizationState::WaitPhoneNumber;
        }
        cx.notify();
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    assert!(!app.read_with(&vcx, |app, _| app.proxy_list_box_shown()));
}

/// The line under the list hides itself, and a newer line is not hidden by
/// the older line's timer.
#[gpui_kit::test]
fn the_list_notice_hides_itself_after_its_own_timer(cx: &mut TestAppContext) {
    let (app, mut vcx) = sign_in_via_proxy(cx);
    vcx.run_until_parked();
    let text = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            app.settings.proxy.notice.text().map(str::to_string)
        })
    };
    app.update(&mut vcx, |app, cx| app.proxy_notice("first", cx));
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(3_000));
    vcx.run_until_parked();
    app.update(&mut vcx, |app, cx| app.proxy_notice("second", cx));
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(2_000));
    vcx.run_until_parked();
    assert_eq!(text(&app, &mut vcx).as_deref(), Some("second"));
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(3_000));
    vcx.run_until_parked();
    assert_eq!(text(&app, &mut vcx), None);
}
