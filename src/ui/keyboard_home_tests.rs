//! The net on its own, as every window uses it: a focused handle that is
//! released sends the keyboard on, whichever of the release and the next
//! frame comes first, and a blur on purpose is left alone.

use super::{KeyboardHome, reaches_actions};
use crate::ui::actions::OpenSettings;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render,
    TestAppContext, VisualTestContext, Window, div,
};

struct Page {
    home: KeyboardHome,
    field: Option<FocusHandle>,
    other: FocusHandle,
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.home.watch(window, cx, |_, _| Vec::new());
        div()
            .on_action(cx.listener(|_, _: &OpenSettings, _, _| {}))
            .child(self.home.anchor())
            .children(self.field.as_ref().map(|field| div().track_focus(field)))
            .child(div().track_focus(&self.other))
    }
}

fn frame(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.run_until_parked();
}

/// A window with its field focused and drawn.
fn page(cx: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (page, vcx) = cx.add_window_view(|_, cx| Page {
        home: KeyboardHome::new(cx),
        field: Some(cx.focus_handle()),
        other: cx.focus_handle(),
    });
    frame(vcx);
    page.update_in(vcx, |page, window, cx| {
        let field = page.field.clone().expect("the field");
        window.focus(&field, cx);
        cx.notify();
    });
    frame(vcx);
    (page, vcx)
}

fn reaches(vcx: &mut VisualTestContext) -> bool {
    vcx.update(|window, cx| {
        window
            .focused(cx)
            .is_some_and(|focused| reaches_actions(&focused, window, cx))
    })
}

#[gpui_kit::test]
fn a_handle_released_before_the_next_frame(cx: &mut TestAppContext) {
    let (page, vcx) = page(cx);
    page.update(vcx, |page, cx| {
        page.field = None;
        cx.notify();
    });
    // The release is flushed, and GPUI blurs the window, before the draw.
    vcx.run_until_parked();
    frame(vcx);
    assert!(reaches(vcx));
}

#[gpui_kit::test]
fn a_frame_drawn_before_the_release_is_flushed(cx: &mut TestAppContext) {
    let (page, vcx) = page(cx);
    vcx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.field = None;
            cx.notify();
        });
        window.render_frame(cx);
    });
    frame(vcx);
    assert!(reaches(vcx));
}

#[gpui_kit::test]
fn a_blur_on_purpose_is_left_alone(cx: &mut TestAppContext) {
    let (page, vcx) = page(cx);
    vcx.update(|window, cx| window.blur(cx));
    frame(vcx);
    assert!(vcx.update(|window, cx| window.focused(cx).is_none()));
    // Also when what had the focus goes afterwards.
    page.update(vcx, |page, cx| {
        page.field = None;
        cx.notify();
    });
    vcx.run_until_parked();
    frame(vcx);
    assert!(vcx.update(|window, cx| window.focused(cx).is_none()));
}

#[gpui_kit::test]
fn a_release_elsewhere_moves_nothing(cx: &mut TestAppContext) {
    let (page, vcx) = page(cx);
    page.update_in(vcx, |page, window, cx| {
        window.focus(&page.other.clone(), cx);
        cx.notify();
    });
    frame(vcx);
    page.update(vcx, |page, cx| {
        page.field = None;
        cx.notify();
    });
    vcx.run_until_parked();
    frame(vcx);
    let other = page.read_with(vcx, |page, _| page.other.clone());
    assert!(vcx.update(|window, _| other.is_focused(window)));
}
