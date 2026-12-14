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

#[gpui_kit::test]
fn crossing_a_disabled_row_toward_a_submenu_keeps_it_open(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            let submenu = PopupMenu::build(window, cx, |menu, _, _| {
                menu.item(PopupMenuItem::new("Child one"))
                    .item(PopupMenuItem::new("Child two"))
                    .item(PopupMenuItem::new("Child three"))
            });
            menu.item(PopupMenuItem::submenu("More", submenu))
                .item(PopupMenuItem::new("Disabled").disabled(true))
                .item(PopupMenuItem::new("Last"))
        });
        Host { menu }
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let more = row(vcx, "More").expect("the submenu row");
    // Two moves on the submenu row: the first opens the submenu, which the
    // aim then measures.
    move_to(vcx, more.center());
    move_to(vcx, more.center() + point(px(1.), px(0.)));
    assert!(row(vcx, "Child one").is_some(), "the submenu opens");

    // Down and right, onto the disabled row near the menu's edge.
    let disabled = row(vcx, "Disabled").expect("the disabled row");
    move_to(
        vcx,
        point(disabled.right() - px(4.), disabled.top() + px(3.)),
    );
    assert!(
        row(vcx, "Child one").is_some(),
        "crossing the disabled row keeps the submenu open"
    );
}
