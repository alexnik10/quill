//! Issue #1798: a notification window never takes the keyboard from the
//! composer, and takes it only for a reply being typed in the window. What
//! the platforms do natively is tested in their own crates.
use super::ViewEvent;
use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, Focusable, Modifiers, TestAppContext, VisualTestContext,
    point, px, size,
};
use quill::ids::ChatId;
use quill::notify::OsNotification;
use quill::notify::custom::NotifyPlatform;

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

/// The main window in front with a chat open and the composer focused.
fn typing(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    quill::settings::use_isolated_app_root(quill::scratch::process_dir("quill-notify-focus"));
    cx.update(gpui_kit::init);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1200.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone();
    let Some(app) = app else {
        panic!("the window builder did not run");
    };
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let chat = app.read_with(&vcx, |app, _| {
        app.demo_session
            .as_ref()
            .and_then(|session| session.chats.keys().min().copied())
            .map(ChatId)
    });
    let Some(chat) = chat else {
        panic!("the fixture has chats");
    };
    app.update_in(&mut vcx, |app, window, cx| {
        window.activate_window();
        app.delivery.windows.platform = NotifyPlatform::Windows;
        app.select_chat_with(chat, false, window, cx);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(&mut vcx);
    (app, vcx)
}

fn notify(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, chat: i64) {
    app.update(vcx, |app, cx| {
        let me = app.notification_account(None);
        let notification = OsNotification {
            chat_id: ChatId(chat),
            message_id: Some(quill::ids::MessageId(1)),
            reacted_message: None,
            topic_id: None,
            title: format!("Chat {chat}"),
            body: "Hello".into(),
        };
        app.show_custom_notification(&me, notification, None, None, false, true, cx);
    });
    frames(vcx);
}

/// Type into the main window and check the composer got it.
#[track_caller]
fn assert_typing(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, key: &str, text: &str) {
    frames(vcx);
    assert!(
        vcx.update(|window, _| window.is_window_active()),
        "the main window stays in front"
    );
    vcx.simulate_keystrokes(key);
    let (focused, value) = vcx.update(|window, cx| {
        let composer = app.read(cx).composer.read(cx);
        (
            composer.focus_handle(cx).is_focused(window),
            composer.value().to_string(),
        )
    });
    assert!(focused, "the composer keeps the focus");
    assert_eq!(value, text);
}

fn popup_of(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, chat: i64) -> AnyWindowHandle {
    let handle = app.read_with(vcx, |app, _| {
        app.delivery
            .windows
            .shown
            .iter()
            .find(|s| s.key.1 == ChatId(chat) && !s.unlinked())
            .and_then(|s| s.popup.handle())
    });
    let Some(handle) = handle else {
        panic!("no notification window for chat {chat}");
    };
    handle.into()
}

#[gpui_kit::test]
fn notification_windows_leave_the_composer_typing(cx: &mut TestAppContext) {
    let (app, mut vcx) = typing(cx);
    let vcx = &mut vcx;
    assert_typing(&app, vcx, "a", "a");

    // One opens and is sized; a second restacks and brings "Hide all".
    notify(&app, vcx, 7001);
    assert_typing(&app, vcx, "b", "ab");
    notify(&app, vcx, 7002);
    assert!(app.read_with(vcx, |app, _| app.delivery.windows.hide_all.is_some()));
    assert_typing(&app, vcx, "c", "abc");

    // One goes and the rest slide; then all go.
    app.update(vcx, |app, cx| {
        let me = app.notification_account(None);
        app.clear_custom_notifications(&me, ChatId(7001), cx);
    });
    assert_typing(&app, vcx, "d", "abcd");
    app.update(vcx, |app, cx| {
        app.notify_window_event(0, ViewEvent::HideAll, cx);
    });
    assert_typing(&app, vcx, "e", "abcde");
    app.update(vcx, |app, cx| app.close_all_notify_windows(cx));
    assert_typing(&app, vcx, "f", "abcdef");
}

#[gpui_kit::test]
fn reply_takes_the_keyboard_and_a_click_in_the_field_takes_it_back(cx: &mut TestAppContext) {
    let (app, mut vcx) = typing(cx);
    let vcx = &mut vcx;
    notify(&app, vcx, 7001);
    let handle = popup_of(&app, vcx, 7001);
    let mut popup = VisualTestContext::from_window(handle, cx);

    // Hover shows Reply, in the window's bottom-right corner.
    popup.simulate_mouse_move(point(px(160.), px(40.)), None, Modifiers::none());
    frames(&mut popup);
    frames(vcx);
    frames(&mut popup);
    popup.simulate_click(point(px(285.), px(60.)), Modifiers::none());
    frames(&mut popup);
    frames(vcx);
    frames(&mut popup);
    assert!(app.read_with(vcx, |app, _| app.delivery.windows.any_replying()));
    assert!(popup.update(|window, _| window.is_window_active()));
    popup.simulate_keystrokes("h i");

    // Back to the composer: the reply window stays up and takes nothing.
    vcx.update(|window, _| window.activate_window());
    assert_typing(&app, vcx, "a", "a");
    notify(&app, vcx, 7002);
    assert_typing(&app, vcx, "b", "ab");

    // A click in the reply field brings the keyboard back to it. The window
    // is not activated by the click itself (Windows answers
    // `MA_NOACTIVATE`), so the field asks for it.
    let height = popup.update(|window, _| window.viewport_size().height);
    popup.simulate_click(point(px(60.), height - px(16.)), Modifiers::none());
    frames(&mut popup);
    assert!(popup.update(|window, _| window.is_window_active()));
}
