//! The main window raised inside an update, as a tray click, a link and a
//! notification click raise it (`platform.log` of #1583). Windows sends
//! `WM_SIZE`, `WM_MOVE`, `WM_ACTIVATE` and `WM_SHOWWINDOW` to the window
//! before `ShowWindow` and `SetForegroundWindow` return, so the window hears
//! of them while the App is still borrowed; the test platform calls back the
//! same way here, from inside the update. Needs the `demo-capture` feature
//! for gpui-kit's test support.
use super::raise_main_window;
use gpui_kit::{
    Context, DisplayId, Empty, IntoElement, Modifiers, ModifiersChangedEvent, PlatformInput,
    Render, RequestFrameOptions, Subscription, TestAppContext, Window, WindowHandle, point, px,
    size,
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

/// A forced frame asked for inside the raise (Windows' device-loss recovery
/// sends `WM_GPUI_FORCE_UPDATE_WINDOW`, which arrives while `ShowWindow`
/// runs) is drawn by the next frame request, not lost.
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

/// A frame asked for inside an update wakes the window's frame source once
/// the update has ended, not during it: on Windows the draw path that asked
/// parks the window and validates it when the request returns, so a wake
/// made then is lost.
#[gpui_kit::test]
fn a_frame_asked_for_inside_an_update_wakes_the_window_after_it(cx: &mut TestAppContext) {
    let (window, _, _) = watched_window(cx);
    let platform = cx.test_window(window.into());
    let wakes_before = platform.frame_wake_count();

    cx.update(|_| platform.simulate_frame_request(RequestFrameOptions::default()));
    assert_eq!(platform.frame_wake_count(), wakes_before);
    cx.run_until_parked();

    assert!(platform.frame_wake_count() > wakes_before);
}

fn is_active(window: WindowHandle<Watched>, cx: &mut TestAppContext) -> bool {
    match window.update(cx, |_, window, _| window.is_window_active()) {
        Ok(active) => active,
        Err(error) => panic!("the window closed: {error}"),
    }
}

/// `SetForegroundWindow` inside the raise reports the window active; the
/// update ends and the user clicks another app before that report runs. The
/// later "inactive" stands.
#[gpui_kit::test]
fn an_activation_overtaken_after_the_raise_leaves_the_window_inactive(cx: &mut TestAppContext) {
    let (window, _, _) = watched_window(cx);
    let platform = cx.test_window(window.into());
    platform.simulate_active_status_change(false);
    assert!(!is_active(window, cx));

    cx.update(|_| platform.simulate_active_status_change(true));
    platform.simulate_active_status_change(false);
    cx.run_until_parked();

    assert!(!is_active(window, cx));
}

/// As above for the pointer: a hover reported inside an update and then
/// overtaken by the pointer leaving stays left. (On a Mac a window counts as
/// hovered when it is active, so this runs elsewhere.)
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn a_hover_overtaken_after_the_update_leaves_the_window_unhovered(cx: &mut TestAppContext) {
    let (window, _, _) = watched_window(cx);
    let platform = cx.test_window(window.into());
    let hovered = |cx: &mut TestAppContext| match window
        .update(cx, |_, window, _| window.is_window_hovered())
    {
        Ok(hovered) => hovered,
        Err(error) => panic!("the window closed: {error}"),
    };
    platform.simulate_hover_status_change(false);
    assert!(!hovered(cx));

    cx.update(|_| platform.simulate_hover_status_change(true));
    platform.simulate_hover_status_change(false);
    cx.run_until_parked();

    assert!(!hovered(cx));
}

/// A display change deferred out of an update whose task then runs while
/// the App is borrowed again (a nested platform message loop) is logged,
/// not a panic.
#[gpui_kit::test]
fn a_deferred_display_change_run_inside_another_update_does_not_panic(cx: &mut TestAppContext) {
    let (window, _, _) = watched_window(cx);
    let platform = cx.test_window(window.into());

    cx.update(|_| platform.simulate_move_to_display(DisplayId::new(7)));
    let test_cx = cx.clone();
    cx.update(|_| test_cx.run_until_parked());
    cx.run_until_parked();

    assert!(window.update(cx, |_, _, _| ()).is_ok());
}
