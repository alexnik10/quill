//! A GPU lost mid-session on Windows. The platform destroys every window
//! once it cannot recreate the device (or its vsync thread panicked) and
//! reports itself headless. Quill then tries once to attach a new device and
//! reopen the main window; when that fails, or the device goes a second
//! time, it quits and says why ([`super::report_gpu_gone`]). The app is not
//! rebuilt: the new window takes over from the old one
//! ([`gpui_kit::Window::take_over`]), so the open chat, the dialogs and the
//! TDLib clients carry on.
//!
//! The platform can also give up on one window's renderer while the device
//! still works (Windows, and Linux when a window cannot adopt the recreated
//! device). When that window is the main one, Quill reopens it the same way
//! and leaves the others (a PiP) open. Linux has no headless step: a GPU that
//! is gone there quits from the renderer ([`super::watch_gpu_loss`]).
//!
//! The same watcher parks the main window that "Run in the background"
//! closed where it cannot hide (Wayland): the app stays, with no main
//! window, until a raise opens a new one around it
//! (`link_inbox::unpark_main_window`).
//!
//! GPUI's own quit on the last window closing would end the process before
//! any of this, so Quill quits explicitly instead, and does so itself when
//! the last window closes for any other reason.

use crate::ui::link_inbox::{ParkStage, Reopen, main_window_id, main_window_parked, park_stage};
use crate::ui::{QuillApp, QuillShell};
use gpui_kit::component::Root;
use gpui_kit::{
    App, AsyncApp, Entity, Focusable as _, GraphicalEnvironment, KeptWindow, QuitMode,
    WindowOptions, WindowingRequest,
};
use quill::lang::{keys, tr};
use std::rc::Rc;

/// How long attaching a new device may take. A platform that never answers
/// the windowing request would leave the process alive with no window and
/// nothing to quit it.
const ATTACH_DEADLINE: std::time::Duration = std::time::Duration::from_secs(20);

/// The first of two futures to finish; the first one wins a tie.
async fn first_of<T>(
    first: impl std::future::Future<Output = T>,
    second: impl std::future::Future<Output = T>,
) -> T {
    use std::task::Poll;
    let mut first = std::pin::pin!(first);
    let mut second = std::pin::pin!(second);
    std::future::poll_fn(|cx| {
        if let Poll::Ready(value) = first.as_mut().poll(cx) {
            return Poll::Ready(value);
        }
        second.as_mut().poll(cx)
    })
    .await
}

/// The windowing `request`, or an error once `deadline` has passed first.
async fn attach_in_time(
    request: impl std::future::Future<Output = gpui_kit::Result<()>>,
    deadline: impl std::future::Future<Output = ()>,
) -> gpui_kit::Result<()> {
    first_of(request, async {
        deadline.await;
        Err(std::io::Error::other("the platform did not attach a new device in time").into())
    })
    .await
}

/// Whether the device was already recovered once. Quill recovers once;
/// the device going a second time gives up. Read off [`Watch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recovery {
    Healthy,
    Recovered,
}

/// What the watcher holds between closes: the window the platform kept
/// (it holds the app until used or dropped), under the stage of recovery
/// it was kept in. Recovering takes the window and moves on in the one
/// call, so the two cannot disagree.
enum Watch {
    Healthy {
        kept: Option<KeptWindow>,
    },
    /// The task that attaches a new device and opens the window again. The
    /// watcher holds it, so it ends with the app and is never detached.
    Recovered {
        kept: Option<KeptWindow>,
        _reopen: gpui_kit::Task<()>,
    },
    /// Recovery was due with no window to reopen, so Quill quits.
    GaveUp {
        kept: Option<KeptWindow>,
    },
}

impl Watch {
    fn recovery(&self) -> Recovery {
        match self {
            Self::Healthy { .. } => Recovery::Healthy,
            Self::Recovered { .. } | Self::GaveUp { .. } => Recovery::Recovered,
        }
    }

    fn kept_mut(&mut self) -> &mut Option<KeptWindow> {
        match self {
            Self::Healthy { kept } | Self::Recovered { kept, .. } | Self::GaveUp { kept } => kept,
        }
    }

    /// Recovering starts: the kept window goes to `start`, whose reopening
    /// task the watcher then holds, and a later loss gives up. With no
    /// window kept there is nothing to reopen: the watcher gives up and
    /// this returns false.
    fn recover(&mut self, start: impl FnOnce(KeptWindow) -> gpui_kit::Task<()>) -> bool {
        match self.kept_mut().take() {
            Some(left) => {
                *self = Self::Recovered {
                    kept: None,
                    _reopen: start(left),
                };
                true
            }
            None => {
                *self = Self::GaveUp { kept: None };
                false
            }
        }
    }
}

/// Which window closed, and why, as far as the main window goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Closing {
    /// Another window while the main one is open, or any window once
    /// Quill asked to quit.
    Other,
    /// The main window, without Quill asking (its renderer gave up).
    MainLost,
    /// The main window, closed to run in the background.
    MainParked,
    /// Another window while the main one is parked: the app runs on.
    WhileParked,
}

fn closing(is_main: bool, park: ParkStage, quit_asked: bool) -> Closing {
    match (quit_asked, is_main, park) {
        (true, _, _) => Closing::Other,
        (false, true, ParkStage::Parking) => Closing::MainParked,
        (false, true, ParkStage::Present | ParkStage::Away) => Closing::MainLost,
        (false, false, ParkStage::Parking | ParkStage::Away) => Closing::WhileParked,
        (false, false, ParkStage::Present) => Closing::Other,
    }
}

/// A window has closed.
#[derive(Debug, Clone, Copy)]
struct Closed {
    windows_left: usize,
    gpu_gone: bool,
    closing: Closing,
    recovered_before: Recovery,
}

/// What to do when a window has closed.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    /// The last window closed and the GPU still works: the user is done.
    Quit,
    /// The GPU is gone: close what the platform left open (a PiP window),
    /// and act once the last one has closed.
    CloseTheRest,
    /// Attach a new device, then open the main window again.
    Recover,
    /// The device works: open the main window again.
    Reopen,
    /// Keep what the main window showed until it is asked for.
    Park,
    GiveUp,
}

fn after_window_closed(closed: Closed) -> Step {
    let Closed {
        windows_left,
        gpu_gone,
        closing,
        recovered_before,
    } = closed;
    use Closing::{MainLost, MainParked, Other, WhileParked};
    use Recovery::{Healthy, Recovered};
    match (gpu_gone, windows_left, closing, recovered_before) {
        (true, 1.., _, _) => Step::CloseTheRest,
        (true, 0, _, Healthy) => Step::Recover,
        (true, 0, _, Recovered) => Step::GiveUp,
        (false, _, MainLost, Healthy) => Step::Reopen,
        (false, _, MainLost, Recovered) => Step::GiveUp,
        (false, _, MainParked, _) => Step::Park,
        (false, _, WhileParked, _) | (false, 1.., Other, _) => Step::Nothing,
        (false, 0, Other, _) => Step::Quit,
    }
}

/// The kept root and the app under it, or `None` if it holds something else.
fn kept_app(kept: &KeptWindow, cx: &App) -> Option<(Entity<Root>, Entity<QuillApp>)> {
    let root = kept.root()?.clone().downcast::<Root>().ok()?;
    let shell = root.read(cx).view().clone().downcast::<QuillShell>().ok()?;
    let app = shell.read(cx).app.clone();
    Some((root, app))
}

/// Open a window around the app `kept` holds.
pub(crate) async fn reopen_main_window(
    options: WindowOptions,
    kept: KeptWindow,
    cx: &mut AsyncApp,
) -> gpui_kit::Result<()> {
    let (root, app) = cx
        .update(|cx| kept_app(&kept, cx))
        .ok_or_else(|| std::io::Error::other("the closed main window kept no app"))?;
    // window-root-ok: `root` is the closed main window's Root, kept.
    cx.open_window(options, move |window, cx| {
        window.take_over(kept, cx);
        crate::ui::link_inbox::attach_main_window(window, cx, &app);
        // The Touch Bar belongs to the window it was installed for.
        #[cfg(target_os = "macos")]
        app.update(cx, |_, cx| {
            crate::ui::touch_bar::install(false, window, cx);
        });
        if window.focused(cx).is_none() {
            window.focus(&app.focus_handle(cx), cx);
        }
        root
    })
    .await?;
    // What came in while there was no window can run now.
    quill::wake::LINKS.poke();
    quill::wake::CHROME.poke();
    Ok(())
}

/// Watch for the GPU going away. `reopen` opens the main window again around
/// what the old one kept.
pub(crate) fn recover_after_gpu_loss(
    cx: &mut App,
    reopen: impl Fn(AsyncApp, KeptWindow) -> gpui_kit::Task<gpui_kit::Result<()>> + 'static,
) {
    // Quill never asks the platform to go headless, so headless here means
    // the platform dropped a device it could not recreate.
    watch_closed_windows(|cx| cx.graphical_environment().is_none(), reopen, cx);
}

fn watch_closed_windows(
    gpu_gone: impl Fn(&App) -> bool + 'static,
    reopen: impl Fn(AsyncApp, KeptWindow) -> gpui_kit::Task<gpui_kit::Result<()>> + 'static,
    cx: &mut App,
) {
    cx.set_quit_mode(QuitMode::Explicit);
    let reopen: Reopen = Rc::new(reopen);
    let mut watch = Watch::Healthy { kept: None };
    cx.on_window_closed(move |cx, window_id| {
        // Taken even when it will not be used: until dropped it holds the
        // app, and a quit must drop the app as it always did.
        if let Some(left) = cx.take_kept_window(window_id) {
            *watch.kept_mut() = Some(left);
        }
        let closed = Closed {
            windows_left: cx.windows().len(),
            gpu_gone: gpu_gone(cx),
            closing: closing(
                main_window_id(cx) == Some(window_id),
                park_stage(cx),
                super::quit_asked(),
            ),
            recovered_before: watch.recovery(),
        };
        let step = after_window_closed(closed);
        if step == Step::Park {
            main_window_parked(watch.kept_mut().take(), reopen.clone(), cx);
            return;
        }
        if !matches!(step, Step::CloseTheRest | Step::Recover | Step::Reopen) {
            watch.kept_mut().take();
        }
        match step {
            Step::Nothing | Step::Park => {}
            Step::Quit => cx.quit(),
            // A close nested in this callback never reaches the watcher, so
            // the last one would never act.
            Step::CloseTheRest => cx.defer(|cx| {
                for window in cx.windows() {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
            }),
            step @ (Step::Recover | Step::Reopen) => {
                let started = watch
                    .recover(|left| reopen_task(step == Step::Recover, left, reopen.clone(), cx));
                if !started {
                    give_up(tr(keys::Q_MISC_GPU_STOPPED_WORKING_AGAIN), cx);
                }
            }
            Step::GiveUp => give_up(tr(keys::Q_MISC_GPU_STOPPED_WORKING_AGAIN), cx),
        }
    })
    .detach();
}

/// Attach a new device when `attach`, then open the main window again
/// around `left`; give up when either fails.
fn reopen_task(attach: bool, left: KeptWindow, reopen: Reopen, cx: &mut App) -> gpui_kit::Task<()> {
    cx.spawn(async move |cx| {
        let attached = if attach {
            let request = cx.update(|cx| {
                cx.request_windowing(WindowingRequest::Windowed(GraphicalEnvironment::detect()))
            });
            let deadline = cx.background_executor().timer(ATTACH_DEADLINE);
            attach_in_time(request, deadline).await
        } else {
            Ok(())
        };
        let reopened = match attached {
            Ok(()) => reopen(cx.clone(), left).await,
            Err(err) => Err(err),
        };
        if let Err(error) = reopened {
            log::error!("could not draw again after the GPU was lost: {error:#}");
            cx.update(|cx| give_up(&format!("{error:#}"), cx));
        }
    })
}

/// Quit the normal way; the alert follows once the quit has finished.
fn give_up(detail: &str, cx: &mut App) {
    let _ = super::remember_gpu_gone(detail);
    cx.quit();
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "device_loss_tests.rs"]
mod reset_tests;

#[cfg(test)]
mod tests {
    use super::{Closed, Closing, ParkStage, Recovery, Step, after_window_closed, closing};

    fn step_for(windows_left: usize, gpu_gone: bool, closing: Closing, recovered: bool) -> Step {
        after_window_closed(Closed {
            windows_left,
            gpu_gone,
            closing,
            recovered_before: if recovered {
                Recovery::Recovered
            } else {
                Recovery::Healthy
            },
        })
    }

    fn step(windows_left: usize, gpu_gone: bool, main_lost: bool, recovered_before: bool) -> Step {
        let closing = if main_lost {
            Closing::MainLost
        } else {
            Closing::Other
        };
        step_for(windows_left, gpu_gone, closing, recovered_before)
    }

    #[test]
    fn closing_the_last_window_quits_while_the_gpu_works() {
        assert_eq!(step(0, false, false, false), Step::Quit);
        assert_eq!(step(0, false, false, true), Step::Quit);
        assert_eq!(step(1, false, false, false), Step::Nothing);
    }

    #[test]
    fn a_lost_gpu_closes_every_window_then_recovers_once_then_gives_up() {
        assert_eq!(step(1, true, true, false), Step::CloseTheRest);
        assert_eq!(step(0, true, false, false), Step::Recover);
        assert_eq!(step(2, true, false, true), Step::CloseTheRest);
        assert_eq!(step(0, true, false, true), Step::GiveUp);
    }

    #[test]
    fn a_main_window_the_renderer_gave_up_on_reopens_once_beside_the_pip() {
        assert_eq!(step(1, false, true, false), Step::Reopen);
        assert_eq!(step(0, false, true, false), Step::Reopen);
        assert_eq!(step(1, false, true, true), Step::GiveUp);
    }

    /// Issue #1576: closing to the background parks the main window, and
    /// the app outlives every other window while it is parked.
    #[test]
    fn a_parked_main_window_keeps_the_app_running_with_no_window() {
        assert_eq!(step_for(0, false, Closing::MainParked, false), Step::Park);
        assert_eq!(step_for(1, false, Closing::MainParked, true), Step::Park);
        assert_eq!(
            step_for(0, false, Closing::WhileParked, false),
            Step::Nothing
        );
        assert_eq!(
            step_for(2, false, Closing::WhileParked, true),
            Step::Nothing
        );
    }

    #[test]
    fn which_close_it_is_follows_the_main_window_stage() {
        use ParkStage::{Away, Parking, Present};
        assert_eq!(closing(true, Parking, false), Closing::MainParked);
        assert_eq!(closing(true, Present, false), Closing::MainLost);
        assert_eq!(closing(false, Away, false), Closing::WhileParked);
        assert_eq!(closing(false, Parking, false), Closing::WhileParked);
        assert_eq!(closing(false, Present, false), Closing::Other);
        // A quit closes every window as part of the quit.
        assert_eq!(closing(true, Parking, true), Closing::Other);
        assert_eq!(closing(false, Away, true), Closing::Other);
    }
}
