//! Links, activation and quit requests from outside the window.
#![deny(clippy::indexing_slicing)]

/// Drains links that arrived from the OS or a second launch: raises the
/// window and hands the next link to the deep-link pump (one flow at a time).
pub fn install_link_inbox(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
    view: &gpui_kit::Entity<super::QuillApp>,
) {
    let activated = view.downgrade();
    cx.on_app_lifecycle(move |phase, cx| {
        if phase == gpui_kit::AppLifecyclePhase::Active {
            main_window_on_activation(&activated, super::window_control::is_hidden_on_mac, cx);
        }
    })
    .detach();
    // screen-scope: a link from the OS goes to the app's own deep-link queue, which
    // waits for whichever account is on screen to take it.
    cx.spawn({
        let view = view.downgrade();
        let window_handle = window.window_handle();
        async move |cx| {
            answer_wakes(cx, &quill::wake::LINKS, &quill::single_instance::UI, |cx| {
                let alive = view
                    .update(cx, |this, _| {
                        if this.pending_deep_link.is_none()
                            && let Some(link) = quill::deep_link_inbox::pop_link()
                        {
                            // From the OS: the main window of whichever
                            // account is on screen takes it.
                            this.queue_outside_link(link);
                        }
                        if quill::deep_link_inbox::take_dropped() {
                            this.set_note(crate::ui::status_note::StatusNote::error(
                                quill::lang::tr(quill::lang::keys::Q_MISC_LINK_INBOX_FULL),
                            ));
                        }
                    })
                    .is_ok();
                if alive && let Some(ask) = quill::deep_link_inbox::take_activation_ask() {
                    let target = cx.update(|cx| current_main_window(cx, window_handle));
                    if target
                        .update(cx, |_, window, cx| {
                            raise_main_window_with_token(window, ask.token.as_deref(), cx)
                        })
                        .is_err()
                    {
                        // The main window is being recovered: it pokes the wake.
                        quill::deep_link_inbox::keep_activation_ask(ask);
                    }
                }
                alive
            })
            .await;
        }
    })
    .detach();
}

/// Runs `turn` once, then each time `signal` wakes the loop, until it
/// returns false. A second launch waits for `ui` to beat before it is
/// acknowledged. The epoch the next sleep waits past is read before the
/// beat, and before `ui` starts: a launch marks after some beat (or before
/// the start, and is answered at once) and pokes after its mark, so its
/// poke ends the next sleep even when it lands while `turn` runs, and the
/// first turn takes whatever came before.
async fn answer_wakes(
    cx: &mut gpui_kit::AsyncApp,
    signal: &'static quill::wake::Signal,
    ui: &quill::single_instance::Heartbeat,
    mut turn: impl FnMut(&mut gpui_kit::AsyncApp) -> bool,
) {
    let mut seen = signal.epoch();
    ui.start();
    loop {
        ui.beat();
        if !turn(cx) {
            ui.stop();
            return;
        }
        // Asleep until a link, activation or quit request arrives (the OS
        // callback and the single-instance listener poke `signal`). A link
        // waiting behind another flow is not polled for: the deep-link pump
        // pokes `signal` when it frees its slot (`QuillApp::pump_deep_link`).
        // No timeout: every source pokes, and a poke that lands while `turn`
        // runs has moved the epoch past `seen`, so it ends this wait at once.
        signal.wait_since(seen).await;
        seen = signal.epoch();
    }
}

/// Brings the main window to the front, restoring it from the tray, the
/// Dock (minimized) or a hidden app.
pub fn raise_main_window(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    raise_main_window_with_token(window, None, cx);
}

/// Like [`raise_main_window`], passing any external Wayland activation token
/// (`XDG_ACTIVATION_TOKEN` or D-Bus `ActivationToken`) to the compositor.
pub fn raise_main_window_with_token(
    window: &mut gpui_kit::Window,
    activation_token: Option<&str>,
    cx: &mut gpui_kit::App,
) {
    if cx.has_global::<MainWindow>() {
        cx.global_mut::<MainWindow>().state = MainWindowState::Open;
    }
    // Hidden to the tray (Windows, X11) or minimized (everywhere): show it
    // again, then bring it to the front.
    super::window_control::set_visible(window, true);
    cx.activate(true);
    super::window_control::activate_window_with_token(window, activation_token);
    window.refresh();
}

fn current_main_window(
    cx: &gpui_kit::App,
    fallback: gpui_kit::AnyWindowHandle,
) -> gpui_kit::AnyWindowHandle {
    cx.try_global::<MainWindow>()
        .map(|main| main.handle)
        .unwrap_or(fallback)
}

/// The main window, for bringing it back on macOS ([`reopen_main_window`],
/// [`main_window_on_activation`]).
struct MainWindow {
    handle: gpui_kit::AnyWindowHandle,
    state: MainWindowState,
}

/// Where the main window stands since the user last closed it. Raising it
/// (a tray click, the Dock, Cmd-Tab, a link) makes it `Open` again, so a
/// later minimize is not taken for a close.
enum MainWindowState {
    Open,
    /// Closed in full screen: it hides once it has left full screen. The
    /// task polls for that; leaving this stage (a raise) drops it.
    LeavingFullScreen {
        _poll: gpui_kit::Task<()>,
    },
    /// Closed (hidden or minimized by the close button).
    Closed,
}

impl MainWindowState {
    fn leaving_full_screen(&self) -> bool {
        matches!(self, MainWindowState::LeavingFullScreen { .. })
    }
}

impl gpui_kit::Global for MainWindow {}

/// Bind this OS window to the app: what belongs to the window and not to
/// what it shows, so a replacement after a lost GPU runs it again.
pub fn attach_main_window(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
    view: &gpui_kit::Entity<super::QuillApp>,
) {
    note_main_window(window, cx);
    #[cfg(any(test, target_os = "windows", target_os = "linux"))]
    window.keep_when_closed();
    #[cfg(windows)]
    {
        // The taskbar overlay badge targets this window's taskbar button.
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            quill::icon_badge::set_native_window(handle.hwnd.get());
        }
    }
    view.update(cx, |this, _| {
        // "Show taskbar icon" off: the window starts out of the taskbar.
        this.apply_taskbar_icon(window);
        // Appearance › App icon on this window, the taskbar and the Dock.
        quill::app_icon::attach(&*window);
        super::appearance::apply_icons(&this.appearance);
        this.frame.forget_native_window();
    });
    // The title-bar close button (`QuillApp::close_main_window`).
    window.on_window_should_close(cx, {
        let view = view.downgrade();
        move |window, cx| {
            view.update(cx, |this, cx| this.close_main_window(window, cx))
                .unwrap_or(true)
        }
    });
}

/// Note the main window for [`reopen_main_window`].
pub fn note_main_window(window: &gpui_kit::Window, cx: &mut gpui_kit::App) {
    cx.set_global(MainWindow {
        handle: window.window_handle(),
        state: MainWindowState::Open,
    });
}

/// The main window's id, once it opened.
pub(crate) fn main_window_id(cx: &gpui_kit::App) -> Option<gpui_kit::WindowId> {
    cx.try_global::<MainWindow>()
        .map(|main| main.handle.window_id())
}

/// The full-screen wait is over: whether the window is still to be hidden
/// (a raise in the meantime undid the close).
fn take_hide_after_full_screen(cx: &mut gpui_kit::App) -> bool {
    if !cx.has_global::<MainWindow>() {
        return false;
    }
    let main = cx.global_mut::<MainWindow>();
    let leaving = main.state.leaving_full_screen();
    if leaving {
        // The poll that asks is the stage's own task: it ends right after.
        main.state = MainWindowState::Closed;
    }
    leaving
}

/// macOS calls this for a Dock click, with windows showing or not: a main
/// window hidden by [`super::QuillApp::close_main_window`] comes back.
/// AppKit restores a minimized one itself.
pub fn reopen_main_window(cx: &mut gpui_kit::App) {
    raise_main_window_if(super::window_control::is_hidden_on_mac, cx);
}

fn raise_main_window_if(hidden: impl FnOnce(&gpui_kit::Window) -> bool, cx: &mut gpui_kit::App) {
    if let Some(main) = cx.try_global::<MainWindow>() {
        let handle = main.handle;
        let leaving = main.state.leaving_full_screen();
        let _ = handle.update(cx, |_, window, cx| {
            if leaving || hidden(window) {
                raise_main_window(window, cx);
            }
        });
    }
}

/// Quill came forward by Cmd-Tab or a click on one of its windows, as in
/// tdesktop's `applicationDidBecomeActive`: a main window the user closed
/// comes back, unless a call takes the focus (`activateCurrentCall`) or a
/// chat window is the last active window.
fn main_window_on_activation(
    view: &gpui_kit::WeakEntity<super::QuillApp>,
    hidden: impl FnOnce(&gpui_kit::Window) -> bool,
    cx: &mut gpui_kit::App,
) {
    let Some(main) = cx.try_global::<MainWindow>() else {
        return;
    };
    let handle = main.handle;
    let closed = match &main.state {
        MainWindowState::Open => false,
        MainWindowState::LeavingFullScreen { .. } => true,
        MainWindowState::Closed => handle
            .update(cx, |_, window, _| hidden(window))
            .unwrap_or(false),
    };
    if !closed {
        return;
    }
    let Ok((call, chat_window)) = view.read_with(cx, |app, _| {
        (
            app.calls.window.handle().or(app.group_call.window.handle()),
            app.windows.any_open(),
        )
    }) else {
        return;
    };
    if let Some(call) = call {
        let _ = call.update(cx, |_, window, _| window.activate_window());
    } else if !chat_window {
        let _ = handle.update(cx, |_, window, cx| raise_main_window(window, cx));
    }
}

/// How often, and how many times, a window closed in full screen is asked
/// whether it left: 3 s in all, tdesktop's `kHideAfterFullscreenTimeoutMs`.
const LEFT_FULLSCREEN_POLL: std::time::Duration = std::time::Duration::from_millis(100);
const LEFT_FULLSCREEN_POLLS: u32 = 30;

/// Hide the main window, tdesktop's `closeWithoutDestroy`: on a Mac it
/// leaves full screen first, because hiding it there leaves a black Space.
/// Raising the window during that wait undoes the close, unlike tdesktop,
/// where the wait then hides the window the user just asked for.
pub(super) fn hide_main_window(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    let waiting = cx
        .try_global::<MainWindow>()
        .is_some_and(|main| main.state.leaving_full_screen());
    if waiting {
        return;
    }
    let leave_full_screen = cfg!(target_os = "macos") && window.is_fullscreen();
    if !leave_full_screen {
        if cx.has_global::<MainWindow>() {
            cx.global_mut::<MainWindow>().state = MainWindowState::Closed;
        }
        hide_or_minimize(window);
        return;
    }
    window.toggle_fullscreen();
    let main = window.window_handle();
    let poll = cx.spawn(async move |cx| {
        for _ in 0..LEFT_FULLSCREEN_POLLS {
            cx.background_executor().timer(LEFT_FULLSCREEN_POLL).await;
            let left = main.update(cx, |_, window, _| {
                !window.is_fullscreen() && !super::window_control::is_exiting_fullscreen(window)
            });
            if left.unwrap_or(true) {
                break;
            }
        }
        // The stage ends here whether or not the window is still there.
        cx.update(|cx| {
            if take_hide_after_full_screen(cx) {
                let _ = main.update(cx, |_, window, _| hide_or_minimize(window));
            }
        });
    });
    if cx.has_global::<MainWindow>() {
        cx.global_mut::<MainWindow>().state = MainWindowState::LeavingFullScreen { _poll: poll };
    }
    // Without the global there is no stage to own the poll, and no main
    // window state to finish: dropping it ends the wait.
}

fn hide_or_minimize(window: &mut gpui_kit::Window) {
    if !super::window_control::set_visible(window, false) {
        window.minimize_window();
    }
}

impl super::QuillApp {
    /// What the main window's close button and Close Window do
    /// (`quill::tray::close_outcome`). Returns whether the window closes.
    pub fn close_main_window(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        use quill::tray::{CloseOutcome, close_outcome};
        match close_outcome(
            self.minimize_to_tray(),
            quill::tray::tray_available(),
            cfg!(target_os = "macos"),
            super::window_control::hide_supported(window),
            self.signed_in(),
        ) {
            CloseOutcome::Quit => {
                if self.exit_held_by_export(super::export_quit::quit_app, window, cx) {
                    return false;
                }
                // No account to keep running for: quit, as tdesktop does,
                // even with a PiP or a chat window still open.
                cx.quit();
                true
            }
            CloseOutcome::Hide => {
                hide_main_window(window, cx);
                self.main_window_media_left();
                false
            }
            CloseOutcome::Minimize => {
                window.minimize_window();
                self.main_window_media_left();
                false
            }
        }
    }

    /// An account is signed in, on screen or in the background: closing
    /// the window on a Mac hides it ([`Self::close_main_window`]).
    pub fn signed_in(&self) -> bool {
        self.session().is_some_and(|session| {
            matches!(
                session.auth,
                quill::telegram::envelope::AuthorizationState::Ready
            )
        }) || !self.background.clients().is_empty()
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "link_inbox_tests.rs"]
mod tests;
