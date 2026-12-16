#![cfg(test)]
#![cfg(feature = "demo-capture")]
//! A pinned-chat drag ends with the rows that drive it (round 18 B #2, #4):
//! Contacts, Calls or search taking the rows' place, or another folder or
//! the archive, end it unsaved, so its release never sends an order for a
//! list the user cannot see.

use crate::ui::app::{ChatListFilter, QuillApp};
use crate::ui::chat_list_state::SidebarTab;
use crate::ui::chat_row::PinnedChatDrag;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::ids::ChatId;

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

/// The ready chat list with its first two main-list chats pinned; their ids.
fn open(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext, Vec<i64>) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    // A drag only runs in an active window: one that is not ends it.
    vcx.update(|window, _| window.activate_window());
    frames(&mut vcx);
    let pinned = app.update(&mut vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("a demo session");
        let mut ids: Vec<i64> = session
            .chats
            .values()
            .filter(|chat| chat.in_main_list())
            .map(|chat| chat.id.0)
            .collect();
        ids.sort_unstable();
        ids.truncate(2);
        for (order, id) in ids.iter().enumerate() {
            if let Some(chat) = session.chats.get_mut(id) {
                let position = chat.main.get_or_insert_with(Default::default);
                position.is_pinned = true;
                position.order = i64::MAX - order as i64;
            }
        }
        session.pinned_chat_ids(false)
    });
    assert_eq!(pinned.len(), 2, "two pinned chats to drag");
    (app, vcx, pinned)
}

fn drag(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, chat: i64, y: f32) {
    app.update(vcx, |app, cx| {
        let drag = PinnedChatDrag {
            chat_id: ChatId(chat),
            archived: false,
        };
        app.pin_drag_move(&drag, y, cx);
    });
}

fn pinned_order(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Vec<i64> {
    app.read_with(vcx, |app, _| {
        app.demo_session
            .as_ref()
            .map(|session| session.pinned_chat_ids(false))
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
fn contacts_over_the_rows_end_a_pinned_drag_unsaved(cx: &mut TestAppContext) {
    let (app, mut vcx, pinned) = open(cx);
    let first = *pinned.first().expect("a pinned chat");
    drag(&app, &mut vcx, first, 10.0);
    drag(&app, &mut vcx, first, 200.0);
    assert!(app.read_with(&vcx, |app, _| app.chat_list.pin.drag().is_some()));
    // Cmd+J while the button is held: the rows give way to Contacts.
    app.update(&mut vcx, |app, cx| {
        app.chat_list.show_tab(SidebarTab::Contacts);
        cx.notify();
    });
    frames(&mut vcx);
    assert!(
        app.read_with(&vcx, |app, _| app.chat_list.pin.drag().is_none()),
        "the drag ends with its rows"
    );
    // Back to the rows: the next release on them sends nothing.
    app.update(&mut vcx, |app, cx| {
        app.chat_list.tab = SidebarTab::Chats;
        app.finish_pin_drag(cx);
    });
    frames(&mut vcx);
    assert_eq!(
        pinned_order(&app, &mut vcx),
        pinned,
        "the order is unchanged"
    );
}

#[gpui_kit::test]
fn another_folder_ends_a_pinned_drag_unsaved(cx: &mut TestAppContext) {
    let (app, mut vcx, pinned) = open(cx);
    let first = *pinned.first().expect("a pinned chat");
    drag(&app, &mut vcx, first, 10.0);
    drag(&app, &mut vcx, first, 200.0);
    app.update(&mut vcx, |app, _| {
        app.set_chat_list_view(ChatListFilter::Archived, None);
    });
    assert!(app.read_with(&vcx, |app, _| app.chat_list.pin.drag().is_none()));
    // Moving on in the archive does not start the main list's drag again.
    drag(&app, &mut vcx, first, 240.0);
    assert!(
        app.read_with(&vcx, |app, _| app.chat_list.pin.drag().is_none()),
        "the main list's drag does not run over the archive"
    );
    app.update(&mut vcx, |app, cx| app.finish_pin_drag(cx));
    assert_eq!(
        pinned_order(&app, &mut vcx),
        pinned,
        "the order is unchanged"
    );
}

/// The poll's fall-back when the selected folder is deleted from another
/// device moves the view through the same mover as a tap on a tab.
#[gpui_kit::test]
fn a_folder_deleted_remotely_ends_a_pinned_drag_unsaved(cx: &mut TestAppContext) {
    let (app, mut vcx, pinned) = open(cx);
    let first = *pinned.first().expect("a pinned chat");
    drag(&app, &mut vcx, first, 10.0);
    drag(&app, &mut vcx, first, 200.0);
    assert!(app.read_with(&vcx, |app, _| app.chat_list.pin.drag().is_some()));
    app.update(&mut vcx, |app, _| {
        let chat_list = &mut app.screen.chat_list;
        let filter = chat_list.view.filter();
        chat_list.show_view(filter, Some(1));
        chat_list.show_view(filter, None);
        assert_eq!(chat_list.view.folder(), None);
    });
    assert!(app.read_with(&vcx, |app, _| app.chat_list.pin.drag().is_none()));
}

#[gpui_kit::test]
fn a_deactivated_window_ends_a_pinned_drag_unsaved(cx: &mut TestAppContext) {
    let (app, mut vcx, pinned) = open(cx);
    let first = *pinned.first().expect("a pinned chat");
    drag(&app, &mut vcx, first, 10.0);
    drag(&app, &mut vcx, first, 200.0);
    assert!(app.read_with(&vcx, |app, _| app.chat_list.pin.drag().is_some()));
    // The release is lost to a menu or an alert: the window deactivates.
    vcx.deactivate_window();
    frames(&mut vcx);
    assert!(
        app.read_with(&vcx, |app, _| app.chat_list.pin.drag().is_none()),
        "no drag is left redrawing"
    );
    assert_eq!(
        pinned_order(&app, &mut vcx),
        pinned,
        "the order is unchanged"
    );
}

#[gpui_kit::test]
fn choosing_a_folder_or_a_community_leaves_the_calls_tab(cx: &mut TestAppContext) {
    let (app, mut vcx, _pinned) = open(cx);
    for tab in [SidebarTab::Calls, SidebarTab::Contacts] {
        app.update(&mut vcx, |app, cx| {
            app.chat_list.tab = tab;
            app.open_folder_tab(None, cx);
        });
        assert_eq!(
            app.read_with(&vcx, |app, _| app.chat_list.tab),
            SidebarTab::Chats,
            "a folder switch from {tab:?} shows the chats"
        );
    }
    app.update(&mut vcx, |app, cx| {
        app.chat_list.tab = SidebarTab::Calls;
        app.enter_community_chat_list_mode(7, cx);
    });
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_list.tab),
        SidebarTab::Chats,
        "'View chats' of a community shows the chats"
    );
}

#[gpui_kit::test]
fn a_bulk_pin_over_the_limit_opens_the_limit_box_and_pins_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx, _pinned) = open(cx);
    app.update(&mut vcx, |app, cx| {
        let Some(session) = app.demo_session.as_mut() else {
            return;
        };
        for chat in session.chats.values_mut() {
            if let Some(position) = chat.main.as_mut() {
                position.is_pinned = false;
            }
        }
        session.chat_list.pinned_chat_count_max = 0;
        let ids: Vec<i64> = session
            .chats
            .values()
            .filter(|chat| chat.in_main_list())
            .map(|chat| chat.id.0)
            .collect();
        assert!(ids.len() >= 2, "two chats to pin");
        app.chat_list.selected = ids.into_iter().collect();
        app.toggle_selected_pins(cx);
    });
    let (pinned, limit_open) = app.read_with(&vcx, |app, _| {
        let session = app.demo_session.as_ref().expect("a demo session");
        (
            session.pinned_chat_ids(false).len(),
            session.payments.hub.limit_notice.is_some(),
        )
    });
    assert_eq!(pinned, 0, "no free slot: nothing pinned");
    assert!(limit_open, "the limit box says why");
}

#[gpui_kit::test]
fn a_press_during_the_release_slide_starts_its_drag_under_the_pointer(cx: &mut TestAppContext) {
    let (app, mut vcx, pinned) = open(cx);
    let (first, second) = (pinned[0], pinned[1]);
    drag(&app, &mut vcx, first, 10.0);
    drag(&app, &mut vcx, first, 20.0);
    // One release reaches the list twice (the row's drop, the list's
    // mouse-up): the second finds no held row and leaves the slide.
    app.update(&mut vcx, |app, cx| {
        app.finish_pin_drag(cx);
        app.finish_pin_drag(cx);
    });
    assert!(
        app.read_with(&vcx, |app, _| app.chat_list.pin.drag().is_some()),
        "the release slide runs"
    );
    // The slide is running; the next row goes down at y = 120.
    app.update(&mut vcx, |app, _| app.chat_list.pin.press(second, 120.0));
    assert!(
        app.read_with(&vcx, |app, _| app.chat_list.pin.drag().is_some()),
        "the press does not cut the slide"
    );
    drag(&app, &mut vcx, second, 110.0);
    let offset = app.read_with(&vcx, |app, _| {
        app.chat_list.pin.held().map(|drag| {
            assert_eq!(drag.reorder.dragged(), second);
            drag.reorder
                .offset(second, quill::clock::Instant::now(), true)
        })
    });
    assert!(
        offset.is_some_and(|offset| offset < -5.0),
        "the row follows the pointer from the press ({offset:?})"
    );
}
