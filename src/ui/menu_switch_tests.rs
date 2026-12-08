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
        crate::ui::glass::set_choice(material, Default::default(), false, cx);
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
