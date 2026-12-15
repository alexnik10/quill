#![cfg(test)]
#![cfg(feature = "demo-capture")]
//! The kit `PopupMenu`'s submenu aim (Quill's patch in
//! `third_party/gpui-component`): on its way to an open submenu the pointer
//! may cross a row that cannot be chosen, such as a disabled item. While the
//! menu aims, that row must not take the selection and close the submenu.

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    Bounds, Context, Entity, IntoElement, ParentElement as _, Pixels, Render, Role, Styled as _,
    TestAppContext, VisualTestContext, Window, div, point, px,
};

struct Host {
    menu: Entity<PopupMenu>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_start()
            .child(self.menu.clone())
    }
}

/// Visible menu rows by label.
fn row(vcx: &mut VisualTestContext, label: &str) -> Option<Bounds<Pixels>> {
    vcx.update(|window, _| {
        gpui_base::test_support::snapshots(window)
            .into_iter()
            .find(|row| {
                row.role() == Some(Role::MenuItem) && row.visible() && row.label() == Some(label)
            })
            .map(|row| row.bounds())
    })
}

fn move_to(vcx: &mut VisualTestContext, at: gpui_kit::Point<Pixels>) {
    vcx.simulate_mouse_move(at, None, Default::default());
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
}

/// A menu with a submenu row (whose first row opens a submenu of its own), a
/// disabled row and a plain one, drawn with the submenu open under the
/// pointer.
/// Returns the menu and the submenu nested in its submenu.
fn open_more(
    cx: &mut TestAppContext,
) -> (Entity<PopupMenu>, Entity<PopupMenu>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let nested = std::rc::Rc::new(std::cell::Cell::new(None));
    let nested_in = nested.clone();
    let (host, vcx) = cx.add_window_view(move |window, cx| {
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            let submenu = PopupMenu::build(window, cx, |menu, window, cx| {
                let deeper = PopupMenu::build(window, cx, |menu, _, _| {
                    menu.item(PopupMenuItem::new("Inner one"))
                        .item(PopupMenuItem::new("Inner two"))
                });
                nested_in.set(Some(deeper.clone()));
                menu.item(PopupMenuItem::submenu("Deeper", deeper))
                    .item(PopupMenuItem::new("Child two"))
                    .item(PopupMenuItem::new("Child three"))
            });
            menu.item(PopupMenuItem::submenu("More", submenu))
                .item(PopupMenuItem::new("Disabled").disabled(true))
                .item(PopupMenuItem::new("Last"))
        });
        Host { menu }
    });
    let menu = host.read_with(vcx, |host, _| host.menu.clone());
    let Some(deeper) = nested.take() else {
        panic!("the nested submenu was built");
    };
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let more = row(vcx, "More").expect("the submenu row");
    // Two moves on the submenu row: the first opens the submenu, which the
    // aim then measures.
    move_to(vcx, more.center());
    move_to(vcx, more.center() + point(px(1.), px(0.)));
    assert!(row(vcx, "Child two").is_some(), "the submenu opens");
    (menu, deeper, vcx)
}

/// Visible menu rows marked selected for assistive technology.
fn selected_rows(vcx: &mut VisualTestContext) -> Vec<String> {
    vcx.update(|window, _| {
        gpui_base::test_support::snapshots(window)
            .into_iter()
            .filter(|row| {
                row.role() == Some(Role::MenuItem) && row.visible() && row.selected() == Some(true)
            })
            .map(|row| row.label().unwrap_or_default().to_string())
            .collect()
    })
}

#[gpui_kit::test]
fn crossing_a_disabled_row_toward_a_submenu_keeps_it_open(cx: &mut TestAppContext) {
    let (_, _, vcx) = open_more(cx);
    // Down and right, onto the disabled row near the menu's edge.
    let disabled = row(vcx, "Disabled").expect("the disabled row");
    move_to(
        vcx,
        point(disabled.right() - px(4.), disabled.top() + px(3.)),
    );
    assert!(
        row(vcx, "Child two").is_some(),
        "crossing the disabled row keeps the submenu open"
    );
}

/// Settling on the disabled row closes the whole submenu chain, even with
/// the focus two levels down (a nested submenu draws outside its parent's
/// focus subtree): the focus goes back to the menu, and each submenu forgets
/// the row the keyboard selected in it, so they reopen with nothing selected.
#[gpui_kit::test]
fn settling_on_a_disabled_row_closes_the_submenu_chain_clean(cx: &mut TestAppContext) {
    let (menu, deeper, vcx) = open_more(cx);
    vcx.update(|window, cx| {
        let handle = gpui_kit::Focusable::focus_handle(menu.read(cx), cx);
        handle.focus(window, cx);
    });
    // Into the submenu, into its own submenu, then to that one's second row.
    vcx.simulate_keystrokes("right right down");
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let selected = selected_rows(vcx);
    assert!(
        selected.iter().any(|label| label == "Inner two"),
        "the keyboard selected a row two levels down: {selected:?}"
    );
    let focused = |vcx: &mut VisualTestContext, menu: &Entity<PopupMenu>| {
        vcx.update(|window, cx| {
            gpui_kit::Focusable::focus_handle(menu.read(cx), cx).is_focused(window)
        })
    };
    assert!(focused(vcx, &deeper), "the focus is two levels down");

    // Straight down from the submenu row: the pointer settles on the
    // disabled row at once.
    let more = row(vcx, "More").expect("the submenu row");
    let disabled = row(vcx, "Disabled").expect("the disabled row");
    move_to(vcx, point(more.left() + px(8.), disabled.center().y));
    assert!(row(vcx, "Child two").is_none(), "the submenu closed");
    assert!(row(vcx, "Inner one").is_none(), "its submenu closed");
    assert!(focused(vcx, &menu), "the focus went back to the menu");

    move_to(vcx, more.center());
    move_to(vcx, more.center() + point(px(1.), px(0.)));
    assert!(row(vcx, "Child two").is_some(), "the submenu reopens");
    assert_eq!(
        selected_rows(vcx),
        vec!["More".to_string()],
        "only the pointed row"
    );
    let deeper = row(vcx, "Deeper").expect("the nested submenu row");
    move_to(vcx, deeper.center());
    move_to(vcx, deeper.center() + point(px(1.), px(0.)));
    assert!(
        row(vcx, "Inner one").is_some(),
        "the nested submenu reopens"
    );
    let selected = selected_rows(vcx);
    assert!(
        !selected.iter().any(|label| label.starts_with("Inner")),
        "the reopened nested submenu kept a selection: {selected:?}"
    );
}
