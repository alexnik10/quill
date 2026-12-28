//! The topic column's drag edge, beside the chat list and in its place, and
//! the chat list's edge in a forum. Over the demo; nothing reaches Telegram.

use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Entity, InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    Pixels, Point, TestAppContext, VisualTestContext, point, px, size,
};
use quill::settings::{
    DEFAULT_FORUM_WIDTH, MAX_FORUM_WIDTH, MAX_SIDEBAR_WIDTH, MIN_FORUM_WIDTH, WindowState,
};

pub(in crate::ui) fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
        vcx.run_until_parked();
    }
}

/// The forum topics demo in a window `width` wide: beside the chat list
/// from 1100, in its place under that.
pub(in crate::ui) fn open(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-forum-topics");
    let handle = cx.open_window(size(px(width), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    // Whatever an earlier run stored.
    app.update(&mut vcx, |app, cx| {
        app.frame.restore_columns(None);
        cx.notify();
    });
    frames(&mut vcx);
    (app, vcx)
}

/// The centre of the edge `selector`.
fn edge(vcx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    vcx.debug_bounds(selector).expect(selector).center()
}

pub(in crate::ui) fn drag(vcx: &mut VisualTestContext, selector: &'static str, by: f32) {
    let from = edge(vcx, selector);
    let none = Modifiers::default();
    vcx.simulate_mouse_down(from, MouseButton::Left, none);
    frames(vcx);
    for part in [0.5, 1.] {
        let to = point(from.x + px(by * part), from.y);
        vcx.simulate_mouse_move(to, Some(MouseButton::Left), none);
        frames(vcx);
    }
    let to = point(from.x + px(by), from.y);
    vcx.simulate_mouse_up(to, MouseButton::Left, none);
    frames(vcx);
}

pub(in crate::ui) fn double_click(vcx: &mut VisualTestContext, selector: &'static str) {
    let at = edge(vcx, selector);
    for click_count in [1, 2] {
        vcx.update(|window, cx| {
            window.render_frame(cx);
            let down = MouseDownEvent {
                position: at,
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            };
            window.dispatch_event(down.to_platform_input(), cx);
            window.render_frame(cx);
            let up = MouseUpEvent {
                position: at,
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            };
            window.dispatch_event(up.to_platform_input(), cx);
        });
        frames(vcx);
    }
}

pub(in crate::ui) fn widths(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> (f32, f32) {
    app.read_with(vcx, |app, _| {
        (
            f32::from(app.frame.sidebar_width),
            f32::from(app.frame.forum_width),
        )
    })
}

fn column_width(vcx: &mut VisualTestContext) -> f32 {
    let bounds = vcx.debug_bounds("forum-column").expect("the topic column");
    f32::from(bounds.size.width)
}

/// Drag, limits and reset of the topic edge in a window `width` wide.
fn drags_resets_and_stops(cx: &mut TestAppContext, width: f32) {
    let (app, mut vcx) = open(cx, width);
    let vcx = &mut vcx;
    assert_eq!(column_width(vcx), DEFAULT_FORUM_WIDTH);
    let list = widths(&app, vcx).0;
    drag(vcx, "forum-resize-hit", -50.);
    assert_eq!(widths(&app, vcx), (list, DEFAULT_FORUM_WIDTH - 50.));
    assert_eq!(column_width(vcx), DEFAULT_FORUM_WIDTH - 50.);
    drag(vcx, "forum-resize-hit", -900.);
    assert_eq!(column_width(vcx), MIN_FORUM_WIDTH);
    drag(vcx, "forum-resize-hit", 120.);
    assert_eq!(column_width(vcx), MIN_FORUM_WIDTH + 120.);
    double_click(vcx, "forum-resize-hit");
    assert_eq!(column_width(vcx), DEFAULT_FORUM_WIDTH);
    assert_eq!(widths(&app, vcx).0, list, "the chat list stayed");
}

#[gpui_kit::test]
fn the_topic_edge_beside_the_chat_list(cx: &mut TestAppContext) {
    drags_resets_and_stops(cx, 1400.);
}

#[gpui_kit::test]
fn the_topic_edge_in_the_chat_lists_place(cx: &mut TestAppContext) {
    drags_resets_and_stops(cx, 1000.);
}

#[gpui_kit::test]
fn the_conversation_keeps_its_minimum(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, 1150.);
    let vcx = &mut vcx;
    drag(vcx, "forum-resize-hit", 900.);
    let (list, forum) = widths(&app, vcx);
    assert_eq!(
        forum,
        1150. - list - crate::ui::shell_layout::CHAT_MIN_WIDTH
    );
    assert!(forum < MAX_FORUM_WIDTH);
    let (left, _) = app.read_with(vcx, |app, _| app.chat_insets());
    assert_eq!(
        f32::from(left),
        1150. - crate::ui::shell_layout::CHAT_MIN_WIDTH
    );
}

#[gpui_kit::test]
fn the_chat_lists_edge_works_in_a_forum(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, 1400.);
    let vcx = &mut vcx;
    let (list, forum) = widths(&app, vcx);
    drag(vcx, "sidebar-resize-hit", 60.);
    assert_eq!(widths(&app, vcx), (list + 60., forum));
    double_click(vcx, "sidebar-resize-hit");
    assert_eq!(widths(&app, vcx), (list, forum));
}

#[gpui_kit::test]
fn the_topic_width_is_saved_with_the_window_and_restored(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, 1400.);
    let vcx = &mut vcx;
    drag(vcx, "forum-resize-hit", -60.);
    let state = app.update_in(vcx, |app, window, _| app.window_state(window));
    assert_eq!(state.forum_width, DEFAULT_FORUM_WIDTH - 60.);
    let stored: Option<WindowState> = serde_json::to_string(&state)
        .ok()
        .and_then(|json| serde_json::from_str(&json).ok());
    app.update(vcx, |app, cx| {
        app.frame.restore_columns(None);
        cx.notify();
    });
    frames(vcx);
    assert_eq!(column_width(vcx), DEFAULT_FORUM_WIDTH);
    app.update(vcx, |app, cx| {
        app.frame.restore_columns(stored);
        cx.notify();
    });
    frames(vcx);
    assert_eq!(column_width(vcx), DEFAULT_FORUM_WIDTH - 60.);
}

#[gpui_kit::test]
fn a_one_column_window_has_no_topic_edge(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, 600.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| app.deselect_topic_ui(cx));
    frames(vcx);
    assert_eq!(column_width(vcx), 600.);
    assert!(vcx.debug_bounds("forum-resize-hit").is_none());
}

/// The demo with a saved chat list wider than this window holds beside the
/// topics, so it is shown narrower than saved.
fn open_squeezed(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = open(cx, 1200.);
    app.update(&mut vcx, |app, cx| {
        app.frame.sidebar_width = px(MAX_SIDEBAR_WIDTH);
        cx.notify();
    });
    frames(&mut vcx);
    (app, vcx)
}

fn list_shown(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> f32 {
    app.read_with(vcx, |app, _| f32::from(app.list_width()))
}

/// Press on the topic edge, then move to each `x`; the edge and the list
/// after each move.
fn moves(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, by: &[f32]) -> Vec<(f32, f32)> {
    let from = edge(vcx, "forum-resize-hit");
    let none = Modifiers::default();
    vcx.simulate_mouse_down(from, MouseButton::Left, none);
    frames(vcx);
    // The first move only starts the drag.
    let start = point(from.x - px(5.), from.y);
    vcx.simulate_mouse_move(start, Some(MouseButton::Left), none);
    frames(vcx);
    let seen = by
        .iter()
        .map(|by| {
            let to = point(from.x + px(*by), from.y);
            vcx.simulate_mouse_move(to, Some(MouseButton::Left), none);
            frames(vcx);
            let shown = edge(vcx, "forum-resize-hit").x - from.x;
            (f32::from(shown), list_shown(app, vcx))
        })
        .collect();
    vcx.simulate_mouse_up(from, MouseButton::Left, none);
    frames(vcx);
    seen
}

#[gpui_kit::test]
fn the_topic_edge_follows_the_pointer_beside_a_squeezed_list(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_squeezed(cx);
    let vcx = &mut vcx;
    let list = list_shown(&app, vcx);
    assert!(list < MAX_SIDEBAR_WIDTH, "squeezed: {list}");
    // Left, the same place again, further left, back right.
    let seen = moves(&app, vcx, &[-20., -20., -40., -10.]);
    assert_eq!(
        seen,
        [(-20., list), (-20., list), (-40., list), (-10., list)]
    );
}

#[gpui_kit::test]
fn resetting_the_topics_leaves_a_squeezed_list_alone(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_squeezed(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.frame.forum_width = px(DEFAULT_FORUM_WIDTH + 80.);
        cx.notify();
    });
    frames(vcx);
    let list = list_shown(&app, vcx);
    assert!(list < MAX_SIDEBAR_WIDTH, "squeezed: {list}");
    double_click(vcx, "forum-resize-hit");
    assert_eq!(list_shown(&app, vcx), list);
    assert_eq!(column_width(vcx), DEFAULT_FORUM_WIDTH);
}

/// The chat list's edge stays under the pointer as its drag starts.
fn chat_list_edge_follows(cx: &mut TestAppContext, floating: bool, rail: bool) {
    let (app, mut vcx) = open(cx, 1400.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        if floating {
            app.set_floating_layout(true, cx);
        }
        if rail {
            app.set_appearance(cx, |a| {
                a.folder_tabs_view = quill::folder_icons::FolderTabsView::Left;
            });
        }
        cx.notify();
    });
    frames(vcx);
    let list = list_shown(&app, vcx);
    drag(vcx, "sidebar-resize-hit", 10.);
    assert_eq!(list_shown(&app, vcx), list + 10.);
}

#[gpui_kit::test]
fn the_chat_lists_edge_does_not_jump_in_floating(cx: &mut TestAppContext) {
    chat_list_edge_follows(cx, true, false);
}

#[gpui_kit::test]
fn the_chat_lists_edge_does_not_jump_beside_a_rail(cx: &mut TestAppContext) {
    chat_list_edge_follows(cx, true, true);
}
