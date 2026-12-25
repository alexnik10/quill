//! The keys every Quill window's state reads before the key bindings do:
//! context menus, the media viewer's playback keys and the composer's
//! pop-up menus (Escape, the arrows, Tab).
//!
//! GPUI runs a keystroke interceptor for every window of the app. The
//! state in place when it runs is the window's own (the key scope
//! interceptor in `chat_window::MainWindow::new` runs first): a chat
//! window's slot, or the main window's for the main window and for the
//! app's other windows (Settings, notification popups, call windows).
//! Those other windows draw none of this state, so their keys are left to
//! them; a chat window sees only the menus it draws itself
//! (`QuillApp::context_menu_open`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use gpui_kit::component::WindowExt;
use gpui_kit::*;

/// The window a key landed in, as far as the app's state goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum KeyWindow {
    /// The main window: its own state is in place.
    Main,
    /// A chat window: its slot is in place.
    Chat,
    /// Another window (Settings, a notification popup, a call window):
    /// the main window's state is in place, and none of it is drawn there.
    Other,
}

impl QuillApp {
    /// Which of the app's windows `window` is.
    pub(in crate::ui) fn key_window(&self, window: &Window) -> KeyWindow {
        let id = window.window_handle().window_id();
        if self.window_scope_of(window).is_some() {
            KeyWindow::Chat
        } else if self
            .main_window
            .handle
            .is_some_and(|main| main.window_id() == id)
        {
            KeyWindow::Main
        } else {
            KeyWindow::Other
        }
    }

    /// True when a modal, popup or viewer, the lock screen, onboarding, or
    /// key capture must block `Alt`/`F10` from activating the main window's
    /// menu bar. Side panels, searches, selection and the composer's
    /// banners do not (`esc_stack::MENU_BAR_OPEN_LAYERS`).
    pub(in crate::ui) fn blocks_menu_bar_activation(&self) -> bool {
        !self.appearance.show_menu_bar
            || self.refused_while_locked()
            || self.first_run_active()
            || self.menu_bar_blocking_layer_open()
            || self.pickers.media_panel.is_open()
            || self.pickers.media_panel.selector_anchor().is_some()
            || self.keybinding_capture_waiting()
            || self.preferences.keybinding.ptt_armed()
            || self.call_overlay_open()
            || self.shows_disk_screen()
            || self.main_menu_grid_open()
    }

    /// Installs the menu-bar activation guard outside `render()`.
    pub(in crate::ui) fn install_menu_bar_guard(&mut self, cx: &mut Context<Self>) {
        let weak_app = cx.weak_entity();
        // Re-render QuillApp when a hidden title bar's temporary menu strip
        // activates or dismisses. While the title bar is shown the menu bar
        // repaints itself, so observing it must not redraw the whole app.
        cx.observe(&self.menu_bar, |app, _, cx| {
            if !app.shows_title_bar() {
                cx.notify();
            }
        })
        .detach();
        self.menu_bar.update(cx, |bar, _| {
            bar.set_allow_hidden_activation(true);
            bar.set_activation_guard(move |window, cx| {
                weak_app
                    .read_with(cx, |app, _| {
                        app.key_window(window) == KeyWindow::Main
                            && !app.blocks_menu_bar_activation()
                    })
                    .unwrap_or(false)
            });
        });
    }
}

/// Registers the interceptor. Registered after the key scope interceptor
/// and the agent's Escape, before the shortcut capture's.
pub(in crate::ui) fn intercept_window_keys(cx: &mut Context<QuillApp>) {
    let guard_app = cx.weak_entity();
    // window-scope: installs the main window's menu-bar guard; the guard reads main-window state on Alt/F10.
    // screen-scope: the installed guard reads whichever account is on screen when Alt/F10 fires.
    cx.defer(move |cx| {
        let _ = guard_app.update(cx, |this, cx| this.install_menu_bar_guard(cx));
    });
    let menu_app = cx.weak_entity();
    super::passcode::intercept_keys_unlocked(cx, move |event, window, cx| {
        // Shortcut capture owns the key. This interceptor is registered
        // first so it observes `keybinding_capture` before the capture
        // handler clears it.
        let (capturing, here) = menu_app
            .update(cx, |this, _| {
                (this.keybinding_capture_active(), this.key_window(window))
            })
            .unwrap_or((false, KeyWindow::Other));
        // A window that draws none of the app's menus, viewer or composer
        // keeps its keys (a popup's reply field, a Settings field).
        if here == KeyWindow::Other {
            return;
        }
        if here == KeyWindow::Main
            && !capturing
            && menu_app
                .read_with(cx, |this, cx| this.menu_bar.read(cx).is_active())
                .unwrap_or(false)
        {
            return;
        }
        if !capturing {
            let menu_handled = menu_app
                .update(cx, |this, cx| {
                    this.context_menu_key(&event.keystroke, window, cx)
                })
                .unwrap_or(false);
            if menu_handled {
                cx.stop_propagation();
                return;
            }
        }
        // Viewer playback keys (Space/K/J/L/Enter, tdesktop
        // `handleKeyPress`). A dialog over the viewer (delete
        // confirmation) keeps its own Enter and Space.
        if !capturing && !window.has_active_dialog(cx) {
            let viewer_handled = menu_app
                .update(cx, |this, cx| {
                    this.handle_viewer_key(&event.keystroke, window, cx)
                })
                .unwrap_or(false);
            if viewer_handled {
                cx.stop_propagation();
                return;
            }
        }
        if !capturing && event.keystroke.key == "enter" {
            let taken = menu_app
                .update(cx, |this, cx| {
                    this.composer_enter_key(&event.keystroke, window, cx)
                })
                .unwrap_or(false);
            if taken {
                cx.stop_propagation();
                return;
            }
        }
        if capturing || event.keystroke.modifiers.modified() {
            return;
        }
        // Settings takes the place of this window's composer, so its menus
        // are out of sight and take no key. Only the main window draws
        // Settings: a chat window's menus keep theirs.
        let covered = here == KeyWindow::Main
            && menu_app
                .read_with(cx, |this, _| this.settings.open())
                .unwrap_or(false);
        let handled = match event.keystroke.key.as_str() {
            "escape" => menu_app
                .update(cx, |this, cx| {
                    // The media panel also opens as a selector over
                    // Settings (the quick reaction): only the composer's
                    // is covered.
                    let panel_covered = covered && this.media_panel_over_composer();
                    this.close_context_menus(cx)
                        || this.close_media_viewer_on_escape(cx)
                        || (!panel_covered && this.close_media_panel(cx))
                        || (!covered
                            && (this.close_inline_results(cx)
                                || this.dismiss_mention_menu(cx)
                                || this.close_suggest_menu(true, cx)
                                || this.dismiss_command_menu(cx)
                                || this.dismiss_sticker_suggestions(window, cx)))
                })
                .unwrap_or(false),
            // The other keys here are the composer's alone.
            _ if covered => false,
            "up" => menu_app
                .update(cx, |this, cx| {
                    this.step_inline_results(-1, cx)
                        || this.step_mention_menu(-1, cx)
                        || this.step_suggest_menu(-1, false, cx)
                        || this.step_command_menu(-1, cx)
                })
                .unwrap_or(false),
            "down" => menu_app
                .update(cx, |this, cx| {
                    this.step_inline_results(1, cx)
                        || this.step_mention_menu(1, cx)
                        || this.step_suggest_menu(1, false, cx)
                        || this.step_command_menu(1, cx)
                })
                .unwrap_or(false),
            // Tab completes the highlighted `@` / `#` / `:` suggestion.
            "tab" => menu_app
                .update(cx, |this, cx| {
                    this.pick_mention_selection(window, cx)
                        || this.pick_suggest_selection(true, window, cx)
                        || this.insert_command_menu_selection(window, cx)
                })
                .unwrap_or(false),
            // The emoji strip is horizontal (tdesktop steps with
            // Left/Right too); the key keeps moving the caret otherwise.
            "left" => menu_app
                .update(cx, |this, cx| this.step_suggest_menu(-1, true, cx))
                .unwrap_or(false),
            "right" => menu_app
                .update(cx, |this, cx| this.step_suggest_menu(1, true, cx))
                .unwrap_or(false),
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    })
    .detach();
}
