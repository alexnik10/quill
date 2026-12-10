# Wayland: "Run in the background" closes the OS window and keeps the app

Issue #1576. On Wayland, "When the window is closed" set to run in the
background minimized the main window (`xdg_toplevel.set_minimized`).
Compositors without a minimize state, such as niri, ignore that request, so
the window manager's close did nothing at all, and the tray could not bring
anything back. Quill's own title-bar close button quit, whatever the setting.

## Decision

- Where the window cannot hide (Wayland), closing it to the background
  closes the OS window and keeps the app: `quill::tray::WindowAway::Park`
  (`ui::window_control::away`). Windows, X11 and macOS still hide;
  `Minimize` is left only for a windowing system Quill does not know.
- The main window is already marked kept on Linux and Windows
  (`Window::keep_when_closed`, used to replace a window after a lost GPU), so
  the closed window leaves its root view, focus, element state and
  subscriptions behind. The window watcher (`startup_failure::device_loss`)
  sees a main window closing in the `Parking` stage and parks what it kept
  in the main window's own state (`link_inbox::MainWindowState::Parked`)
  instead of reopening it at once.
- A raise opens a new OS window around what was kept
  (`link_inbox::unpark_main_window`, stage `Unparking`, then `Open`): the
  tray's "Open Quill" and "Lock", a second launch or a notification asking
  for activation, a link, and a chat window that hands work to the main
  window. Handles to the old window reach the new one, so nothing else needs
  to know. The open chat, dialogs and TDLib clients carry on; nothing is
  rebuilt.
- Tray actions that need no window (the notification and sound switches)
  run while parked. "Quit" quits at once unless an export is running, in
  which case the window comes back to ask first, as it does elsewhere.
- While parked, other windows (a call, PiP, chat windows) closing do not end
  the app: the watcher's `Closing::WhileParked`.
- If the new window cannot open, Quill quits the normal way and says why, as
  for a lost GPU.
- Quill's own title-bar close button now runs the same close as the window
  manager's and Close Window (`close_main_window`), so it follows the
  setting on every platform.

This matches tdesktop, whose Qt `hide()` on Wayland destroys the toplevel
and creates a new one when shown again.

## Not done

- "Start in the tray" on Wayland still maps the window at launch (GPUI's
  Wayland backend ignores `show: false`).
- Untested on real Wayland hardware (Quill has no Linux test machine): the
  flow is covered by tests on GPUI's test platform, which closes and opens
  windows the same way, but the compositor side (niri, GNOME, KDE) is not
  exercised.
