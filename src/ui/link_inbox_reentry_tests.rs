//! The main window raised inside an update, as a tray click, a link and a
//! notification click raise it (`platform.log` of #1583). Windows sends
//! `WM_SIZE`, `WM_MOVE`, `WM_ACTIVATE` and `WM_SHOWWINDOW` to the window
//! before `ShowWindow` and `SetForegroundWindow` return, so the window hears
//! of them while the App is still borrowed; the test platform calls back the
//! same way here, from inside the update. Needs the `demo-capture` feature
//! for gpui-kit's test support.
use super::raise_main_window;
use gpui_kit::{
    Context, Empty, IntoElement, Modifiers, ModifiersChangedEvent, PlatformInput, Render,
    RequestFrameOptions, Subscription, TestAppContext, Window, WindowHandle, point, px, size,
};
use std::{cell::Cell, rc::Rc};

/// Counts its renders; its subscription counts the bounds changes its
/// window reports.
struct Watched {
    renders: Rc<Cell<usize>>,
    _bounds: Subscription,
}

impl Render for Watched {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        Empty
    }
}

fn watched_window(
    cx: &mut TestAppContext,
) -> (WindowHandle<Watched>, Rc<Cell<usize>>, Rc<Cell<usize>>) {
    let renders = Rc::new(Cell::new(0));
    let bounds_changes = Rc::new(Cell::new(0));
    let window = cx.add_window({
        let renders = renders.clone();
        let bounds_changes = bounds_changes.clone();
        move |window, cx| Watched {
            renders,
            _bounds: cx.observe_window_bounds(window, move |_, _, _| {
                bounds_changes.set(bounds_changes.get() + 1)
            }),
        }
    });
    cx.run_until_parked();
    (window, renders, bounds_changes)
}

fn modifiers_changed(modifiers: Modifiers) -> PlatformInput {
    PlatformInput::ModifiersChanged(ModifiersChangedEvent {
        modifiers,
        capslock: Default::default(),
    })
}

fn modifiers(window: WindowHandle<Watched>, cx: &mut TestAppContext) -> Modifiers {
    match window.update(cx, |_, window, _| window.modifiers()) {
        Ok(modifiers) => modifiers,
        Err(error) => panic!("the window closed: {error}"),
    }
}

/// The restore resizes and moves the window and activation reports the
/// modifiers held: all of it reaches the window once the raise's update ends
/// (before, each was dropped with "RefCell already borrowed").
#[gpui_kit::test]
fn a_raise_inside_an_update_brings_the_new_bounds_and_modifiers(cx: &mut TestAppContext) {
    let (window, _, bounds_changes) = watched_window(cx);
    let mut platform = cx.test_window(window.into());
    // Shift was held when the window lost the focus.
    platform.simulate_input(modifiers_changed(Modifiers::shift()));
    assert_eq!(modifiers(window, cx), Modifiers::shift());
    let changes_before = bounds_changes.get();
    let restored = size(px(900.), px(640.));

    cx.update(|cx| {
        let raised = window.update(cx, |_, window, cx| {
            raise_main_window(window, cx);
            platform.simulate_resize(restored);
            platform.simulate_move(point(px(80.), px(60.)));
            // The test platform reports no modifiers held, as after the
            // user let go of Shift.
            platform.simulate_input(modifiers_changed(Modifiers::none()));
        });
        assert!(raised.is_ok());
    });
    cx.run_until_parked();

    let viewport = window.update(cx, |_, window, _| window.viewport_size());
    assert_eq!(viewport.ok(), Some(restored));
    // The resize and the move (activation may add one more).
    assert!(bounds_changes.get() >= changes_before + 2);
    assert_eq!(modifiers(window, cx), Modifiers::none());
}

/// `ShowWindow` draws the window from `WM_SHOWWINDOW`: a forced frame asked
/// for inside the raise is drawn by the next frame request, not lost.
#[gpui_kit::test]
fn a_forced_frame_asked_for_inside_a_raise_is_drawn_next_frame(cx: &mut TestAppContext) {
    let (window, renders, _) = watched_window(cx);
    let platform = cx.test_window(window.into());
    let presented = RequestFrameOptions {
        require_presentation: true,
        ..Default::default()
    };
    let wakes_before = platform.frame_wake_count();

    cx.update(|cx| {
        let raised = window.update(cx, |_, window, cx| {
            raise_main_window(window, cx);
            platform.simulate_frame_request(RequestFrameOptions {
                force_render: true,
                ..presented
            });
        });
        assert!(raised.is_ok());
    });
    cx.run_until_parked();
    assert!(platform.frame_wake_count() > wakes_before);
    let renders_before = renders.get();
    platform.simulate_frame_request(presented);

    assert_eq!(renders.get(), renders_before + 1);
}
