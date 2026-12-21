use crate::ui::app::QuillApp;
use crate::ui::folder_extras::FolderTabTarget;
use crate::ui::folder_tabs::FolderSlotKind;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, ElementId, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext,
    point, px, size,
};
use quill::folder_icons::FolderTabsView;
use quill::folder_order::FolderTab;
use quill::telegram::envelope::ChatFolderInfo;

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn folder(id: i32, name: &str) -> ChatFolderInfo {
    ChatFolderInfo {
        id,
        name: name.into(),
        icon_name: String::new(),
        color_id: -1,
        is_shareable: false,
        has_my_invite_links: false,
    }
}

fn open(
    cx: &mut TestAppContext,
    premium: bool,
    view: FolderTabsView,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1100.), px(900.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    app.update(&mut vcx, |app, cx| {
        app.appearance.folder_tabs_view = view;
        if let Some(session) = app.demo_session.as_mut() {
            session.payments.premium_option = Some(premium);
            session.chat_list.chat_folders = vec![folder(7, "Work"), folder(8, "Family")];
            session.chat_list.main_list_position = 0;
        }
        cx.notify();
    });
    frames(&mut vcx);
    (app, vcx)
}

fn tabs(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Vec<FolderTab> {
    app.update(vcx, |app, _| {
        app.session()
            .map(|s| s.chat_list.folder_order().tabs())
            .unwrap_or_default()
    })
}

fn rail_item(ix: usize) -> ElementId {
    ("folder-rail-item", ix).into()
}

/// Drag tab `from` onto the before (`after = false`) or after (`after = true`)
/// half of tab `to` inside `TabBar("folder-tabs")`.
fn drag_in_strip(vcx: &mut VisualTestContext, from: usize, to: usize, after: bool) {
    let (start, target) = vcx.update(|window, _| {
        let strip = window.within("folder-tabs");
        let from_bounds = strip.find(ElementId::from(from)).bounds();
        let to_bounds = strip.find(ElementId::from(to)).bounds();
        let offset = if after { px(8.) } else { px(-8.) };
        let drop_x = (to_bounds.center().x + offset)
            .clamp(to_bounds.left() + px(1.), to_bounds.right() - px(1.));
        (from_bounds.center(), point(drop_x, to_bounds.center().y))
    });
    vcx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(
        point(start.x + px(10.), start.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    vcx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    frames(vcx);
}

#[gpui_kit::test]
fn premium_drags_all_chats_after_a_folder_in_the_strip(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, true, FolderTabsView::Top);
    let vcx = &mut vcx;
    // Drop All onto the far half of Family -> [Work, Family, All] (`main_list_position = 2`).
    drag_in_strip(vcx, 0, 2, true);
    assert_eq!(
        tabs(&app, vcx),
        vec![FolderTab::Folder(7), FolderTab::Folder(8), FolderTab::Main]
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app
            .session()
            .map(|s| s.chat_list.main_list_position)),
        Some(2)
    );
    // Drop All onto the near half of Family -> [Work, All, Family] (`main_list_position = 1`).
    drag_in_strip(vcx, 2, 1, false);
    assert_eq!(
        tabs(&app, vcx),
        vec![FolderTab::Folder(7), FolderTab::Main, FolderTab::Folder(8)]
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app
            .session()
            .map(|s| s.chat_list.main_list_position)),
        Some(1)
    );
}

#[gpui_kit::test]
fn free_account_keeps_all_chats_first(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, false, FolderTabsView::Top);
    let vcx = &mut vcx;
    drag_in_strip(vcx, 0, 2, true);
    assert_eq!(
        tabs(&app, vcx),
        vec![FolderTab::Main, FolderTab::Folder(7), FolderTab::Folder(8)],
        "All chats does not move"
    );
    drag_in_strip(vcx, 2, 0, false);
    assert_eq!(
        tabs(&app, vcx),
        vec![FolderTab::Main, FolderTab::Folder(7), FolderTab::Folder(8)],
        "nothing takes its slot"
    );
    drag_in_strip(vcx, 2, 1, false);
    assert_eq!(
        tabs(&app, vcx),
        vec![FolderTab::Main, FolderTab::Folder(8), FolderTab::Folder(7)],
        "folders still reorder"
    );
}

#[gpui_kit::test]
fn synthetic_tabs_do_not_drag_or_corrupt_folder_reorder(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, true, FolderTabsView::Top);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
        }
        app.chat_prefs.show_newsfeed = true;
        cx.notify();
    });
    frames(vcx);
    // Slots: [All(0), Newsfeed(1), Work(2), Family(3), Unread(4), Archived(5)]
    // Dragging Newsfeed or Unread does nothing.
    drag_in_strip(vcx, 1, 3, true);
    drag_in_strip(vcx, 4, 2, false);
    // Dropping a custom folder onto Unread does nothing.
    drag_in_strip(vcx, 2, 4, false);
    assert_eq!(
        tabs(&app, vcx),
        vec![FolderTab::Main, FolderTab::Folder(7), FolderTab::Folder(8)]
    );
    // Dragging Work past Family still reorders cleanly with Newsfeed present.
    drag_in_strip(vcx, 2, 3, true);
    assert_eq!(
        tabs(&app, vcx),
        vec![FolderTab::Main, FolderTab::Folder(8), FolderTab::Folder(7)]
    );
}

#[gpui_kit::test]
fn reorder_preserves_active_selection_and_right_click_menu(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, false, FolderTabsView::Top);
    let vcx = &mut vcx;
    // Select Work (Folder(7), slot 1).
    app.update(vcx, |app, cx| {
        app.select_folder_slot(FolderSlotKind::Folder(7), cx);
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| {
            let slots = app.folder_slots();
            app.selected_folder_slot(&slots)
        }),
        1
    );

    // Drag Work past Family: Work stays selected at its new index (2).
    drag_in_strip(vcx, 1, 2, true);
    assert_eq!(
        tabs(&app, vcx),
        vec![FolderTab::Main, FolderTab::Folder(8), FolderTab::Folder(7)]
    );
    assert_eq!(
        app.read_with(vcx, |app, _| {
            let slots = app.folder_slots();
            (
                app.chat_list.view.folder(),
                app.selected_folder_slot(&slots),
            )
        }),
        (Some(7), 2)
    );

    // Right-clicking the reordered Work tab (now at index 2) opens its context menu.
    let work_center = vcx.update(|window, _| {
        window
            .within("folder-tabs")
            .find(ElementId::from(2usize))
            .bounds()
            .center()
    });
    vcx.simulate_mouse_down(work_center, MouseButton::Right, Modifiers::none());
    vcx.simulate_mouse_up(work_center, MouseButton::Right, Modifiers::none());
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app
            .message_ui
            .menu
            .folder_tab()
            .map(|m| m.target)),
        Some(FolderTabTarget::Folder(7))
    );
}

#[gpui_kit::test]
fn premium_drags_all_chats_in_the_folder_column(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, true, FolderTabsView::Left);
    let vcx = &mut vcx;
    vcx.update(|window, cx| window.drag_to(rail_item(0), rail_item(1), cx));
    frames(vcx);
    assert_eq!(
        tabs(&app, vcx),
        vec![FolderTab::Folder(7), FolderTab::Main, FolderTab::Folder(8)]
    );
}

#[gpui_kit::test]
fn a_move_from_another_device_reorders_the_tabs(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, true, FolderTabsView::Left);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.chat_list.main_list_position = 2;
        }
        cx.notify();
    });
    frames(vcx);
    let last = vcx.update(|window, _| {
        window
            .try_find(rail_item(2))
            .map(|e| e.label().map(str::to_owned))
    });
    assert_eq!(last.flatten().as_deref(), Some("All"));
}
