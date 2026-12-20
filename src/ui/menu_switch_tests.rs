//! While a context menu is open, a right press on another target closes it
//! and opens that target's menu at once, as macOS and tdesktop menus do:
//! chat row to chat row, message to message, across the two, in Classic and
//! Floating, Standard and Compact, solid and glass; and between Quill's own
//! menus and the kit's context menus. Over the demo; nothing reaches
//! Telegram.

use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::dismiss_layer::DismissLayer;
use crate::ui::history::demo_chat::{A, frames, open, select};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Bounds, Context, Entity, InteractiveElement, IntoElement, Modifiers, MouseButton,
    ParentElement, Pixels, Point, Render, Styled, TestAppContext, VisualTestContext, Window, div,
    point, px, size,
};
use quill::density::Density;
use quill::glass::Material;
use quill::ids::{ChatId, MessageId};
use quill::layout_style::LayoutStyle;
use std::cell::Cell;
use std::rc::Rc;

const LAST: MessageId = MessageId(2_039);
const ABOVE: MessageId = MessageId(2_037);

/// What the window shows as its menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    None,
    Row(ChatId),
    Message(MessageId),
}

fn shown(app: &Entity<QuillApp>, vcx: &VisualTestContext) -> Shown {
    app.read_with(vcx, |app, _| {
        let menu = &app.message_ui.menu;
        match (menu.row_copy(), menu.at()) {
            (Some(row), _) => Shown::Row(row.chat_id),
            (None, Some(at)) => Shown::Message(at.message_id),
            (None, None) => Shown::None,
        }
    })
}

fn right_press(vcx: &mut VisualTestContext, at: Point<Pixels>) {
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    frames(vcx);
}

fn close(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        app.message_ui.menu.close_menu();
        app.message_ui.menu.close_message();
        cx.notify();
    });
    frames(vcx);
}

/// Demo chat A open with its history, in `layout`, `density` and glass.
fn opened(
    cx: &mut TestAppContext,
    layout: LayoutStyle,
    density: Density,
    material: Material,
) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = open(cx, 40);
    select(&app, &mut vcx, A);
    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.layout = layout;
            appearance.density = density;
        });
        crate::ui::glass::set_choice(material, Default::default(), Default::default(), false, cx);
    });
    frames(&mut vcx);
    (app, vcx)
}

/// Where Demo chat A's and Demo chat B's rows are drawn.
fn chat_rows(vcx: &mut VisualTestContext) -> [Bounds<Pixels>; 2] {
    vcx.update(|window, _| [11u64, 12].map(|chat| window.find(("chat-row", chat)).bounds()))
}

/// Where a press opens which menu, each from a closed window: the two
/// targets must be different.
fn targets(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    first: Point<Pixels>,
    second: Point<Pixels>,
) -> (Shown, Shown) {
    let mut opened = [Shown::None; 2];
    for (slot, at) in opened.iter_mut().zip([first, second]) {
        right_press(vcx, at);
        *slot = shown(app, vcx);
        assert_ne!(*slot, Shown::None, "a right press at {at:?} opens a menu");
        close(app, vcx);
    }
    assert_ne!(opened[0], opened[1], "two different targets");
    (opened[0], opened[1])
}

fn assert_switches(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    first: Point<Pixels>,
    second: Point<Pixels>,
    back: bool,
    case: &str,
) {
    let (one, two) = targets(app, vcx, first, second);
    right_press(vcx, first);
    assert_eq!(shown(app, vcx), one, "{case}: the first menu");
    right_press(vcx, second);
    assert_eq!(
        shown(app, vcx),
        two,
        "{case}: one right press closed the first menu and opened the second"
    );
    if back {
        right_press(vcx, first);
        assert_eq!(shown(app, vcx), one, "{case}: and back");
    }
    close(app, vcx);
}

#[gpui_kit::test]
fn a_right_press_moves_the_menu_to_the_next_target(cx: &mut TestAppContext) {
    // The layouts below are saved; keep them out of other tests' prefs.
    let _prefs = own_appearance_prefs("quill-menu-switch");
    for (layout, density, material) in [
        (LayoutStyle::Classic, Density::Standard, Material::Solid),
        (LayoutStyle::Floating, Density::Standard, Material::Solid),
        (LayoutStyle::Classic, Density::Compact, Material::Glass),
        (LayoutStyle::Floating, Density::Compact, Material::Glass),
    ] {
        let case = format!("{layout:?} {density:?} {material:?}");
        let (app, mut vcx) = opened(cx, layout, density, material);
        let vcx = &mut vcx;
        let center = |vcx: &VisualTestContext, id| {
            app.read_with(vcx, |app, _| app.history.painted_row_center(id))
        };
        // Rows span the history, the menus open where pressed: pressing
        // far right, then far left, keeps each press off the other menu.
        let last = point(px(1_000.), center(vcx, LAST).y);
        let above = point(px(450.), center(vcx, ABOVE).y);
        // Two chat rows, the lower pressed toward its right end, so its
        // menu opens clear of the upper row's left end.
        let [high, low] = chat_rows(vcx);
        let low_row = point(low.left() + low.size.width * 0.7, low.center().y);
        let high_row = point(high.left() + px(30.), high.center().y);

        assert_switches(&app, vcx, last, above, true, &format!("{case} message"));
        // The upper row's menu covers the lower row: no way back by pointer.
        assert_switches(
            &app,
            vcx,
            low_row,
            high_row,
            false,
            &format!("{case} chat row"),
        );
        assert_switches(
            &app,
            vcx,
            low_row,
            last,
            true,
            &format!("{case} row, message"),
        );
    }
}

#[gpui_kit::test]
fn a_left_click_outside_still_only_closes_the_menu(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-menu-switch-left");
    let (app, mut vcx) = opened(cx, LayoutStyle::Classic, Density::Standard, Material::Solid);
    let vcx = &mut vcx;
    let last = app.read_with(vcx, |app, _| app.history.painted_row_center(LAST));
    right_press(vcx, point(px(1_000.), last.y));
    let selected = app.read_with(vcx, |app, _| app.open_chat_id());
    vcx.simulate_click(point(px(100.), px(170.)), Modifiers::default());
    frames(vcx);
    assert_eq!(shown(&app, vcx), Shown::None, "the menu closed");
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        selected,
        "the click opened no chat"
    );
}

/// Kit context menu triggers side by side with a target that opens one of
/// Quill's own menus (a `DismissLayer::menu`). Each kit menu's one item
/// records its trigger.
struct Mixed {
    quill_menu: bool,
    picked: Rc<Cell<Option<usize>>>,
}

impl Render for Mixed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kit = (0..2).map(|index| {
            let picked = self.picked.clone();
            div()
                .id(("kit-trigger", index))
                .w(px(300.))
                .h(px(300.))
                .context_menu(move |menu: PopupMenu, _, _| {
                    let picked = picked.clone();
                    menu.item(
                        PopupMenuItem::new("Pick").on_click(move |_, _, _| picked.set(Some(index))),
                    )
                })
        });
        div()
            .size_full()
            .flex()
            .flex_row()
            .children(kit)
            .child(
                div()
                    .id("quill-target")
                    .w(px(300.))
                    .h(px(300.))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, _, cx| {
                            this.quill_menu = true;
                            cx.notify();
                        }),
                    ),
            )
            .when(self.quill_menu, |root| {
                root.child(
                    DismissLayer::menu(
                        "quill-menu",
                        cx.listener(|this, _, _, cx| {
                            this.quill_menu = false;
                            cx.notify();
                        }),
                    )
                    .anchored(
                        point(px(620.), px(10.)),
                        div().w(px(100.)).h(px(100.)),
                        quill::layout_style::CLASSIC.look,
                        cx,
                    ),
                )
            })
    }
}

fn pick(vcx: &mut VisualTestContext, at: Point<Pixels>) {
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    vcx.simulate_click(at, Modifiers::default());
    vcx.run_until_parked();
}

fn press(vcx: &mut VisualTestContext, at: Point<Pixels>) {
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui_kit::test]
fn kit_and_quill_menus_hand_over_on_a_right_press(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let picked = Rc::new(Cell::new(None));
    let (view, vcx) = cx.add_window_view({
        let picked = picked.clone();
        move |_, _| Mixed {
            quill_menu: false,
            picked,
        }
    });
    vcx.simulate_resize(size(px(900.), px(300.)));
    vcx.run_until_parked();
    let quill_menu = |vcx: &mut VisualTestContext| view.read_with(vcx, |m, _| m.quill_menu);

    // Kit to kit: the second trigger's menu, and the first one is gone.
    press(vcx, point(px(10.), px(10.)));
    press(vcx, point(px(310.), px(10.)));
    pick(vcx, point(px(40.), px(27.)));
    assert_eq!(picked.get(), None, "the first kit menu closed");
    press(vcx, point(px(10.), px(10.)));
    press(vcx, point(px(310.), px(10.)));
    pick(vcx, point(px(340.), px(27.)));
    assert_eq!(picked.get(), Some(1), "the second kit menu opened");

    // Kit to Quill.
    press(vcx, point(px(10.), px(10.)));
    press(vcx, point(px(610.), px(200.)));
    assert!(quill_menu(vcx), "Quill's menu opened over the kit menu");
    picked.set(None);
    pick(vcx, point(px(40.), px(27.)));
    assert_eq!(picked.get(), None, "the kit menu closed");
    assert!(!quill_menu(vcx), "that click outside closed Quill's menu");

    // Quill to kit.
    press(vcx, point(px(610.), px(200.)));
    assert!(quill_menu(vcx));
    press(vcx, point(px(310.), px(10.)));
    assert!(!quill_menu(vcx), "Quill's menu closed");
    pick(vcx, point(px(340.), px(27.)));
    assert_eq!(picked.get(), Some(1), "and the kit menu opened at once");
}

struct OccludeHost {
    clicks: Rc<Cell<u32>>,
}

impl Render for OccludeHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::StatefulInteractiveElement as _;
        let clicks = self.clicks.clone();
        div()
            .size_full()
            .flex()
            .flex_row()
            .child(
                div()
                    .id("kit-occlude-trigger")
                    .w(px(200.))
                    .h(px(200.))
                    .context_menu(move |menu: PopupMenu, _, _| {
                        menu.item(PopupMenuItem::new("Item"))
                    })
                    .occlude(true),
            )
            .child(
                div()
                    .id("underlying-button")
                    .w(px(200.))
                    .h(px(200.))
                    .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
            )
    }
}

#[gpui_kit::test]
fn occluded_kit_context_menu_absorbs_outside_click(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let clicks = Rc::new(Cell::new(0));
    let (_, vcx) = cx.add_window_view({
        let clicks = clicks.clone();
        move |_, _| OccludeHost { clicks }
    });
    vcx.simulate_resize(size(px(500.), px(300.)));
    vcx.run_until_parked();

    press(vcx, point(px(40.), px(40.)));
    pick(vcx, point(px(300.), px(150.)));
    assert_eq!(
        clicks.get(),
        0,
        "dismissing click did not pass through occluded menu"
    );

    pick(vcx, point(px(300.), px(150.)));
    assert_eq!(
        clicks.get(),
        1,
        "once the menu is dismissed, clicking reaches the element underneath"
    );
}

struct OccludedMixed {
    quill_menu: bool,
    picked: Rc<Cell<Option<usize>>>,
}

impl Render for OccludedMixed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kit = (0..2).map(|index| {
            let picked = self.picked.clone();
            div()
                .id(("occluded-kit-trigger", index))
                .w(px(300.))
                .h(px(300.))
                .context_menu(move |menu: PopupMenu, _, _| {
                    let picked = picked.clone();
                    menu.item(
                        PopupMenuItem::new("Pick").on_click(move |_, _, _| picked.set(Some(index))),
                    )
                })
                .occlude(true)
        });
        div()
            .size_full()
            .flex()
            .flex_row()
            .children(kit)
            .child(
                div()
                    .id("occluded-quill-target")
                    .w(px(300.))
                    .h(px(300.))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, _, cx| {
                            this.quill_menu = true;
                            cx.notify();
                        }),
                    ),
            )
            .when(self.quill_menu, |root| {
                root.child(
                    DismissLayer::menu(
                        "occluded-quill-menu",
                        cx.listener(|this, _, _, cx| {
                            this.quill_menu = false;
                            cx.notify();
                        }),
                    )
                    .anchored(
                        point(px(620.), px(10.)),
                        div().w(px(100.)).h(px(100.)),
                        quill::layout_style::CLASSIC.look,
                        cx,
                    ),
                )
            })
    }
}

#[gpui_kit::test]
fn occluded_kit_context_menu_switches_on_single_right_click(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let picked = Rc::new(Cell::new(None));
    let (view, vcx) = cx.add_window_view({
        let picked = picked.clone();
        move |_, _| OccludedMixed {
            quill_menu: false,
            picked,
        }
    });
    vcx.simulate_resize(size(px(900.), px(300.)));
    vcx.run_until_parked();
    let quill_menu = |vcx: &mut VisualTestContext| view.read_with(vcx, |m, _| m.quill_menu);

    // Occluded kit -> occluded kit in one right-click.
    press(vcx, point(px(10.), px(10.)));
    press(vcx, point(px(310.), px(10.)));
    pick(vcx, point(px(40.), px(27.)));
    assert_eq!(picked.get(), None, "the first occluded kit menu closed");
    press(vcx, point(px(10.), px(10.)));
    press(vcx, point(px(310.), px(10.)));
    pick(vcx, point(px(340.), px(27.)));
    assert_eq!(
        picked.get(),
        Some(1),
        "the second occluded kit menu opened on the first right-click"
    );

    // Occluded kit -> Quill DismissLayer::menu in one right-click.
    picked.set(None);
    press(vcx, point(px(10.), px(10.)));
    press(vcx, point(px(610.), px(200.)));
    assert!(
        quill_menu(vcx),
        "Quill's menu opened in one right-click over an occluded kit menu"
    );
    pick(vcx, point(px(40.), px(27.)));
    assert_eq!(picked.get(), None, "the occluded kit menu closed");
    assert!(!quill_menu(vcx));

    // Quill DismissLayer::menu -> occluded kit in one right-click.
    press(vcx, point(px(610.), px(200.)));
    assert!(quill_menu(vcx));
    press(vcx, point(px(310.), px(10.)));
    assert!(!quill_menu(vcx), "Quill's menu closed");
    pick(vcx, point(px(340.), px(27.)));
    assert_eq!(
        picked.get(),
        Some(1),
        "the occluded kit menu opened in one right-click"
    );
}

struct ShiftingMenuHost {
    offset_y: Pixels,
    focus: gpui_kit::FocusHandle,
    picked: Rc<Cell<u32>>,
    with_id: bool,
}

impl Render for ShiftingMenuHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let picked = self.picked.clone();
        let body = if self.with_id {
            div()
                .id("shift-unique")
                .mt(self.offset_y)
                .w(px(160.))
                .h(px(40.))
                .context_menu(move |menu: PopupMenu, _, _| {
                    let picked = picked.clone();
                    menu.item(
                        PopupMenuItem::new("Pick")
                            .on_click(move |_, _, _| picked.set(picked.get() + 1)),
                    )
                })
                .into_any_element()
        } else {
            div()
                .mt(self.offset_y)
                .w(px(160.))
                .h(px(40.))
                .context_menu(move |menu: PopupMenu, _, _| {
                    let picked = picked.clone();
                    menu.item(
                        PopupMenuItem::new("Pick")
                            .on_click(move |_, _, _| picked.set(picked.get() + 1)),
                    )
                })
                .into_any_element()
        };
        div().size_full().track_focus(&self.focus).child(body)
    }
}

#[gpui_kit::test]
fn shifted_context_menu_trigger_never_strands_focus_or_invisible_menu(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);

    // Unique-ID trigger shifts between MouseDown and the deferred frame: menu still draws.
    let picked = Rc::new(Cell::new(0));
    let (view, vcx) = cx.add_window_view({
        let picked = picked.clone();
        move |window, cx| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            ShiftingMenuHost {
                offset_y: px(0.),
                focus,
                picked,
                with_id: true,
            }
        }
    });
    vcx.simulate_resize(size(px(400.), px(400.)));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    vcx.simulate_mouse_down(
        point(px(20.), px(20.)),
        MouseButton::Right,
        Modifiers::default(),
    );
    view.update(vcx, |this, cx| {
        this.offset_y = px(200.);
        cx.notify();
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    pick(vcx, point(px(40.), px(37.)));
    assert_eq!(
        picked.get(),
        1,
        "unique-ID context menu draws even after trigger shifted before deferred frame"
    );

    // CodeLocation trigger (no ID) shifts away before prepaint: closes cleanly and restores focus.
    let picked = Rc::new(Cell::new(0));
    let (view, vcx) = cx.add_window_view({
        let picked = picked.clone();
        move |window, cx| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            ShiftingMenuHost {
                offset_y: px(0.),
                focus,
                picked,
                with_id: false,
            }
        }
    });
    let host_focus = view.read_with(vcx, |v, _| v.focus.clone());
    vcx.simulate_resize(size(px(400.), px(400.)));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    vcx.simulate_mouse_down(
        point(px(20.), px(20.)),
        MouseButton::Right,
        Modifiers::default(),
    );
    view.update(vcx, |this, cx| {
        this.offset_y = px(200.);
        cx.notify();
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        assert_eq!(
            window.focused(cx).as_ref(),
            Some(&host_focus),
            "orphaned CodeLocation context menu closes and restores focus instead of stranding"
        );
    });
    // Next right-click at the new trigger position opens normally.
    press(vcx, point(px(20.), px(220.)));
    pick(vcx, point(px(40.), px(237.)));
    assert_eq!(picked.get(), 1);
}

struct DirtyTargetHost {
    top: Pixels,
    hits: Rc<Cell<u32>>,
}

impl Render for DirtyTargetHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let hits = self.hits.clone();
        div().size_full().child(
            div()
                .id("moving-right-target")
                .mt(self.top)
                .w(px(200.))
                .h(px(80.))
                .on_mouse_down(MouseButton::Right, move |_, _, _| {
                    hits.set(hits.get() + 1);
                }),
        )
    }
}

#[gpui_kit::test]
fn dirty_frame_mouse_down_hits_moved_right_click_target(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let hits = Rc::new(Cell::new(0));
    let (view, vcx) = cx.add_window_view({
        let hits = hits.clone();
        move |_, _| DirtyTargetHost { top: px(0.), hits }
    });
    vcx.simulate_resize(size(px(400.), px(400.)));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    // Move the target and dirty the window WITHOUT drawing first.
    view.update(vcx, |this, cx| {
        this.top = px(200.);
        cx.notify();
    });
    vcx.simulate_mouse_down(
        point(px(50.), px(240.)),
        MouseButton::Right,
        Modifiers::default(),
    );
    assert_eq!(
        hits.get(),
        1,
        "MouseDown(Right) flushes the dirty frame so hit-testing sees the moved target"
    );
}

struct InputWithPopoverHost {
    input: Entity<gpui_kit::component::input::TextareaState>,
    popover_open: bool,
    menu_calls: Rc<Cell<u32>>,
}

impl Render for InputWithPopoverHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::base::Popover;
        use gpui_kit::component::input::Textarea;
        let menu_calls = self.menu_calls.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .w(px(300.))
                    .h(px(60.))
                    .child(Textarea::new(&self.input).context_menu(move |menu, _, _| {
                        menu_calls.set(menu_calls.get() + 1);
                        menu
                    })),
            )
            .child(
                div().mt(px(40.)).child(
                    Popover::new("open-popover-beside-input")
                        .open(self.popover_open)
                        .trigger(gpui_kit::component::button::Button::new("pop-trig").label("Pop"))
                        .content(|_, _, _| div().w(px(120.)).h(px(40.)).child("Body")),
                ),
            )
    }
}

#[gpui_kit::test]
fn textarea_right_click_opens_with_open_popover_and_pointer_drift(cx: &mut TestAppContext) {
    use gpui_kit::AppContext as _;
    use gpui_kit::component::input::TextareaState;
    cx.update(gpui_kit::init);
    let menu_calls = Rc::new(Cell::new(0));
    let handle = cx.open_window(size(px(500.), px(400.)), {
        let menu_calls = menu_calls.clone();
        move |window, cx| {
            let input = cx.new(|cx| TextareaState::new(window, cx));
            let view = cx.new(|_| InputWithPopoverHost {
                input,
                popover_open: true,
                menu_calls,
            });
            gpui_kit::component::Root::new(view, window, cx)
        }
    });
    let vcx = &mut VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(
            gpui_kit::base::GlobalState::is_in_deferred_context(cx),
            "precondition: popover registered deferred context"
        );
    });

    // Right-click inside the textarea while the popover is open, and drift outside before release.
    vcx.simulate_mouse_down(
        point(px(40.), px(20.)),
        MouseButton::Right,
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        point(px(450.), px(350.)),
        MouseButton::Right,
        Modifiers::default(),
    );
    vcx.run_until_parked();
    assert_eq!(
        menu_calls.get(),
        1,
        "textarea right-click opens on the first press even with a popover open and pointer drift"
    );
}
