# Changes made by the Quill project

This directory is gpui_platform_linux 0.3.0 from crates.io (Apache-2.0,
`LICENSE-APACHE`), GPUI's Linux platform (X11 and Wayland), used through `[patch.crates-io]` in Quill's
`Cargo.toml`. The commit `8ab596d79a6df84f8237b2df34d9008c7beaa15d`
("Vendor the unmodified gpui_platform_linux 0.3.0 registry copy of gpui_platform_linux") added the
unmodified registry copy (without the registry's `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.toml.orig` and `Cargo.lock`), so
`git diff 8ab596d79a6df84f8237b2df34d9008c7beaa15d -- third_party/gpui-platform-linux`
shows every change. (The
patch was first made on 0.3.7, carried to 0.3.8 in
`docs/decisions/codex-gpui-kit-0.7.1.md` and to 0.3.9 in `docs/decisions/gpui-kit-0-7-3.md`, to 0.3.10 in `docs/decisions/gpui-kit-0-8-1.md`, to 0.3.11 in `docs/decisions/gpui-kit-0-9-0.md`, to 0.3.12 in `docs/decisions/gpui-pre-0-3-12.md`, to 0.3.14 in `docs/decisions/gpui-kit-0-11-0.md`, to 0.3.15 in
`docs/decisions/gpui-kit-0-12-0.md`, to 0.3.16 in `docs/decisions/gpui-kit-0-13-0.md`, and to the official `gpui_platform_linux` 0.3.0, which replaces `gpui-pre-linux`, in `docs/decisions/gpui-kit-1-0-0.md`.)

`src/linux/x11/window.rs` (#1798): the override-redirect choice for `PopUp`
windows is named (`is_override_redirect`) and tested
(`popup_focus_tests`). Behavior is upstream's: a window manager never manages
such a window, so never focuses it on map, and notification popups rely on it.

0.3.0 note (`docs/decisions/gpui-kit-1-0-0.md`): official
`gpui_platform_linux` 0.3.0 replaces `gpui-pre-linux` 0.3.16 (library
`gpui_platform_linux`, renderer dependency `gpui_renderer_wgpu`). Upstream
passes the Wayland preedit cursor to `ImeInput::SetMarkedText(text, range)`
and gates the compositor GPU hint on `wayland`. 108 hunks: 107 applied
verbatim, 1 ported (the keymap format check Quill moved into
`keymap_to_use`); none dropped. **Not compiled on the macOS host (its build
scripts need a Linux C toolchain); verified in CI.**

0.3.16 note: the 3-way merge applied cleanly without conflicts (including
Quill's Wayland activation token helper and FreeBSD platform support).

0.3.15 note: the patch applied unchanged (upstream added the platform's
text scale factor, a Wayland frame signal change and an XDND drop scale fix).

0.3.14 note: the patch applied unchanged.

The Quill project changed it in 2026 so an idle X11 window stops waking the
main thread at the display's refresh rate. Wayland is unchanged (it already
draws on demand).

- `src/linux/x11/frame_idle.rs` (new, identical to
  `third_party/gpui-pre-windows/src/frame_idle.rs`): the idle decision. After
  250 ms of frames that neither drew, presented nor asked for another frame,
  with no frame demand from GPUI in between, a window's frame source parks
  and gets no frames at all, like the macOS display link. A demand on a
  parked source gets one frame, which parks it again unless GPUI asked for
  another frame during it or it came within 100 ms of the last woken frame
  (the macOS `link_pace.rs` rule), so a caret blink costs one frame and not
  250 ms of them. The refresh timer clears what GPUI asked for before a
  woken frame (`X11FrameIdle::before_frame`). `next_frame_at` computes the timer's next deadline (the refresh grid,
  skipping missed frames, or none while parked). Unit tests run with
  `scripts/test-frame-idle.sh`. `QUILL_IDLE_FRAMES=0` (or `off`), read
  once, disables parking (upstream behavior).
- `src/linux/x11/window.rs`: `X11FrameIdle`, shared by the refresh timer,
  `draw` and `schedule_frame` (both mark activity) and the new `frame_waker`
  (GPUI calls it when the window becomes dirty or queues a next-frame
  callback), which pings the event loop when the timer is parked. It also
  numbers the window's refresh timers and records whether the current one
  is still registered, since a parked timer drops itself.
- `src/linux/x11/client.rs`: upstream's `start_refresh_loop` timer asks every
  visible window for a frame at the refresh rate forever. Now an idle
  window's timer drops itself after its last frame, and a per-window calloop
  ping source (`resume_refresh_loop`) starts an immediate refresh-rate timer
  when the frame waker fires. Removing the timer (hiding, resuming, closing
  the window, dropping the connection) skips one that already dropped
  itself, and a timer replaced while its callback ran stops. A pending
  forced render after GPU recovery keeps the timer running, and a window
  whose ping could not be created never parks. The ping source reaches the
  client through 0.3.8's weak `X11ClientStatePtr` (the event loop no longer
  carries the client) and is removed with the window, or with the connection
  when `X11Connection` drops. `mode_refresh_rate` no longer divides by zero
  for a dot clock below 1 mHz.
- `src/linux/platform.rs`: after each round of the event loop, before it
  sleeps, runs the X11 client's `after_runnable` hook (which processes X11
  events), so events that xcb read into its queue during a request made
  outside a runnable are handled even though no timer runs any more.
- `src/linux/x11.rs`: declares the new module.

Until `docs/decisions/sweep-idle-heartbeat.md` a parked timer still ticked
once a second as a fail-safe; that heartbeat is gone. Those changes compile
in Linux CI and the X11 path ran under Xvfb in CI's launch smoke (idle
wakeups measured there); not run on a real X11 desktop.

Each changed source file starts with a comment saying so. The changes are
licensed under Apache-2.0, like the rest of the crate. Background and what
still needs a live check: `docs/decisions/codex-idle-frames-x11-windows.md`.

The Quill project also changed it in 2026 so a bad `GPUI_X11_SCALE_FACTOR`
no longer crashes the app (step 7 of `docs/decisions/no-crash-audit.md`):

- `src/linux/x11/client.rs`: `get_scale_factor` logs a warning and ignores a
  value that is neither `randr` nor a positive normal number, falling back to
  the Xft.dpi / RandR detection, instead of panicking.

Type-checked with `cargo check --target x86_64-unknown-linux-gnu` on macOS;
not built or run on Linux. See `docs/decisions/gpui-fork-panics.md`.

The Quill project also changed it in 2026 so an X11 window follows the
desktop's scale instead of the monitor's pixel density
(`docs/decisions/x11-desktop-scale.md`):

- `src/linux/x11/xsettings_scale.rs` (new): reads the scale from an
  `_XSETTINGS_SETTINGS` property: `Gdk/WindowScalingFactor` times a chosen
  text DPI (`Gdk/UnscaledDPI`, else `Xft/DPI` when no window scale is set)
  over 96, the rule Chromium and Qt use (GTK 3 applies the DPI to fonts
  only). `Xft/DPI` beside a window scale is pre-multiplied (gsd-xsettings)
  or measured from the screen (xfsettingsd), so it is ignored; an
  out-of-range value counts as unset. A manager that sets neither a window scale nor a
  chosen DPI gives no answer. Unit tests, including bytes captured from
  xfsettingsd and xsettingsd (`xsettings_fixtures/`), run with
  `scripts/test-x11-scale.sh`.
- `src/linux/x11/client.rs`: `get_scale_factor` asks the XSETTINGS manager
  (`get_xsettings_scale_factor`) after `GPUI_X11_SCALE_FACTOR` and `Xft.dpi`
  and before the RandR physical-size guess, which is now reached only when
  no XSETTINGS manager answers. This replaces upstream's
  `TODO: Use scale factor from XSettings here`.
- `src/linux/x11.rs`: declares the new module.

Built and run on Xfce (Ubuntu 24.04, X11): the default window opens at
scale 1.0 where the RandR guess gave 1.75. Not run on other desktops.

The Quill project also changed it in 2026 for Agent access's screenshots
(`docs/decisions/agent-access.md`, phase 5 step 3):

- `src/linux/x11/window.rs`, `src/linux/wayland/window.rs`:
  `capture_image` renders the scene through `WgpuRenderer::capture_scene`,
  and answers with an error while the window state is borrowed. Adds the
  `image` dependency (no default features). Type-checked with
  `cargo check --target x86_64-unknown-linux-gnu` on macOS; not run on
  Linux by the author.

The Quill project also changed it in 2026 so Wayland events the protocol
allows no longer panic on the main thread (sweep finding linux-windows-5):

- `src/linux/wayland/client.rs`: a keymap xkb cannot parse is logged and the
  previous keymap kept (`compile_keymap`, was `expect`); `Modifiers` and `Key`
  events that arrive with no keymap (a compositor that sent `no_keymap`, a
  non-XkbV1 format, or one xkb refused) are dropped with a log
  (`update_modifiers`, was `unwrap`); drag enter skips the offer when no
  pipe can be made (was `Pipe::new().unwrap()`).
- `src/linux/wayland/clipboard.rs`: a clipboard read returns nothing when no
  pipe can be made, and `flush_for_reply` waits for a full socket
  (`WouldBlock`, which `Connection::flush` reports as an error) to drain
  instead of `flush().unwrap()`. Tests in both files ran with
  `cargo test -p gpui-pre-linux -p quill --lib --features quill/demo-capture`
  (the second package turns on `gpui/test-support`) on Linux.

The Quill project also changed it in 2026 so X11 draws a refused frame again
(sweep finding linux-windows-10):

- `src/linux/x11/present_retry.rs` (new) and `src/linux/x11/window.rs`: when
  `WgpuRenderer::draw` returns false (suboptimal, lost, outdated, timed-out
  or occluded surface), the next refresh forces a frame, up to 8 in a row,
  and a parked refresh timer is woken for it. Upstream ignored the result,
  so the window kept stale content until the next invalidation. Wayland
  already retries through `PresentationState`.

The Quill project also changed it in 2026 for `WgpuRenderer::recover`'s new
`Recovery` result (sweep finding linux-windows-3, see gpui-pre-wgpu's
QUILL-CHANGES.md):

- `src/linux/x11/window.rs`: while an attempt is not yet due the window
  keeps its refresh timer running and forces a frame only once the attempt's
  instant has passed, instead of forcing a full frame (and a 350 ms sleep)
  on every refresh. After `GaveUp` nothing is forced and the timer parks.
- `src/linux/wayland/window.rs`, `src/linux/wayland/client.rs`: a calloop
  timer (`run_for_window_at`) asks for one frame when the attempt is due.
  The device-lost branch of `draw` clears `redraw_requested`, and
  `complete_frame` parks the frame loop while an attempt is pending, so the
  window is not redrawn every refresh interval in between (the first
  version of this change still was: the branch returned before clearing
  the flag, so each attempt's request kept the retry timer ticking at the
  refresh rate). The device-lost path no longer unwraps the surface's
  backend.
- After a recovery that landed on a software adapter, both backends call
  `WgpuRenderer::probe_hardware` from a calloop timer at
  `hardware_probe_at`, re-arm it at the instant it returns, and redraw
  when the renderer was rebuilt.
- Both backends close a window on `Recovery::CloseWindow` from a calloop
  timer (`run_for_window_at`, also in `src/linux/x11/client.rs`), outside
  the draw, without asking `should_close`, as Windows destroys the window.

The Quill project also changed it in 2026 so the Wayland keymap cannot crash
the app (sweep bundle B13, N46):

- `src/linux/wayland/client.rs`: `compile_keymap` reads the keymap file with
  `read_exact_at` after checking its length, instead of
  `xkb::Keymap::new_from_fd`, which maps the `size` the compositor sent: a
  file shorter than that raised SIGBUS once xkb read past its end, and a
  size of 0 underflowed. A size the file does not hold (or above 16 MiB) is
  refused like a keymap xkb cannot parse. Tests:
  `a_keymap_shorter_than_its_size_is_refused` (SIGBUS with the old mapping),
  `the_compositors_keymap_compiles`.

The Quill project also changed it in 2026 so typing works when the
compositor's first keymap is unusable (sweep bundle B13, N47):

- `src/linux/wayland/client.rs`: when no keymap was installed yet and the
  compositor sent `no_keymap`, a non-XkbV1 format or a keymap xkb refuses,
  `keymap_to_use` installs the default keymap (libxkbcommon's from the
  system rules, else the built-in one) instead of dropping every key. With
  a keymap already installed it is kept, as before.
- `src/linux/wayland/default_keymap.xkb` (new): a US keymap compiled by
  libxkbcommon from xkeyboard-config 2.41 (MIT/X11-style notices, shipped as
  `licenses/xkeyboard-config-COPYING.txt` and listed in `THIRD_PARTY.md`),
  for systems without xkeyboard-config. Test: `without_a_usable_first_keymap_keys_type_with_the_default`.

The Quill project also changed it in 2026 so GPU recovery arms each timer
once (sweep bundle B13, N42):

- `src/linux/recovery_timers.rs` (new): the retry, hardware-probe and close
  timers a window has armed, at most one of each. A timer carries the
  instant it was armed for and does nothing once that is not the window's.
- `src/linux/x11/window.rs`: a recovery attempt that is not due yet arms one
  `run_for_window_at` timer for its instant (`recovery_retry_due`), as on
  Wayland, instead of keeping the refresh timer running at the refresh rate
  until then; the refresh timer parks while it waits.
- Both backends: a second recovery no longer starts a second hardware-probe
  chain, and every draw before a `CloseWindow` runs no longer arms another
  close. Tests: `recovery_timers::tests`.
- Both backends arm the hardware-probe timer from every draw while the
  shared context is a software fallback (`hardware_probe_at`, deduplicated
  by `RecoveryTimers`), so a window that adopted the fallback or opened on
  it looks for the GPU as well (sweep bundle B13, N45). The clients make the
  shared context with `GpuContext::default()`.
- `src/linux/wayland/clipboard.rs`: `send_bytes` logs a source the event
  loop refuses instead of unwrapping. The refused source closes the pipe, so
  the app reading the paste gets an empty one (sweep X14).

## Snapshots

Changed by the Quill project in 2026 (docs/decisions/snapshot-transitions.md):
`src/linux/x11/window.rs` and `src/linux/wayland/window.rs` forward
`snapshot_max_side`, `draw_snapshot` and `take_snapshot_losses` to the wgpu
renderer, through `try_borrow` so a busy window reads as no support.

## FreeBSD support

Added in PR #1552: `src/linux/platform.rs` enables `SystemPowerEvent`,
`start_power_listener`, and `listen_for_system_power_events` on
`target_os = "freebsd"` alongside Linux.

## Wayland activation tokens and immediate flush

Changed by the Quill project in 2026 (issues #1556, #1557):

- `src/gpui_linux.rs` and `src/linux.rs`: `with_activation_token` scopes an
  external Wayland `xdg_activation_v1` token (forwarded from a second launch's
  `XDG_ACTIVATION_TOKEN` or a notification daemon's `ActivationToken` D-Bus
  signal) to the next `WaylandWindow::activate` call on the UI thread,
  clearing any unconsumed token when the scope exits.
- `src/linux/wayland/window.rs`: `WaylandWindow::activate` passes that
  compositor-issued token directly to `xdg_activation_v1::activate`, no longer
  drops activation when `app_id` is unset, and flushes the Wayland socket
  immediately so requests reach the compositor while the window is occluded.

## X11 key repeat (`is_held`) tracking

Changed by the Quill project in 2026 (`src/linux/x11/client.rs`):

- Tracks held X11 keycodes across `Event::KeyPress` and real
  `Event::KeyRelease` (after synthetic auto-repeat release suppression),
  clearing held state on `Event::FocusOut`, and populates
  `gpui::KeyDownEvent::is_held` so holding `Alt` or `F10` cannot repeatedly
  toggle the app menu bar (whether or not `DetectableAutoRepeat` is enabled).
- Test: `x11_key_repeat_sets_is_held`.

## X11 modifier state across focus changes

Changed by the Quill project in 2026 (`src/linux/x11/client.rs`):

- `Event::XkbStateNotify` updates `modifiers`, `capslock` and the
  `last_*_changed_event` pair even while no window has keyboard focus (only
  the `ModifiersChanged` dispatch needs a focused window), and no longer skips
  the keyboard layout change check then.
- `Event::FocusIn` sets `modifiers`/`capslock` from the XKB state before
  `set_active(true)`, so a window turning active reads the keys held now. The
  `Alt` of an `Alt+Tab` into the window was pressed (and its
  `XkbStateNotify` delivered) before `FocusIn`; it used to be dropped, and
  releasing it read as a standalone `Alt` tap.

## Wayland keyboard focus deferral across `Enter` and `Modifiers`

Changed by the Quill project in 2026 (`src/linux/wayland/client.rs`):

- Replaced `keyboard_focused_window: Option<WaylandWindowStatePtr>` with an
  explicit 3-state `WaylandKeyboardFocus` (`Unfocused`, `PendingModifiers(W)`,
  `Focused(W)`).
- `wl_keyboard::Event::Enter` now enters `PendingModifiers(window)` without
  calling `set_focused(true)` immediately, deferring window activation until the
  protocol-mandated `wl_keyboard::Event::Modifiers` updates `state.modifiers`
  (or until `wl_keyboard::Event::Key` or `flush_pending_keyboard_focus` after
  `queue.dispatch_pending`), so `Alt+Tab` activation snapshots held modifiers
  with `saw_other_input: true` and releasing `Alt` never synthesizes a
  standalone `alt` keystroke.
- `wl_keyboard::Event::Leave` transitions `PendingModifiers` back to `Unfocused`
  and clears compose/pre-edit state without sending a mismatched
  `set_focused(false)`.
- Tests: `wayland_keyboard_focus_*` unit tests in `src/linux/wayland/client.rs`.

## Untracked modifier keysyms cancel pending standalone modifier taps

Changed by the Quill project in 2026 (`src/linux/platform.rs`,
`src/linux/x11/client.rs`, `src/linux/wayland/client.rs`):

- `is_gpui_modifier_keysym` (`src/linux/platform.rs`): identifies the XKB
  modifier keysyms tracked by GPUI's `Modifiers` (`Shift_L`/`Shift_R`,
  `Control_L`/`Control_R`, `Alt_L`/`Alt_R`, `Meta_L`/`Meta_R`,
  `Super_L`/`Super_R`).
- Both `Event::KeyPress` (`src/linux/x11/client.rs`) and
  `wl_keyboard::Event::Key` (`src/linux/wayland/client.rs`) emit
  `PlatformInput::CancelPendingModifier` when an untracked modifier/lock
  keysym (such as `Caps_Lock`, `Num_Lock`, or `ISO_Level3_Shift`) is pressed
  while a tracked modifier is held, after dropping client `RefCell` borrows.
- Test: `is_gpui_modifier_keysym` unit test in `src/linux/platform.rs`.


## Wayland touchscreen input

- `src/linux/wayland/client.rs`: binds `wl_touch` and forwards contacts to
  the window as `PlatformInput::Touch`, so gpui's touch gesture recognizer
  scrolls with momentum, taps and long-presses instead of the compositor's
  emulated pointer drags.
- `src/linux/wayland/touch.rs`: `TouchTracker`, the contact bookkeeping,
  free of Wayland objects and of the clock so it is unit tested. Motions
  are sent once per `wl_touch` frame, oldest first (a motion not yet sent
  goes out before its release), with `TouchEvent::timestamp` mapped from
  the event's `time` by `touch_instant`: fling velocity follows when the
  compositor saw the finger, not when a busy main thread handled it. A
  mapped time is never later than now, and a time that goes back within a
  gesture (including the `u32` millisecond clock wrapping) maps to `None`.
- A touch down reusing the id of a contact in progress cancels that
  contact, even when the new one is on a surface that is not ours. A
  `wl_touch` cancel, and the seat losing its touch capability, cancel every
  contact, so gpui's recognizer is never left waiting for a release.
- Tests: `wayland::touch::tests` (run by CI's vendored Linux backend step).

## Wayland touchpad scroll phases and inertial scrolling

Added in PR #1668:

- `src/linux/wayland.rs`: declares the new `momentum` module.
- `src/linux/wayland/momentum.rs` (new): `Momentum`, `Edge`, `Step`, and
  `Fling`, free of Wayland objects and the clock so they are unit tested.
  Tracks recent `AxisSource::Finger` motion within a 60 ms velocity window,
  turns lift-off motion into a coast along Chromium's `ui::FlingCurve` (with
  finite-velocity guards and per-axis ratios normalized by `max_speed` so
  speeds above `curve_velocity(0.)` stay capped), and tracks frame gesture
  edges (`Begins`, `Ends`, `BeginsAndEnds`). `cancel()` stops only a coast so
  mid-swipe hold gestures and stray clicks keep an active scroll going, while
  `reset()` abandons both tracking and coasting on `wl_pointer::Event::Leave`.
- `src/linux/wayland/client.rs`: binds `zwp_pointer_gesture_hold_v1`
  (pointer-gestures v3) so `Hold::Begin` stops a coast; records `scroll_edge`
  and feeds `Momentum` on `AxisSource::Finger` motion and `AxisStop`; emits
  `TouchPhase::Started` / `Moved` / `Ended` in `wl_pointer::Event::Frame`;
  drives coast steps from a 2 ms calloop timer (`start_coast`); stops a coast
  on `Button`, `Axis` (`Wheel`), and `Hold::Begin`; and resets `momentum`,
  clears pending `scroll_edge` / `continuous_scroll_delta`, and emits
  `TouchPhase::Ended` (when `Started` was already sent) on
  `wl_pointer::Event::Leave`.
- Tests: `wayland::momentum::tests` (run by CI's vendored Linux backend step).
