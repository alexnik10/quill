//! Hiding Newsfeed the first time: a toast says it comes back in Settings,
//! and its link opens Settings landed on the switch.

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::status_note::NoteClick;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::settings_catalog::Page;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let root = quill::scratch::process_dir("quill-settings-newsfeed-link");
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    cx.update(crate::ui::bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("app view");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn hint_toast_up(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> bool {
    app.read_with(vcx, |app, _| {
        app.connection
            .toasts
            .visible()
            .is_some_and(|note| matches!(note.click(), NoteClick::OpenSetting { .. }))
    })
}

#[gpui_kit::test]
fn the_first_hide_links_to_the_switch_and_later_hides_stay_quiet(cx: &mut TestAppContext) {
    crate::ui::app_render::pin_toasts_for_tests();
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    frames(vcx);
    app.update(vcx, |app, cx| {
        app.chat_prefs.show_newsfeed = true;
        app.chat_prefs.newsfeed_hide_hint_shown = false;
        app.hide_newsfeed(cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(!app.chat_prefs.show_newsfeed);
        assert!(app.chat_prefs.newsfeed_hide_hint_shown);
    });
    assert!(vcx.debug_bounds("settings-window").is_none());
    assert!(hint_toast_up(&app, vcx));
    assert!(
        vcx.update(|window, _| window.find("status-toast-action").bounds().size.width > px(0.))
    );

    vcx.update(|window, cx| window.click("status-toast-action", cx));
    frames(vcx);
    assert!(!hint_toast_up(&app, vcx), "the link dismisses the toast");
    assert!(vcx.debug_bounds("settings-window").is_some());
    app.read_with(vcx, |app, _| {
        assert_eq!(app.settings.page(), Some(Page::Appearance));
        let arrival = app.settings.arrival.as_ref().expect("arrival");
        assert_eq!(arrival.target(), "appearance.show_newsfeed");
        assert!(arrival.landed_row().is_some(), "the switch's row was found");
    });

    app.update(vcx, |app, cx| {
        app.set_chat_prefs(cx, |c| c.show_newsfeed = true);
        app.hide_newsfeed(cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| assert!(!app.chat_prefs.show_newsfeed));
    assert!(!hint_toast_up(&app, vcx), "the hint shows once");
}
