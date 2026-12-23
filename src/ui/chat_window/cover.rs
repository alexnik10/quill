//! A chat window in front that hides the main window whole.
//!
//! Animations run while any Quill window is in front, a chat window's
//! included (`QuillApp::render`), so the main window's own (its chat list
//! and conversation layers, through the frame clock) kept drawing while the
//! active chat window covered all of it. macOS tells a window it is
//! occluded only when another app's window or a borderless one covers it,
//! never for a titled window of its own app, so nothing else stopped them.
//! The main window's own animations now hold still, as behind another app,
//! while the active chat window's frame holds the main window's on the same
//! display, and start again once any part of it shows (`frame_clock`).
//! Ticks for the whole app, which any window's content may ask for, redraw
//! every other window that follows the app then ([`QuillApp::tick_app`]).
//! A chat window the active window (the main one or another chat window)
//! hides whole holds still the same way: no redraws for the app's changes
//! or ticks, no clip frames, until it shows again.
//! Background: `docs/decisions/covered-main-window.md`.
//!
//! This rests on the active window being in front of the app's others; a
//! visible main window must never hold still. Where that is not sure, the
//! main window never counts as covered:
//!
//! - Linux: Wayland gives no window positions, and an X11 window manager may
//!   focus a window without raising it.
//! - Windows, while "Activate a window by hovering over it with the mouse"
//!   is on (`SPI_GETACTIVEWINDOWTRACKING`): the window under the pointer
//!   becomes active, raised or not (`SPI_GETACTIVEWNDTRKZORDER`, which this
//!   does not trust). Read at each check, so a change in Settings counts
//!   from the next activation or move, the events that could put an active
//!   chat window behind the main window.
//! - Fullscreen windows (a Space of their own on macOS).
//!
//! macOS has no such setting. Ways it orders a window without making it key
//! (a Cmd-click or Cmd-drag on a background window) need a visible part of
//! the main window to click; Quill brings the main window forward only with
//! `makeKeyAndOrderFront` (`activate_window`, `window_control::set_visible`)
//! and never lifts it or a chat window above the normal level
//! (`set_always_on_top` is for call and Picture-in-Picture windows).
//! Switching Spaces makes a window on the new one key. A chat window that is
//! a native tab of the main window covers it while its tab is the selected
//! one, which is right: the main window's tab is hidden then.

use super::super::app::QuillApp;
use super::super::frame_clock::{AppGate, AppTick, assume_active};
use super::super::window_control::{Backend, backend};
use super::ChatWindows;
use gpui_kit::*;
use quill::ids::ChatId;

/// Where a window stands on screen, as far as covering goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WindowPlace {
    bounds: Bounds<Pixels>,
    display: DisplayId,
}

impl WindowPlace {
    /// `window`'s place on `display`. `None` when it can't tell what
    /// covers what: off any display, fullscreen, or on Linux (see above).
    pub(super) fn of(window: &Window, display: Option<DisplayId>) -> Option<Self> {
        let active_in_front = matches!(
            backend(window),
            Backend::MacOS | Backend::Windows | Backend::Unknown
        );
        if !active_in_front || window.is_fullscreen() {
            return None;
        }
        Some(Self {
            bounds: window.bounds(),
            display: display?,
        })
    }

    /// Whether a window here, in front, hides all of `under`. Bounds are
    /// compared on one display only: macOS measures them from the
    /// window's screen, Windows in that monitor's scale.
    fn covers(&self, under: &Self) -> bool {
        let (top, under_bounds) = (&self.bounds, &under.bounds);
        self.display == under.display
            && top.left() <= under_bounds.left()
            && top.top() <= under_bounds.top()
            && top.right() >= under_bounds.right()
            && top.bottom() >= under_bounds.bottom()
    }
}

/// Where a chat window stands, as its platform last reported it: all
/// three at once, by [`Standing::report`].
#[derive(Debug, Default)]
pub(super) struct Standing {
    /// The window was the active one.
    pub(super) active: bool,
    /// Where it stood (`WindowPlace`), when the platform could tell.
    pub(super) place: Option<WindowPlace>,
    /// Its geometry; none before the first report.
    pub(super) bounds: Option<Bounds<Pixels>>,
}

impl Standing {
    /// Records one report and says what changed.
    fn report(
        &mut self,
        active: bool,
        place: Option<WindowPlace>,
        bounds: Bounds<Pixels>,
    ) -> Placed {
        self.place = place;
        Placed {
            moved: self.bounds.replace(bounds) != Some(bounds),
            activation_changed: std::mem::replace(&mut self.active, active) != active,
        }
    }
}

/// What a report of a window's place changed.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Placed {
    /// The window was activated or deactivated.
    pub(super) activation_changed: bool,
    /// Its bounds differ from the last ones recorded.
    pub(super) moved: bool,
}

impl ChatWindows {
    /// Whether the active chat window hides the main window (at
    /// `main_place`) whole, as of their last places.
    fn main_covered(&self, main_place: Option<WindowPlace>) -> bool {
        let Some(main) = main_place else {
            return false;
        };
        self.iter_open().any(|open| {
            // A slot in use (a re-entrant read) counts as not covering.
            open.slot.try_borrow().is_ok_and(|slot| {
                slot.stand.active && slot.stand.place.is_some_and(|place| place.covers(&main))
            })
        }) && !hover_activates()
    }

    /// The chat windows the active window, the main one or a chat window,
    /// hides whole, as of their last places: their own content holds still
    /// too, as the main window's does ([`Self::main_covered`]).
    fn covered_chat_windows(
        &self,
        main_place: Option<WindowPlace>,
        main_active: bool,
    ) -> Vec<WindowId> {
        if hover_activates() {
            return Vec::new();
        }
        let front = if main_active {
            main_place
        } else {
            self.iter_open().find_map(|open| {
                let slot = open.slot.try_borrow().ok()?;
                slot.stand.place.filter(|_| slot.stand.active)
            })
        };
        let Some(front) = front else {
            return Vec::new();
        };
        self.iter_open()
            .filter(|open| {
                open.slot.try_borrow().is_ok_and(|slot| {
                    !slot.stand.active && slot.stand.place.is_some_and(|place| front.covers(&place))
                })
            })
            .map(|open| open.handle.window_id())
            .collect()
    }

    /// Whether `view` is a chat window's, its slices and layers included,
    /// that the app's gate holds.
    pub(in crate::ui) fn holds_view(&self, view: EntityId, cx: &App) -> bool {
        self.iter_open().any(|open| {
            (open.view.entity_id() == view || open.views.contains(&view))
                && AppGate::holds(cx, open.handle.window_id())
        })
    }

    /// `chat_id`'s window is active or not and stands at `place` with
    /// `bounds`. Returns what changed. The slot is the one record of where
    /// the window stands, whether it draws or not (a locked window moves
    /// too); a slot in use records nothing and changes nothing.
    pub(super) fn note_place(
        &self,
        chat_id: ChatId,
        active: bool,
        place: Option<WindowPlace>,
        bounds: Bounds<Pixels>,
    ) -> Placed {
        let Some(slot) = self.slot_for(chat_id) else {
            return Placed::default();
        };
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return Placed::default();
        };
        slot.stand.report(active, place, bounds)
    }

    /// Where `chat_id`'s window stood last, for "Reopen closed window".
    pub(super) fn window_bounds(&self, chat_id: ChatId) -> Option<Bounds<Pixels>> {
        self.slot_for(chat_id)?.try_borrow().ok()?.stand.bounds
    }
}

/// Windows activates the window under the pointer, maybe without raising
/// it. A failed read counts as on: the main window animates as before.
#[cfg(windows)]
fn hover_activates() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETACTIVEWINDOWTRACKING, SystemParametersInfoW,
    };
    let mut on: i32 = 0;
    // SAFETY: SPI_GETACTIVEWINDOWTRACKING writes one BOOL to the pointer.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETACTIVEWINDOWTRACKING,
            0,
            (&mut on as *mut i32).cast(),
            0,
        )
    };
    ok == 0 || on != 0
}

#[cfg(not(windows))]
fn hover_activates() -> bool {
    false
}

impl QuillApp {
    /// The main window's place at its render, and whether its own
    /// animations hold still for a chat window over it: only while it is
    /// not active itself (it is in front then).
    pub(in crate::ui) fn note_main_place(&mut self, window: &Window, main_active: bool) {
        self.main_window.place = WindowPlace::of(window, self.delivery.windows.main_display);
        self.frame
            .main_covered
            .set(!main_active && self.windows.main_covered(self.main_window.place));
    }

    /// `chat_id`'s window was activated or deactivated, moved, resized or
    /// went to another display: a main window it now hides holds still at
    /// once, and one it no longer hides draws again, its content asking for
    /// ticks again. A window in the background ends its viewer's Space
    /// hold: the key-up goes to another window (`viewer_window_activation`
    /// for the main window).
    pub(super) fn chat_window_placed(
        &mut self,
        chat_id: ChatId,
        active: bool,
        place: Option<WindowPlace>,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let placed = self.windows.note_place(chat_id, active, place, bounds);
        if placed.moved {
            // A window moved or resized under the lock draws nothing, but
            // its place is still the one to save and to reopen at.
            self.schedule_chat_windows_save(cx);
        }
        if !active {
            self.in_window_scope(Some(chat_id), cx, Self::cancel_viewer_boost);
        }
        // Asked of the platform: the main window's own activation callback
        // may run after this one.
        let main_active = assume_active()
            || self
                .main_window
                .handle
                .is_some_and(|main| cx.active_window() == Some(main));
        let covered = !main_active && self.windows.main_covered(self.main_window.place);
        let uncovered = self.frame.main_covered.replace(covered) && !covered;
        // The app came to the front through this window: the other windows'
        // content asks for ticks again once redrawn.
        let was_active = self.frame.window_active.get();
        let woke = self.follow_windows(cx) && !was_active;
        if uncovered {
            cx.notify();
        } else if woke {
            self.tick_app(cx);
        }
        if woke {
            self.resume_event_log_poll(cx);
            self.resume_global_ptt_permission(cx);
            self.resume_qr_clock(cx);
        }
    }

    /// Animations run while any Quill window is active, a chat window's
    /// included (`frame.window_active`), as of the main window's activation
    /// (`frame.main_active`) and the chat windows', each noted as it
    /// changes, whether or not its window draws: a minimized main window
    /// draws nothing, so its render alone left the gate as its own
    /// deactivation set it, and a chat window it had paused stayed paused.
    /// Run at each activation change of a window (its observer, or a chat
    /// window's render that finds it changed), at the main window's render,
    /// and when a chat window closes. The inline players follow the gate
    /// and the main window's cover. Returns the gate.
    pub(in crate::ui) fn follow_windows(&self, cx: &mut App) -> bool {
        let active = self.frame.main_active.get() || self.windows.any_active();
        let covered = self.frame.main_covered.get();
        let videos = &self.players.inline_videos;
        if self.frame.window_active.replace(active) != active {
            videos.set_window_active(active);
            if !active {
                // Once: what was bursting in a window out of focus gets no
                // tick, so only a redraw takes it away.
                cx.defer(|cx| cx.refresh_windows());
            }
        }
        videos.set_main_covered(covered, cx);
        let chats = self
            .windows
            .covered_chat_windows(self.main_window.place, self.frame.main_active.get());
        // For the clips' frame requests (`request_video_frame`) and the
        // chat windows' redraws (`follow_app_unless_held`).
        let held: Vec<WindowId> = self
            .main_window
            .handle
            .filter(|_| covered)
            .map(|main| main.window_id())
            .into_iter()
            .chain(chats.iter().copied())
            .collect();
        let before = cx.try_global::<AppGate>().cloned();
        let counted: Vec<WindowId> = self
            .main_window
            .handle
            .into_iter()
            .chain(self.windows.open_windows().map(|(_, handle)| handle))
            .map(|handle| handle.window_id())
            .collect();
        // The gate holds the app's own activity cell, so only the windows
        // (or a gate that is not this app's yet) need publishing.
        let gate = AppGate {
            active: self.frame.window_active.clone(),
            held,
            counted,
        };
        let published = before.as_ref().is_some_and(|before| {
            std::rc::Rc::ptr_eq(&before.active, &gate.active)
                && before.held == gate.held
                && before.counted == gate.counted
        });
        if !published {
            cx.set_global(gate);
            // A chat window that shows again draws what it skipped.
            let was_held = before.map(|gate| gate.held).unwrap_or_default();
            for open in self.windows.iter_open() {
                let id = open.handle.window_id();
                if was_held.contains(&id) && !chats.contains(&id) {
                    // By id: this may run in that view's own observer.
                    cx.notify(open.view.entity_id());
                    for view in &open.views {
                        cx.notify(*view);
                    }
                }
            }
        }
        active
    }

    /// The main window moved or was resized: a chat window it hides, or no
    /// longer hides, while it is the active one follows at once.
    pub(in crate::ui) fn main_window_placed(&mut self, window: &Window, cx: &mut Context<Self>) {
        let main_active = window.is_window_active() || assume_active();
        self.note_main_place(window, main_active);
        self.follow_windows(cx);
    }

    /// A frame-clock tick for the whole app redraws every window that
    /// follows the app, as any change to the app does. Under the active
    /// chat window, all of them but the main one ([`AppTick`]): a call
    /// window, or a dialog in the chat window, asks for these ticks too,
    /// whichever window's state is in place. A window that draws by its own
    /// clock (Picture-in-Picture, a notification popup) and a cached view
    /// that does not follow the app keep their frame, as with the notify.
    pub(in crate::ui) fn tick_app(&self, cx: &mut Context<Self>) {
        if self.frame.main_covered.get() {
            self.notify_chat_window_slices(cx);
            cx.emit(AppTick);
        } else {
            cx.notify();
        }
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "cover_tests.rs"]
mod tests;
