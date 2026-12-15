//! The auto-spam bar (TDLib 1.8.72) against the `ready-auto-spam` demo: it
//! replaces the add/block bar, gives way to a join-request bar, "Not spam"
//! is off while a request for the chat is out, and its buttons act.
use super::super::auto_spam_demo::SPAM_CHAT;
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::{DialogKind, QuillShell};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, px, size,
};
use quill::ids::RequestId;
use quill::telegram::envelope::ChatActionBar;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, Entity<QuillShell>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("ready-auto-spam")),
            )
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some((view, shell.clone()));
        Root::new(shell, window, cx)
    });
    let (app, shell) = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw(&mut vcx);
    (app, shell, vcx)
}

fn redraw(vcx: &mut VisualTestContext) {
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
    vcx.run_until_parked();
}

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let at = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
        .center();
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    redraw(vcx);
}

fn marked(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> bool {
    app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.chats.get(&SPAM_CHAT.0))
            .is_some_and(|chat| chat.is_marked_as_spam)
    })
}

fn edit(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    f: impl FnOnce(&mut quill::state::Session),
) {
    app.update_in(vcx, |app, _, cx| {
        f(app.demo_session.as_mut().expect("demo session"));
        cx.notify();
    });
    redraw(vcx);
}

#[gpui_kit::test]
fn the_spam_bar_takes_the_place_of_the_add_block_bar(cx: &mut TestAppContext) {
    let (app, _shell, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    assert!(vcx.debug_bounds("auto-spam-about").is_some());
    assert!(vcx.debug_bounds("auto-spam-block").is_some());
    assert!(vcx.debug_bounds("auto-spam-not-spam").is_some());
    // A join-request bar comes first, as in tdesktop.
    edit(&app, vcx, |s| {
        s.set_chat_action_bar(
            SPAM_CHAT.0,
            Some(ChatActionBar::JoinRequest {
                title: "Group".into(),
                is_channel: false,
                request_date: 1,
            }),
        );
    });
    assert!(vcx.debug_bounds("auto-spam-about").is_none());
    // Without the mark the add/block bar is back.
    edit(&app, vcx, |s| {
        s.set_chat_action_bar(
            SPAM_CHAT.0,
            Some(ChatActionBar::ReportAddBlock {
                can_unarchive: true,
            }),
        );
        if let Some(chat) = s.chats.get_mut(&SPAM_CHAT.0) {
            chat.is_marked_as_spam = false;
        }
    });
    assert!(vcx.debug_bounds("auto-spam-about").is_none());
    assert!(vcx.debug_bounds("auto-spam-not-spam").is_none());
}

#[gpui_kit::test]
fn not_spam_removes_the_mark(cx: &mut TestAppContext) {
    let (app, _shell, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    click(vcx, "auto-spam-not-spam");
    assert!(!marked(&app, vcx));
    assert!(vcx.debug_bounds("auto-spam-about").is_none());
}

#[gpui_kit::test]
fn not_spam_is_off_while_a_request_for_the_chat_is_out(cx: &mut TestAppContext) {
    let (app, _shell, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    edit(&app, vcx, |s| {
        s.chats_state.not_spam_asks.begin(RequestId(9), SPAM_CHAT);
    });
    click(vcx, "auto-spam-not-spam");
    assert!(marked(&app, vcx), "a disabled button sends nothing");
    assert!(vcx.debug_bounds("auto-spam-about").is_some());
}

#[gpui_kit::test]
fn block_opens_the_block_box_for_the_user(cx: &mut TestAppContext) {
    let (app, shell, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    click(vcx, "auto-spam-block");
    shell.read_with(vcx, |shell, _| {
        assert_eq!(shell.open_dialog, Some(DialogKind::BlockBar));
    });
    app.read_with(vcx, |app, _| {
        let dialog = app.dialogs.block_bar_dialog.as_ref().expect("block box");
        assert_eq!(dialog.chat_id, SPAM_CHAT);
        assert_eq!(dialog.user_id, SPAM_CHAT.0);
        assert_eq!(dialog.report, Some(true));
    });
}
