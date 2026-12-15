//! A main window replaced after its renderer was lost, on the test platform:
//! the window closes and a new one opens around what it kept. The platform
//! side (a real device loss) does not run here.
use super::{ATTACH_DEADLINE, attach_in_time, reopen_main_window, watch_closed_windows};
use crate::ui::app::QuillApp;
use crate::ui::link_inbox::attach_main_window;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
    WeakEntity, Window, WindowOptions, div, px, size,
};
use quill::ids::ChatId;

/// Counts what reaches an entity that subscribed before the reset.
#[derive(Default)]
struct Probe {
    focus_events: usize,
    observed_focus: usize,
    activations: usize,
    bounds_changes: usize,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn watch(composer: &Entity<TextareaState>, window: &mut Window, cx: &mut Context<Probe>) -> Probe {
    cx.subscribe_in(composer, window, |probe, _, event: &InputEvent, _, _| {
        if matches!(event, InputEvent::Focus) {
            probe.focus_events += 1;
        }
    })
    .detach();
    cx.on_focus(&composer.focus_handle(cx), window, |probe, _, _| {
        probe.observed_focus += 1
    })
    .detach();
    cx.observe_window_activation(window, |probe, _, _| probe.activations += 1)
        .detach();
    cx.observe_window_bounds(window, |probe, _, _| probe.bounds_changes += 1)
        .detach();
    Probe::default()
}

struct Opened {
    app: WeakEntity<QuillApp>,
    probe: Entity<Probe>,
    window: AnyWindowHandle,
}

fn open(cx: &mut TestAppContext) -> Opened {
    let root = quill::scratch::process_dir("quill-device-loss");
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let demo = ScreenshotDemo::named("ready-chats");
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        attach_main_window(window, cx, &view);
        let composer = view.read(cx).composer.clone();
        let probe = cx.new(|cx| watch(&composer, window, cx));
        *slot_in.borrow_mut() = Some((view.downgrade(), probe));
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let Some((app, probe)) = slot.borrow_mut().take() else {
        panic!("the window builder did not run");
    };
    Opened {
        app,
        probe,
        window: handle.into(),
    }
}

/// Close the main window the way the platform does and let recovery run.
fn reset(opened: &Opened, cx: &mut TestAppContext) -> VisualTestContext {
    cx.update(|cx| {
        watch_closed_windows(
            |_| false,
            |cx, kept| {
                cx.spawn(async move |cx| {
                    reopen_main_window(WindowOptions::default(), kept, cx).await
                })
            },
            cx,
        )
    });
    let closed = opened.window;
    let _ = cx.update_window(closed, |_, window, _| window.remove_window());
    cx.run_until_parked();
    let windows = cx.windows();
    let Some(new) = windows.first().copied() else {
        panic!("recovery opened no window");
    };
    assert_eq!(windows.len(), 1);
    assert_ne!(new.window_id(), closed.window_id());
    VisualTestContext::from_window(new, cx)
}

fn app_of(opened: &Opened) -> Entity<QuillApp> {
    let Some(app) = opened.app.upgrade() else {
        panic!("the app did not survive");
    };
    app
}

#[gpui_kit::test]
fn a_reset_keeps_the_open_chat_the_dialog_and_the_session(cx: &mut TestAppContext) {
    let opened = open(cx);
    let mut old = VisualTestContext::from_window(opened.window, cx);
    old.run_until_parked();
    let session_before = old.update(|_, cx| {
        let app = app_of(&opened);
        let app = app.read(cx);
        let session = app.session().map(|s| s as *const _);
        (app.open_chat_id(), session)
    });
    assert!(session_before.0.is_some(), "the demo has a chat open");
    old.update(|window, cx| window.open_dialog(cx, |dialog, _, _| dialog.title("Kept")));
    old.run_until_parked();

    let mut new = reset(&opened, cx);

    let chat: Option<ChatId> = new.update(|_, cx| app_of(&opened).read(cx).open_chat_id());
    assert_eq!(chat, session_before.0);
    let session = new.update(|_, cx| {
        let app = app_of(&opened);
        let app = app.read(cx);
        app.session().map(|s| s as *const _)
    });
    assert_eq!(session, session_before.1, "the same session, never rebuilt");
    assert!(new.update(|window, cx| window.has_active_dialog(cx)));
}

/// A new window shares its picture by default: the capture block a secret
/// chat put on the old window is handed to the new one again.
#[gpui_kit::test]
fn a_reset_hands_the_capture_block_to_the_new_window(cx: &mut TestAppContext) {
    use crate::ui::capture_block::SHARING_APPLIED;
    use quill::ids::UserId;
    use quill::telegram::envelope::ChatKind;
    let opened = open(cx);
    let mut old = VisualTestContext::from_window(opened.window, cx);
    old.update(|_, cx| {
        app_of(&opened).update(cx, |app, _| {
            let open = app.open_chat_id();
            let chat = app
                .demo_session
                .as_mut()
                .zip(open)
                .and_then(|(session, open)| session.chats.get_mut(&open.0));
            if let Some(chat) = chat {
                chat.kind = ChatKind::Secret {
                    secret_chat_id: 9,
                    user_id: UserId(1),
                };
            }
        })
    });
    old.update(|window, cx| window.render_frame(cx));
    old.run_until_parked();
    let before = SHARING_APPLIED.with(|applied| applied.borrow().clone());
    assert_eq!(before.last(), Some(&true), "the secret chat blocks capture");
    let mut new = reset(&opened, cx);
    new.update(|window, cx| window.render_frame(cx));
    new.run_until_parked();
    let after = SHARING_APPLIED.with(|applied| applied.borrow().clone());
    assert!(after.len() > before.len(), "applied to the new window too");
    assert_eq!(after.last(), Some(&true));
}

#[gpui_kit::test]
fn what_was_subscribed_before_a_reset_fires_once_in_the_new_window(cx: &mut TestAppContext) {
    let opened = open(cx);
    let mut new = reset(&opened, cx);
    new.run_until_parked();
    let app = app_of(&opened);
    let composer = new.update(|_, cx| app.read(cx).composer.clone());
    let fresh = new.update(|window, cx| cx.new(|cx| watch(&composer, window, cx)));
    new.run_until_parked();
    opened
        .probe
        .update(&mut new, |probe, _| *probe = Probe::default());
    new.update(|window, cx| composer.update(cx, |field, cx| field.focus(window, cx)));
    new.run_until_parked();
    new.update(|window, cx| window.render_frame(cx));
    new.deactivate_window();
    new.update(|window, _| window.activate_window());
    new.simulate_resize(size(px(900.), px(700.)));
    new.run_until_parked();

    let counts = |probe: &Entity<Probe>, new: &VisualTestContext| {
        probe.read_with(new, |probe, _| {
            [
                probe.observed_focus,
                probe.focus_events,
                probe.activations,
                probe.bounds_changes,
            ]
        })
    };
    let moved = counts(&opened.probe, &new);
    assert_eq!(
        moved,
        counts(&fresh, &new),
        "fires as often as a subscription made on the new window"
    );
    assert_eq!(moved.first(), Some(&1), "focus, once");
    assert_eq!(moved.get(1), Some(&1), "the field's own listener, once");
    assert!(moved.iter().all(|count| *count > 0), "{moved:?}");
    assert!(
        new.update(|_, cx| app.read(cx).frame.main_active.get()),
        "the app's own activation observer moved too"
    );
}

#[gpui_kit::test]
fn a_handle_to_the_closed_window_reaches_its_replacement(cx: &mut TestAppContext) {
    let opened = open(cx);
    let mut new = reset(&opened, cx);
    let replacement = new.update(|window, _| window.window_handle());
    let reached = new
        .cx
        .update_window(opened.window, |_, window, _| window.window_handle());
    assert_eq!(
        reached.map(|h| h.window_id()).ok(),
        Some(replacement.window_id())
    );
}

#[gpui_kit::test]
fn closing_the_rest_after_a_lost_gpu_still_reaches_the_last_close(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;
    let opened = open(cx);
    // A second window (a PiP or chat window) that the platform left open.
    let _pip = cx.open_window(size(px(200.), px(200.)), |_, _| Probe::default());
    let seen = Rc::new(Cell::new(0usize));
    let seen_in = seen.clone();
    cx.update(|cx| {
        watch_closed_windows(
            move |_| {
                seen_in.set(seen_in.get() + 1);
                true
            },
            |_, _| gpui_kit::Task::ready(Ok(())),
            cx,
        )
    });
    let _ = cx.update_window(opened.window, |_, window, _| window.remove_window());
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    assert_eq!(seen.get(), 2, "every close reaches the watcher");
}

struct Keyed(std::rc::Rc<std::cell::RefCell<Vec<gpui_kit::EntityId>>>);

impl Render for Keyed {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = window.use_keyed_state("kept-by-element", cx, |_, _| 0u8);
        self.0.borrow_mut().push(state.entity_id());
        div()
    }
}

#[gpui_kit::test]
fn state_kept_by_elements_comes_back_in_the_new_window(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let first_seen = seen.clone();
    let first = cx.update(|cx| {
        cx.open_window_sync(WindowOptions::default(), move |window, cx| {
            window.keep_when_closed();
            cx.new(|_| Keyed(first_seen))
        })
    });
    let Ok(first) = first else {
        panic!("the first window did not open");
    };
    let id = first.window_id();
    let closed: AnyWindowHandle = first.into();
    VisualTestContext::from_window(closed, cx).run_until_parked();
    let _ = cx.update_window(closed, |_, window, _| window.remove_window());
    cx.run_until_parked();
    let Some(kept) = cx.update(|cx| cx.take_kept_window(id)) else {
        panic!("the window kept nothing");
    };
    let root = kept.root().cloned().map(|root| root.downcast::<Keyed>());
    let Some(Ok(root)) = root else {
        panic!("the window kept its root");
    };
    let second = cx.update(|cx| {
        cx.open_window_sync(WindowOptions::default(), move |window, cx| {
            window.take_over(kept, cx);
            root
        })
    });
    let Ok(second) = second else {
        panic!("the second window did not open");
    };
    VisualTestContext::from_window(second.into(), cx).run_until_parked();
    let seen = seen.borrow();
    assert!(seen.len() >= 2, "both windows drew");
    assert!(seen.iter().all(|id| Some(id) == seen.first()), "{seen:?}");
}

struct Pip;

impl Render for Pip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A PiP left alone with no way back to the chats is the state to avoid.
#[gpui_kit::test]
fn a_main_window_lost_beside_a_pip_comes_back_and_the_pip_stays(cx: &mut TestAppContext) {
    let opened = open(cx);
    let pip: AnyWindowHandle = cx.open_window(size(px(200.), px(120.)), |_, _| Pip).into();
    cx.update(|cx| {
        watch_closed_windows(
            |_| false,
            |cx, kept| {
                cx.spawn(async move |cx| {
                    reopen_main_window(WindowOptions::default(), kept, cx).await
                })
            },
            cx,
        )
    });
    let _ = cx.update_window(opened.window, |_, window, _| window.remove_window());
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 2, "the new main window beside the PiP");
    assert!(windows.iter().any(|w| w.window_id() == pip.window_id()));
    assert!(
        !windows
            .iter()
            .any(|w| w.window_id() == opened.window.window_id())
    );
    app_of(&opened);
}

/// The platform never answers the windowing request: the wait ends at the
/// deadline (on the test clock, no real waiting) instead of leaving the
/// process alive with no window.
#[gpui_kit::test]
fn a_windowing_request_that_never_answers_ends_at_the_deadline(cx: &mut TestAppContext) {
    let deadline = cx.executor().timer(ATTACH_DEADLINE);
    let attached = cx.foreground_executor().spawn(attach_in_time(
        std::future::pending::<gpui_kit::Result<()>>(),
        deadline,
    ));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(ATTACH_DEADLINE + std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let outcome = cx.foreground_executor().block_test(attached);
    assert!(outcome.is_err(), "the wait ended with an error");
}

/// An answer that comes in time wins over the deadline.
#[gpui_kit::test]
fn a_windowing_request_that_answers_in_time_attaches(cx: &mut TestAppContext) {
    let deadline = cx.executor().timer(ATTACH_DEADLINE);
    let attached = cx.foreground_executor().spawn(attach_in_time(
        std::future::ready(Ok(()) as gpui_kit::Result<()>),
        deadline,
    ));
    cx.run_until_parked();
    let outcome = cx.foreground_executor().block_test(attached);
    assert!(outcome.is_ok());
}

/// Install the watcher with a reopen like `main.rs`'s, then close the main
/// window to the background the way "Run in the background" does on
/// Wayland (issue #1576).
fn park(opened: &Opened, cx: &mut TestAppContext) {
    use crate::ui::link_inbox::{ParkStage, begin_parking, park_stage};
    cx.update(|cx| {
        watch_closed_windows(
            |_| false,
            |cx, kept| {
                cx.spawn(async move |cx| {
                    reopen_main_window(WindowOptions::default(), kept, cx).await
                })
            },
            cx,
        )
    });
    VisualTestContext::from_window(opened.window, cx).run_until_parked();
    cx.update(begin_parking);
    let _ = cx.update_window(opened.window, |_, window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| park_stage(cx)), ParkStage::Away);
}

#[gpui_kit::test]
fn a_parked_main_window_is_gone_and_comes_back_from_the_tray(cx: &mut TestAppContext) {
    use crate::ui::link_inbox::{ParkStage, park_stage, tray_action_without_window};
    use quill::tray::TrayAction;
    let opened = open(cx);
    let chat_before = cx.update(|cx| app_of(&opened).read(cx).open_chat_id());
    park(&opened, cx);
    assert!(cx.windows().is_empty(), "no OS window while parked");
    assert!(opened.app.upgrade().is_some(), "the app runs on");
    // The tray's switches need no window; "Open Quill" waits for one.
    let app = opened.app.clone();
    assert!(cx.update(|cx| tray_action_without_window(&app, TrayAction::ToggleSounds, cx)));
    assert!(cx.windows().is_empty(), "a switch leaves it parked");
    assert!(!cx.update(|cx| tray_action_without_window(&app, TrayAction::Open, cx)));
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1, "a new main window opened");
    let Some(new) = windows.first().copied() else {
        panic!("no window");
    };
    assert_ne!(new.window_id(), opened.window.window_id());
    assert_eq!(cx.update(|cx| park_stage(cx)), ParkStage::Present);
    let chat_after = cx.update(|cx| app_of(&opened).read(cx).open_chat_id());
    assert_eq!(chat_after, chat_before, "the same app, never rebuilt");
    let reached = cx.update_window(opened.window, |_, window, _| window.window_handle());
    assert_eq!(reached.map(|h| h.window_id()).ok(), Some(new.window_id()));
}

/// The way back works more than once: park, unpark, park again.
#[gpui_kit::test]
fn a_main_window_parks_again_after_it_came_back(cx: &mut TestAppContext) {
    use crate::ui::link_inbox::{ParkStage, begin_parking, park_stage, unpark_main_window};
    let opened = open(cx);
    park(&opened, cx);
    cx.update(unpark_main_window);
    cx.run_until_parked();
    let Some(second) = cx.windows().first().copied() else {
        panic!("no window came back");
    };
    VisualTestContext::from_window(second, cx).run_until_parked();
    cx.update(begin_parking);
    let _ = cx.update_window(second, |_, window, _| window.remove_window());
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    assert_eq!(cx.update(|cx| park_stage(cx)), ParkStage::Away);
    cx.update(unpark_main_window);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert!(opened.app.upgrade().is_some());
}

/// A PiP closing while the main window is parked does not end the app.
#[gpui_kit::test]
fn closing_the_pip_while_parked_keeps_the_app(cx: &mut TestAppContext) {
    use crate::ui::link_inbox::{ParkStage, park_stage};
    let opened = open(cx);
    let pip: AnyWindowHandle = cx.open_window(size(px(200.), px(120.)), |_, _| Pip).into();
    park(&opened, cx);
    assert_eq!(cx.windows().len(), 1, "the PiP stays");
    let _ = cx.update_window(pip, |_, window, _| window.remove_window());
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    assert_eq!(cx.update(|cx| park_stage(cx)), ParkStage::Away);
    assert!(
        opened.app.upgrade().is_some(),
        "still running, still parked"
    );
}

/// Root's unfocused-Tab hook was set up for the closed window; it answers in
/// its replacement, and still leaves windows Root was not made in alone.
#[gpui_kit::test]
fn tab_with_nothing_focused_still_moves_focus_after_a_reset(cx: &mut TestAppContext) {
    let opened = open(cx);
    let mut new = reset(&opened, cx);
    new.update(|window, cx| {
        window.blur(cx);
        let _ = window.draw(cx);
    });
    new.run_until_parked();
    assert!(new.update(|window, cx| window.focused(cx).is_none()));
    new.simulate_keystrokes("tab");
    new.run_until_parked();
    assert!(
        new.update(|window, cx| window.focused(cx).is_some()),
        "Tab reached the first control"
    );

    // A window with no Root of its own: the main window's hook must not
    // move focus there.
    let other = cx.open_window(size(px(200.), px(120.)), |_, cx| Plain {
        focus: cx.focus_handle().tab_stop(true),
    });
    let mut other = VisualTestContext::from_window(other.into(), cx);
    other.update(|window, cx| {
        window.blur(cx);
        let _ = window.draw(cx);
    });
    other.run_until_parked();
    other.simulate_keystrokes("tab");
    other.run_until_parked();
    assert!(
        other.update(|window, cx| window.focused(cx).is_none()),
        "another window's Root left this one alone"
    );
}

/// A tab stop with no Root around it.
struct Plain {
    focus: gpui_kit::FocusHandle,
}

impl Render for Plain {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(div().size(px(20.)).track_focus(&self.focus))
    }
}

/// A short scroll area: a tab stop at its top, a button below its fold.
struct Form {
    first: gpui_kit::FocusHandle,
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::button::Button;
        use gpui_kit::component::scroll::ScrollableElement as _;
        div()
            .w(px(120.))
            .h(px(64.))
            .flex_none()
            .overflow_y_scrollbar()
            .child(
                div()
                    .w(px(120.))
                    .h(px(240.))
                    .flex_none()
                    .relative()
                    .child(div().size(px(20.)).track_focus(&self.first))
                    .child(
                        div()
                            .absolute()
                            .right(px(16.))
                            .bottom(px(12.))
                            // The kit's element registry stays with the closed
                            // window's element state; the selector is per frame.
                            .debug_selector(|| "target".to_string())
                            .child(
                                Button::new("target")
                                    .label("Save")
                                    .flex_none()
                                    .w(px(64.))
                                    .h(px(32.)),
                            ),
                    ),
            )
    }
}

/// Tab to a control below the fold scrolls it into view
/// (`reveal_tab_focus`), in a window that took over a closed one.
#[gpui_kit::test]
fn tab_scrolls_the_focused_control_into_view_after_a_take_over(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let first = cx.update(|cx| {
        cx.open_window_sync(WindowOptions::default(), move |window, cx| {
            window.keep_when_closed();
            let form = cx.new(|cx| Form {
                first: cx.focus_handle().tab_stop(true),
            });
            cx.new(|cx| Root::new(form, window, cx))
        })
    });
    let Ok(first) = first else {
        panic!("the first window did not open");
    };
    let id = first.window_id();
    let closed: AnyWindowHandle = first.into();
    VisualTestContext::from_window(closed, cx).run_until_parked();
    let _ = cx.update_window(closed, |_, window, _| window.remove_window());
    cx.run_until_parked();
    let Some(kept) = cx.update(|cx| cx.take_kept_window(id)) else {
        panic!("the window kept nothing");
    };
    let root = kept.root().cloned().map(|root| root.downcast::<Root>());
    let Some(Ok(root)) = root else {
        panic!("the window kept its Root");
    };
    let form = cx.update(|cx| root.read(cx).view().clone().downcast::<Form>());
    let Ok(form) = form else {
        panic!("Root kept the form");
    };
    let second = cx.update(|cx| {
        cx.open_window_sync(WindowOptions::default(), move |window, cx| {
            window.take_over(kept, cx);
            root
        })
    });
    let Ok(second) = second else {
        panic!("the second window did not open");
    };
    let mut vcx = VisualTestContext::from_window(second.into(), cx);
    let draw = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    };
    vcx.update(|window, cx| {
        window.activate_window();
        let first = form.read(cx).first.clone();
        window.focus(&first, cx);
    });
    draw(&mut vcx);
    let Some(before) = vcx.debug_bounds("target") else {
        panic!("the button drew");
    };
    assert!(before.bottom() > px(64.), "below the fold: {before:?}");
    vcx.simulate_keystrokes("tab");
    draw(&mut vcx);
    let Some(after) = vcx.debug_bounds("target") else {
        panic!("the button drew");
    };
    let moved_on = vcx.update(|window, cx| {
        let first = form.read(cx).first.clone();
        window.focused(cx).is_some_and(|focus| focus != first)
    });
    assert!(moved_on, "Tab focused the button");
    assert!(after.bottom() <= px(64.), "scrolled into view: {after:?}");
}
