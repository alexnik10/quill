# Changes made by the Quill project

This directory is gpui_platform_windows 0.3.0 from crates.io (Apache-2.0,
`LICENSE-APACHE`), GPUI's Windows platform, used through `[patch.crates-io]` in Quill's
`Cargo.toml`. The commit `9dce58e0820b13c52f61b65eaf640ea065238e24`
("Vendor the unmodified gpui_platform_windows 0.3.0 registry copy of gpui_platform_windows") added the
unmodified registry copy (without the registry's `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.toml.orig` and `Cargo.lock`), so
`git diff 9dce58e0820b13c52f61b65eaf640ea065238e24 -- third_party/gpui-platform-windows`
shows every change. (The patch was first made on 0.3.7, carried to 0.3.8 in
`docs/decisions/codex-gpui-kit-0.7.1.md` and to 0.3.9 in `docs/decisions/gpui-kit-0-7-3.md`, to 0.3.10 in `docs/decisions/gpui-kit-0-8-1.md`, to 0.3.11 in `docs/decisions/gpui-kit-0-9-0.md`, to 0.3.12 in `docs/decisions/gpui-pre-0-3-12.md`, to 0.3.14 in `docs/decisions/gpui-kit-0-11-0.md`, to 0.3.15 in
`docs/decisions/gpui-kit-0-12-0.md`, to 0.3.16 in `docs/decisions/gpui-kit-0-13-0.md`, and to the official `gpui_platform_windows` 0.3.0, which replaces `gpui-pre-windows`, in `docs/decisions/gpui-kit-1-0-0.md`.)

Notification popups never take the keyboard (#1798), in `src/window.rs` and
`src/events.rs`. `resize` passes `SWP_NOACTIVATE | SWP_NOZORDER`
(`RESIZE_FLAGS`): upstream's `SetWindowPos` without them activated the window it
resized, so a notification sized right after opening took the keyboard from the
composer. `WM_MOUSEACTIVATE` answers `MA_NOACTIVATE` for a `PopUp` opened with
`focus: false` (`activates_on_click`), so its close button and "Hide all" leave
the keyboard where it is; `activate` still activates it (inline reply). Every
other window answers `MA_ACTIVATE` as before. Tests:
`window::non_activating_tests` (Windows only). Not tried by hand on Windows.

Alt codes stay Windows' (#1765): Alt and a digit of the number pad, with no
other modifier, is never dispatched as a key (`is_alt_code_digit`, in
`handle_keydown_msg`, `src/events.rs`), so `TranslateMessage` can build the
character (Alt+0151, Alt+130). The keys are named as the digits above the
letters, so the account chords (Alt+1..6) took them once they stopped being
passed on. Alt and a digit above the letters is a shortcut as before. Tests:
`events::alt_code_tests` (Windows only).

Window control hit test at the asked point (#1743): `WM_NCHITTEST` was answered
from the last mouse position, so a touch or pen tap with no mouse move before
it could be taken for a title bar press. `PlatformWindow::window_control_hit_point`
gives the message's point, and `Window::window_control_area_at` decides for it.
Not tried on a touch screen.

0.3.0 note (`docs/decisions/gpui-kit-1-0-0.md`): official
`gpui_platform_windows` 0.3.0 replaces `gpui-pre-windows` 0.3.16 (library
`gpui_platform_windows`, renderer `gpui_renderer_d3d11`). Upstream renamed
`scheduler` to `gpui_scheduler`, the restart variables to `GPUI_RESTART_*`,
and added a DirectWrite combining-mark test. 154 hunks: 153 applied
verbatim, 1 ported (Quill's vsync loop with `panic_guard`, `FRAME_GATE` and
device-loss recovery, on `gpui_scheduler::Instant`); none dropped.
**Cross-checked for `x86_64-pc-windows-msvc` only; runtime-tested in CI.**

0.3.16 note: upstream extracted the D3D11 renderer (`directx_atlas`,
`directx_devices`, `directx_renderer`, `shaders.hlsl`, `build.rs`) into
`gpui-pre-d3d11`. All of Quill's Windows renderer patches now live in
`third_party/gpui-pre-d3d11/QUILL-CHANGES.md`; `src/gpui_windows.rs`
re-exports `gpui_d3d11::hdr_output` under `#[cfg(feature = "d3d11")]`,
`src/graphics.rs` adds `#[cfg(not(feature = "d3d11"))]` stubs for
`D3D11Session` device-loss helpers and snapshot/`render_to_image` methods, and
`src/platform.rs` / `src/events.rs` route device-loss recovery through
`GraphicsSession` while keeping Quill's backoff retries, `VsyncGeneration`
checks, and `unregister_window` (`FRAME_GATE.forget`). In `src/direct_write.rs`, upstream added `tab_intervals`, `is_line_separator`
splitting, O(1) `StringIndexConverter`, `glyph_utf16_start_indices`,
`ShapedGlyphs`, and `rtl_runs_are_laid_out_in_visual_order`. Quill keeps
`layout_bidi_runs` (`visual_runs`), RTL `PlacedRun` normalization, U+2028/U+2029
-> U+200B substitution without splitting (so a line keeps one UAX #9 base
direction across separators for `crates/text-conformance`), and the Hebrew tab
test cases, and adapts `rtl_runs_are_laid_out_in_visual_order` to Quill's UAX #9
P2/P3 first-strong base direction (`"שלום abc"`) and per-run mixed-direction tab
stops (`"a\tאב\tb"`).

0.3.15 note: upstream reports a cloaked window (another virtual desktop, a
hidden tab) as not presentable (`is_window_presentable`, a
`WM_GPUI_PRESENTABILITY_CHANGED` message) and dropped its NVIDIA and AMD driver
probes. Quill takes both. The message id is `WM_USER + 14`, since Quill's
`DESTROY_AFTER_DEVICE_LOST` already holds `WM_USER + 11`. The vsync thread
checks presentability for parked windows too and posts the change, but parks
and wakes frames by `is_window_shown` (visible and not minimized), so a
cloaked window's frame demand is not dropped; an uncloak while every window is
parked is reported at the next demand. Compile-checked only.

0.3.14 note: upstream draws opaque quads first in a depth pre-pass. A frame
with glass draws without it and without a depth view (a lens batch rebinds
the target alone); the quad shader culls opaque rectangles only when the
pre-pass ran. The scRGB output wrappers cover the new opaque-quad and
path-tile shaders, the global constants carry both the depth scale and the
HDR output, and the shader-file match names the new modules. Pipelines now
draw from a batch start; the HDR and NV12 surface shaders index from zero,
so they keep a Quill `PipelineState::draw_with_texture` that binds the
texture and the pipeline's depth state.

The Quill project changed it in 2026 so an idle window stops receiving a
`WM_PAINT` and a GPUI frame request on every vblank:

- `src/frame_idle.rs` (new, identical to
  `third_party/gpui-pre-linux/src/linux/x11/frame_idle.rs`): the idle
  decision. After 250 ms of frames that neither drew, presented nor asked for
  another frame, with no frame demand from GPUI in between, a window parks
  and gets no invalidations at all. A demand on a parked window invalidates
  it once and leaves it parked; that frame unparks it if GPUI asked for
  another frame during it or it came within 100 ms of the last woken frame
  (the macOS `link_pace.rs` rule), so a caret blink costs one `WM_PAINT` and
  not 250 ms of them. A deferred re-entrant draw unparks it outright
  (`keep_frames_running`), since only a vsync invalidation retries it.
  `vsync_has_work`
  decides when the vsync thread may sleep, `contact_frames` what a touchpad
  contact needs. Unit tests run with `scripts/test-frame-idle.sh`.
  `QUILL_IDLE_FRAMES=0` (or `off`), read once, disables parking (upstream
  behavior).
- `src/vsync.rs`: `FrameGate`, the set of parked windows shared with the
  vsync thread, which sleeps on a condition variable, with no timeout, while
  every window is parked (or there is none), until an unpark or `wake` (the
  thread must stop or check its device). It is generic over the window
  list's entry type (0.3.8 tracks each window with its frame signal), and
  `parked_windows` snapshots the parked set before the vsync thread reads the
  window list.
- `src/platform.rs`: upstream's `begin_vsync_thread` invalidates every window
  on every vblank. It now waits on `FrameGate` first and skips parked windows
  (they get no frame signal either); the device-lost check and 0.3.8's stop
  flag still run on every iteration it is awake. Stopping vsync (headless
  mode, dropping the platform) wakes it. A new window is unparked (in case a
  closed one had the same handle), or parked if it was created hidden; a
  closed one is forgotten.
- `src/window.rs`: `draw` and `schedule_frame` mark activity; the new
  `frame_waker` unparks a parked window and invalidates it at once
  (`demand_frames`), except while the window is hidden or minimized;
  `resume_frames` does the same without that check; `park_frames` parks the
  window and its idle state together; `frames_after_draw` applies the idle
  decision.
- `src/events.rs`: `draw_window` applies the idle decision after each frame
  request, kept running while a forced render is pending (device-loss
  recovery) or a touchpad gesture may be in progress; a draw deferred because
  another draw was in progress, and a Direct Manipulation hit test, unpark
  the window. `WM_SHOWWINDOW` parks a window that was hidden (it gets no
  `WM_PAINT`, so the idle decision could not run) and resumes one that is
  shown again (Quill hides the main window to the tray with `ShowWindow`,
  `docs/decisions/codex-gpui-window-controls.md`); minimizing parks it the
  same way, and every other `WM_SIZE` demands frames. A renderer resize
  failure wakes the vsync thread for its device check. A touchpad contact
  arms a 250 ms window timer (`poll_touchpad_contact`): after the contact's
  5 s of frames it updates the viewport, resumes frames once a gesture
  starts or input is waiting, and stops 60 s later.
- `src/direct_manipulation.rs`: the viewport runs in manual-update mode and
  only advances when `draw_window` calls `update`, so it reports what the
  window owes it (`contact_frames`): frames while it is running or in
  inertia or a touchpad contact was handed to it in the last 5 s, a poll for
  the next 60 s.
- `src/gpui_windows.rs`: declares the new module.

Until `docs/decisions/sweep-idle-heartbeat.md` a parked window still got one
invalidation a second as a fail-safe; that heartbeat is gone. Those changes
are type-checked and linted with `cargo clippy --target
x86_64-pc-windows-msvc` on macOS and ran in CI's WARP launch smoke (idle
wakeups printed there); not run on a Windows machine with a GPU, a touchpad
or a second monitor.

The Quill project also changed it in 2026 so a toast can carry the sender's
picture and an inline reply field, which GPUI's `SystemNotification` (in the
unvendored `gpui` crate) has no fields for:

- `src/notification_extras.rs` (new, public, identical to
  `third_party/gpui-pre-macos/src/notification_extras.rs`; unit tests run
  with `scripts/test-notification-extras.sh`): `NotificationExtras { image,
  photo, text_input }` registered under the notification's tag with
  `set_notification_extras` before `App::show_system_notification`, and
  `take_reply_text(tag)` for the text typed into the field, parked by the
  backend before the response is sent.
- `src/system_notifications.rs`: `toast_document` takes the extras; the
  image becomes `<image placement="appLogoOverride" hint-crop="circle"
  src="file:///...">`, the photo an inline `<image src="file:///...">` under
  the text, the action named in `text_input` an `<input
  type="text">` with a send button (`hint-inputId`,
  `activationType="background"`, as Telegram Desktop's `fastReply`). The
  `Activated` handler reads that input from `UserInput()` into the side
  channel when the send button fired.
- `Cargo.toml`: adds the `Foundation_Collections` feature of `windows` for
  `ValueSet` (`UserInput`) to 0.3.9's trimmed feature list.
- `src/gpui_windows.rs`: declares the new module.

Each changed source file starts with a comment saying so. The changes are
licensed under Apache-2.0, like the rest of the crate. Background and what
still needs a live check: `docs/decisions/codex-idle-frames-x11-windows.md`;
notifications: `docs/decisions/codex-notify-native.md`.

The Quill project also changed it in 2026 so a window can switch between the
system frame and an application-drawn one while it is open (Telegram
Desktop's "Use system window frame"). GPUI fixes this at creation from
`TitlebarOptions::appears_transparent`, and `request_decorations` is a no-op on
Windows and is called with `Server` during every window's creation, so it
cannot carry an opt-in:

- `src/native_frame.rs` (new, public): `set_native_frame(hwnd, native)`
  flips the window's `hide_title_bar` and sends `SWP_FRAMECHANGED`, so
  `WM_NCCALCSIZE` and `WM_NCHITTEST` start or stop leaving the system title
  bar and caption buttons alone.
- `src/window.rs`, `src/events.rs`: `hide_title_bar` is a `Cell<bool>`;
  `notify_frame_changed` is `pub(crate)`.
- `src/gpui_windows.rs`: declares the new module.

Not built or run on Windows by the author (no Windows machine); see
`docs/decisions/codex-misc-bundle.md`.

The Quill project also changed it in 2026 so a lost GPU device or a failed
DirectX start no longer crashes the app (step 7 of
`docs/decisions/no-crash-audit.md`):

- `src/platform.rs`: when the vsync thread's device recreation fails,
  `recover_from_gpu_device_lost` retries it after 0.5 s, 2 s and 5 s (each
  round still makes upstream's five quick attempts). If every round fails it
  logs the error, posts `WM_GPUI_DESTROY_AFTER_DEVICE_LOST` to every window
  and stops the vsync thread, instead of `panic!("Device lost: ..")`. If
  DirectX can't be initialized at launch, `connect_initially` logs the error
  and stays headless instead of panicking, and `open_window` returns
  `failed to initialize DirectX: <cause>` so the app can report it.
  `hide_other_apps` and `unhide_other_apps` are no-ops instead of
  `unimplemented!()`.
- `src/events.rs`: a window whose renderer can't recover from a lost device
  retries after 0.2 s and 0.5 s, then logs and posts itself
  `WM_GPUI_DESTROY_AFTER_DEVICE_LOST` (new, `WM_USER + 11`; 0.3.9 took
  `WM_USER + 10` for `WM_GPUI_DISPLAYS_CHANGED`) instead of
  panicking; that message calls `DestroyWindow`, so the normal `WM_DESTROY`
  close path runs even if the app hides windows on `WM_CLOSE`.
- `src/directx_renderer.rs`: `pre_draw` and `present` return an error
  instead of `expect`/`unwrap` when the renderer has no resources or devices
  (what a failed recovery leaves), so a draw queued before the window is
  destroyed can't panic. The renderer keeps its creation-time
  `disable_direct_composition`; upstream re-derived it from
  `direct_composition`, which each recovery attempt clears, so every retry
  after a failed attempt lost DirectComposition. The `dxgi_device` unwraps
  on that path return errors.
- `src/directx_devices.rs`: `try_to_recover_from_device_lost` is a loop
  instead of `find_or_last(..).unwrap()`.
- `src/platform.rs`, `src/events.rs`: after an unrecoverable device loss
  the vsync thread posts `WM_GPUI_GPU_DEVICE_GONE` (`WM_USER + 12`) to the
  platform window, which drops the dead devices (so `is_windowed()` is false
  and `open_window` returns the reason; `request_windowing(Windowed)` can
  attach new ones). `close_one_window` logs an untracked window instead of
  unwrapping, and `handle_gpui_events` returns `None` instead of
  `unreachable!()`.

Type-checked with `cargo check --target x86_64-pc-windows-msvc` on macOS;
not built or run on Windows. See `docs/decisions/gpui-fork-panics.md`.

The Quill project changed it in 2026 to draw HDR stills (CPU pixels in a
`SurfaceFrame`, from the vendored gpui-pre core) in HDR on displays with
Windows HDR on (`docs/decisions/hdr-viewer-windows.md`):

- `src/hdr_output.rs` (new): `set_hdr_output(hwnd, on)` records that a
  window wants HDR output; `display_info(hwnd)` reads whether its display is
  in HDR mode (`IDXGIOutput6::GetDesc1`, colour space
  `RGB_FULL_G2084_NONE_P2020`), its peak (`MaxLuminance`) and the user's SDR
  white (`DisplayConfigGetDeviceInfo`, `DISPLAYCONFIG_SDR_WHITE_LEVEL`),
  cached for a second.
- `src/hdr_surfaces.rs` (new, a child module of `directx_renderer`): uploads
  each `SurfaceFrame` into an `R16G16B16A16_FLOAT` texture with a mip chain
  (cached by frame id, last two), draws it with the `hdr_surface` shaders,
  and switches the swap chain to `R16G16B16A16_FLOAT` +
  `DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709` (scRGB) while the window wants
  HDR output and its display is in HDR mode, and back to 8-bit sRGB
  otherwise. A failed switch is logged and not retried until the window
  releases HDR output; `hdr_output::hdr_failed(hwnd)` reports it, so the
  app can say the picture shows in standard range.
- `src/directx_renderer.rs`: `draw_surfaces` draws through
  `hdr_surfaces`; `draw` syncs the output mode first; `GlobalParams` carries
  `hdr_output` and `output_scale` (SDR white in scRGB units); resizing keeps
  the current format; device loss resets to 8-bit; the opaque clear colour
  is SDR white in either mode; `render_to_image` refuses an HDR swap chain.
- `src/shaders.hlsl`: every pixel shader that writes the swap chain ends
  with `to_output` (exact sRGB decode times `output_scale` in scRGB, the
  colour unchanged otherwise), so the UI looks the same in both modes; path
  rasterization into the 8-bit intermediate is unchanged. New
  `hdr_surface_vertex` / `hdr_surface_fragment`: unpremultiply, tone-map to
  the frame's headroom (the curve of the Metal shader) and write scRGB, or
  clip to SDR white on an 8-bit swap chain.
- `build.rs` compiles the `hdr_surface` module; `Cargo.toml` adds the
  `Win32_Devices_Display` feature.

Type-checked and linted with `cargo clippy --target x86_64-pc-windows-msvc`
on macOS and the HLSL validated with glslang; not run on Windows.

The Quill project changed it in 2026 to draw video pictures as NV12
(`SurfaceFormat::Nv12` from the vendored gpui-pre core) and convert them on
the GPU, so the decoder skips its BGRA conversion and a 1080p picture
uploads 3 MB instead of 8 MB (`docs/decisions/video-player-nv12.md`):

- `src/yuv_surfaces.rs` (new, a child module of `directx_renderer`): each
  NV12 `PaintSurface` is uploaded with `UpdateSubresource` into an
  `R8_UNORM` luma texture and an `R8G8_UNORM` half-size chroma texture,
  only when its frame id is new. Texture pairs are slots reused for the
  next picture of the same size (up to 16, one per clip on screen; a slot
  not drawn for two frames is freed) and remade when the size changes. A
  slot whose frame is in the current scene is never handed to another
  frame (`begin_frame`), so two clips of one size don't trade slots and
  re-upload every frame. The per-surface instance data carries
  `YuvColor::rgb_rows` (the BT.601/BT.709 matrix and full/limited range,
  picked in gpui-pre). The chroma slot (`t2`) is unbound after each draw.
- Each NV12 frame is marked drawn or refused (`SurfaceFrame::mark_*`). A
  frame is refused when the NV12 pipeline couldn't be made for this
  renderer, its textures can't be made, its planes don't match its size,
  or it is larger than a texture. After a texture failure the renderer
  refuses NV12 for 120 frames, then tries again. The producer shows a
  refused frame as an image; nothing fails the frame, and one window's
  failure doesn't change what another window draws.
- `src/surface_support.rs` (new, crate-private): with `QUILL_TRACE_VIDEO`
  set, uploads print `VU,nv12,<bytes>,<us>`, and atlas uploads of 64 KiB
  and up print `VU,atlas,<bytes>,<us>` (`directx_atlas.rs`), so the two
  paths can be compared.
- `src/directx_renderer.rs`: `draw_surfaces` sends each surface, in order,
  to `hdr_surfaces` or `yuv_surfaces` by format; the NV12 pipeline is an
  `Option` (a failure to make it doesn't fail the renderer); slots age at
  the end of each frame and go with the HDR textures in a frame without
  surfaces.
- `src/shaders.hlsl`: `yuv_surface_vertex` / `yuv_surface_fragment`: sample
  luma (`t0`) and chroma (`t2`), `dot` each row with `(y, cb, cr, 1)`,
  saturate, and write through `to_output` (so HDR output mode keeps the
  picture at SDR white). `build.rs` compiles the module.
- `src/hdr_surfaces.rs`: uses its own 8 bytes a pixel (the core's
  `bytes_per_pixel` became `byte_len`) and ignores NV12 frames.

The HLSL was validated with glslang on macOS; the CI Windows release build
compiles it with fxc. Not run on Windows by the author.

## Touchpad inertia is momentum

`src/direct_manipulation.rs`: when the viewport goes from running to
inertia (the fingers lifted) during a scroll, the handler now emits the
gesture's `Ended`, and the inertia deltas that follow stay phaseless `Moved`
events, which is how a macOS trackpad reports momentum. Before, `Ended` came
only when the viewport was ready again, after the inertia, so consumers saw a
held finger throughout the fling. Quill's chat list takes a held edge past a
threshold as a pull that expands the stories strip, and a fling into the top
did that on Windows (`docs/decisions/elastic-chat-list.md`). The final
`Ended` at ready stays and is harmless. Not compiled or run on Windows by the
author of the patch.

The Quill project also changed it in 2026 for Agent access's screenshots
(`docs/decisions/agent-access.md`, phase 5 step 3):

- `src/window.rs`: `WindowsWindow::capture_image` renders the scene through
  `gpui-pre-d3d11`'s `render_to_image`, and answers with an error while the
  renderer is borrowed. Not run on Windows by the author.

Carried to 0.3.10, which validates GPUI's window messages with a per-process
number (`handle_gpui_events`): `WM_GPUI_DESTROY_AFTER_DEVICE_LOST` goes through
that check too and is posted with the validation number, and the dispatcher's
`unreachable!()` for an unknown id returns `None` instead.
- 0.3.10: `direct_manipulation.rs` inertia-start event uses `PlatformInput::Scroll` with `ScrollSource::Pointer` (the 0.3.10 rename).

## A bad DWM refresh report can't stop the vsync thread

Added in 2026, listed in `docs/decisions/no-crash-audit.md` section 4:

- `src/refresh_interval.rs` (new, std-only; unit tests run with
  `scripts/test-refresh-interval.sh`, which CI's `linux-fmt-clippy-test` job
  runs): `refresh_interval` replaces upstream's `retrieve_duration`. Upstream
  divided by `ticks_per_second / 1_000_000`, and its low-period fallback passed
  the refresh rate through the same code, so any rate numerator under 1,000,000
  (60/1, 60000/1001) divided by zero and ended the thread with windows left on
  screen. It also took any large period as the sleep. The new function divides
  counts in `u128` with `checked_div` and returns the first of the two reports
  between 1 ms and 100 ms, or the 60 Hz default.
- `src/vsync.rs`: `get_dwm_interval` calls it. `QPC_TICKS_PER_SECOND` and its
  `unwrap` are gone: a failed `QueryPerformanceFrequency` takes the same `Err`
  path to the default as a failed `DwmGetCompositionTimingInfo`.
- `src/gpui_windows.rs`: declares the new module.

Type-checked with `cargo check -p gpui-pre-windows --target
x86_64-pc-windows-msvc` on macOS. Not run on Windows by the author.

## Device-loss recovery can't deadlock with a window opening or closing

Added in 2026:

- `src/window_list.rs` (new, std-only; unit tests run with
  `scripts/test-window-list.sh`, which CI's `linux-fmt-clippy-test` job runs):
  `for_each_after_unlock` copies a handle out of each window, drops the list's
  guard, then calls back with each handle.
- `src/platform.rs`: `handle_gpu_device_lost` sends through it. Upstream held
  `all_windows.read()` across `SendMessageW`, which waits for the UI thread,
  while `open_window` and `close_one_window` block the UI thread in
  `write()` without pumping messages, so neither thread could move. Every
  other holder of the list either runs on the UI thread or makes only calls
  that do not wait for it (`PostMessageW`, `IsWindowVisible`, `IsIconic`,
  `RedrawWindow` with `RDW_INVALIDATE` alone).
- `src/gpui_windows.rs`: declares the new module.

Type-checked with `cargo check -p gpui-pre-windows --target
x86_64-pc-windows-msvc` on macOS. Not run on Windows by the author.

## Async timers fire on time, not on the 15.6 ms system tick

Added in 2026. Upstream's `dispatch_after` armed a thread-pool timer per
call, and those land on the system timer tick (15.6 ms by default). Measured
on `windows-latest` VMs with no window: a 30 fps wait of 33.3 ms took about
47 ms (23 Hz), a 50 fps wait of 18.4 ms about 32 ms (34 Hz), and a 60 fps wait
of 15.3 ms fits one tick but slipped a whole tick on 1-17% of waits, or 18-32%
with 2 to 6 ms of main-thread work at 60 Hz (48-54 Hz). Through this timer
thread those loops ran at 29.6, 53.3 and 60.1 Hz.

- `src/timer_queue.rs` (new, std-only; unit tests run with
  `scripts/test-timer-queue.sh`, which CI's `linux-fmt-clippy-test` job runs):
  the deadline heap, earliest first, ties in the order added, and the wait
  until the next deadline (none when empty).
- `src/timer_thread.rs` (new): one "Timer" thread fires every
  `dispatch_after` runnable from that heap. It sleeps on a waitable timer made
  with `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION` (Windows 10 1803 and later),
  which needs no process-wide `timeBeginPeriod`, plus an event that a new
  earliest deadline sets. With nothing pending it waits on the event alone,
  with no timeout, so an idle app gains no wakeups. Where the flag is
  rejected it uses a plain waitable timer and holds `timeBeginPeriod(1)` only
  across waits shorter than 100 ms (animation frames), not idle ones.
- `src/dispatcher.rs`: `dispatch_after` schedules on that thread; the
  thread-pool timer remains only for when the thread could not start.
- `src/gpui_windows.rs`: declares the new modules.

Type-checked with `cargo check -p gpui-pre-windows --target
x86_64-pc-windows-msvc` on Linux. Not run on Windows by the author.

## The file pickers free each path and skip items without one

Added in 2026:

- `src/platform.rs`: `file_system_path` copies `GetDisplayName(SIGDN_FILESYSPATH)`
  into a `PathBuf` (as UTF-16, so a name that is not valid Unicode survives)
  and frees the string with `CoTaskMemFree`. Upstream's open dialog never
  freed it, and one item without a file system path (a phone, a library)
  failed the whole selection. Such items are now skipped, and a selection
  with none left returns the error as upstream did. The save dialog uses the
  same helper.

Type-checked with `cargo check -p gpui-pre-windows --target
x86_64-pc-windows-msvc` on Linux. Not run on Windows by the author.

## Giving up on a lost device closes the windows

Added in 2026:

- `src/gpui_message.rs` (new, std-only; unit tests run with
  `scripts/test-gpui-message.sh`, which CI's `linux-fmt-clippy-test` job runs):
  the `WM_GPUI_*` ids move here from `src/events.rs` as `GpuiMessageId`, whose
  value can't be read outside the module. `ValidationNumber::message` is the
  only way to build a `GpuiMessage`, so an id can't reach `PostMessageW` or
  `SendMessageW` without the number. Upstream's ids are plain `u32`s and every
  sender passes the number by hand.
- `src/wrapper.rs`: `GpuiMessage::post` and `send`, the only places that hand
  one to Win32.
- `src/platform.rs`: `destroy_all_windows_after_device_lost` posted
  `WPARAM::default()`, so the windows' `handle_gpui_events` dropped the message
  and every window stayed open and blank. It now gets the number.
- `src/events.rs`, `src/platform.rs`: `handle_msg` passes whatever it does not
  handle itself to `handle_gpui_events`, which parses the id with
  `GpuiMessageId::from_raw` and then checks the number. The window's check now
  calls `log::error!` on a wrong number, as the platform's always did, and
  Quill's `log` backend writes it to `logs/platform.log`.
- `src/dispatcher.rs`, `src/window.rs`: `validation_number` is a
  `ValidationNumber`.
- `src/gpui_windows.rs`: declares the new module.

Type-checked with `cargo check -p gpui-pre-windows --target
x86_64-pc-windows-msvc` on macOS. Not run on Windows by the author.

The Quill project also changed it in 2026 so a window can't survive a device
give-up:

- `src/platform.rs`: the vsync thread no longer posts
  `WM_GPUI_DESTROY_AFTER_DEVICE_LOST` itself. `handle_device_gone` posts it
  after dropping the devices, on the thread that owns the windows. The vsync
  thread read the list before `WM_GPUI_GPU_DEVICE_GONE` arrived, so a window
  opened in between missed the destroy. `open_window` fails from this point
  on, so no window can miss this one.
- `src/window.rs`, `src/events.rs`, `src/platform.rs`: `WM_DESTROY` sets a
  `destroyed` flag that the tracked window shares. A destroyed window stays
  listed until its `WM_GPUI_CLOSE_ONE_WINDOW` arrives, and a post to it fails.
- `src/window_list.rs`: `for_each_open_after_unlock` skips destroyed windows.
  It is std-only, tested by `scripts/test-window-list.sh`.

The Quill project also changed it in 2026 so the end of a session can be
refused like a Dock Quit on macOS:

- `src/platform.rs`: `WM_QUERYENDSESSION` asks `Platform::on_quit_request`
  and answers 0 when it says no. A request with `ENDSESSION_CRITICAL` set
  asks nothing, because that session ends whatever the answer.

## The Windows platform never panics on its own threads

Added in 2026, after an audit of the earlier panic pass
(`docs/decisions/gpui-fork-panics.md`, "Windows, second pass"):

- `src/directx_devices.rs`: `get_device` returns an error for a device
  `D3D11CreateDevice` did not hand back, `get_adapter` skips an adapter
  that fails to cast or has no device or context, stops at
  `DXGI_ERROR_NOT_FOUND`, and returns an error naming the last adapter's
  failure, and
  `DirectXDevices::new` logs an unexpected feature level. No `unwrap` or
  `unreachable!` is left in the file.
- `src/platform.rs`: `begin_vsync_thread` returns the thread's spawn error
  instead of unwrapping it. `attach_gpu` then detaches the GPU again and
  returns the error, so launch fails with the startup alert and
  `request_windowing(Windowed)` fails, instead of the app panicking.
- `src/platform.rs`: the vsync thread's body runs under
  `panic_guard::guarded` (`quill-panic-guard`, a new dependency, so Quill's
  panic hook knows the panic is caught). On a panic it logs and posts
  `WM_GPUI_GPU_DEVICE_GONE` to the platform window, which drops the devices
  and destroys every window, instead of leaving them without frames.
- `src/platform.rs`: each vsync thread has a `VsyncGeneration`, moved on by
  every start (`begin_vsync_thread`) and stop (`detach_gpu`).
  `WM_GPUI_GPU_DEVICE_GONE` carries it in `lparam`, and the platform's
  `WM_GPUI_GPU_DEVICE_LOST` now points at a `RecoveredDevices` that carries
  it. The platform ignores both from an older generation, and answers
  `HANDED_OVER` only when it took the devices; otherwise the thread stops
  without sending them to the windows.
- `src/platform.rs`: `open_window` replaces devices the GPU removed before
  it builds the window (`replace_removed_devices`), instead of failing.
- `src/window_list.rs`: `WindowList` replaces the bare `RwLock` and the
  `for_each_after_unlock` / `for_each_open_after_unlock` helpers. Callers get
  copies only (`snapshot`, `find`) or change it under its own lock (`push`,
  `remove`), so none can hold the lock across `SendMessageW`. `src/platform.rs`
  and `src/vsync.rs` use it; `TrackedWindow` is `Clone`. `WindowList::collect`
  copies into the caller's collection so the module stays std-only, and
  `WindowList::snapshot` in `src/platform.rs` copies into a `SmallVec<[W; 4]>`,
  so the vsync thread's copy on each tick takes no heap for up to 4 windows.
- `src/platform.rs`: after `open_window` lists a new window, it checks the
  window's device against the platform's current one and, when recovery
  replaced the devices meanwhile, sends the window `WM_GPUI_GPU_DEVICE_LOST`
  with the new ones (`hand_over_recovered_devices`).
- `src/timer_step.rs` (new, std-only; unit tests run with
  `scripts/test-timer-step.sh`, which CI's `linux-fmt-clippy-test` job runs):
  the timer thread's next step from its state and the clock, the relative
  `SetWaitableTimer` due time and the fallback wait's timeout.
  `src/timer_thread.rs` uses it and keeps only the Win32 calls.
  `src/gpui_windows.rs` declares the module.

The Quill project changed it in 2026 so opening a window does not build every
shader again:

- `src/directx_renderer.rs`: `PipelineState::new` takes its vertex and pixel
  shader from `shared_shaders`, a per-thread cache keyed by the D3D device.
  Upstream made all ten shader pairs for each window, so every Quill
  notification toast (a pop-up window of its own) had the driver build them on
  the UI thread, and debug builds compiled the HLSL with `D3DCompileFromFile`
  each time. Instance buffers, the swap chain and DirectComposition stay per
  window. Blend and sampler states are left as they were: D3D11 returns the
  existing object for an identical description. A new device after a device
  loss replaces the cache.

`shared_shader_tests` checks the device-loss reset on two WARP devices: a new
device gets shaders made on it and the old device's are dropped. Run it on
Windows with `cargo test -p gpui-pre-windows -p quill --lib --features
quill/demo-capture shared_shader_tests` (the crate is not a workspace member,
so its `test-support` feature comes through Quill's `demo-capture`).

  and answers 0 when it refuses. A request with `ENDSESSION_CRITICAL` set
  asks nothing, because that session ends whatever the answer. When the app
  cannot be asked (broadcasts arrive mid-update, for example inside a COM
  call), it answers 0 and posts `WM_GPUI_QUIT_REQUEST_LATER`
  (`src/gpui_message.rs`), which asks from the message loop and quits if the
  app then allows it. The message's `lparam` counts the asks; after
  `QUIT_ASKS_AGAIN` (`QuitAnswer::step`) the quit counts as refused.
- `src/window.rs`: `set_shutdown_block_reason` calls
  `ShutdownBlockReasonCreate` and `ShutdownBlockReasonDestroy` (the
  `Win32_System_Shutdown` feature in `Cargo.toml`).


The Quill project also changed it in 2026 so text glyphs can be swept: the atlas
forwards `text_glyph_count` and `remove_text_glyphs_unused_since` to its
`AtlasState` (see gpui-pre's `QUILL-CHANGES.md`).

The Quill project added two Windows runner tests in 2026 that need no GPU:
`timer_thread::tests` checks that twenty 1 ms waits on the timer thread's
waitable timer end well inside twenty 15.6 ms system ticks, and
`file_picker_tests` checks that a shell item for a file with a non-ASCII name
gives back its exact path. CI runs them with `cargo test -p gpui-pre-windows -p quill
--lib --features quill/demo-capture --locked -- timer_thread::tests
file_picker_tests`.

The Quill project changed it in 2026 so right-to-left text reads the right
way round. DirectWrite hands `DrawGlyphRun` a right-to-left run (odd
`bidiLevel`) with its glyphs in logical order, advancing leftward from the
run's right edge; upstream placed them left to right like any other run, so
every Hebrew or Arabic word came out mirrored (the bidi engine in gpui-base
shapes each right-to-left run on its own and reads glyph x positions back).
`src/direct_write.rs`: `DrawGlyphRun` places such a run's glyphs from its
right edge (a positive advance offset moves a glyph leftward too) and emits
them in visual order, left to right, as every backend now must
(`crates/text-conformance`); the run
still adds its total advance to the line width. The test
`right_to_left_runs_are_placed_in_visual_order` checks Hebrew alone and mixed
with Latin; the Hebrew cases left `tabs_preserve_native_advances_and_cursor`,
which assumed logical x offsets.

It also takes a line's direction from its first strong character (UAX #9
P2/P3, `unicode_bidi::get_base_direction`, a new dependency in `Cargo.toml`),
as the other backends do: a right-to-left line gets
`DWRITE_READING_DIRECTION_RIGHT_TO_LEFT` with no wrapping and a zero-width
layout box (an infinite one would put every run at x = inf), so the space
after a Hebrew word sits at its left end instead of its right.
`DrawGlyphRun` records each run with the left edge DirectWrite gave it
(`PlacedRun`), and the line lays the runs side by side in that order rather
than the order they were drawn in; `StringIndexConverter` steps back when a
run lies earlier in the text than the last one. Test:
`right_to_left_lines_keep_trailing_spaces_at_the_left`.

The RTL sweep (`docs/decisions/rtl-sweep.md`) changed it again in 2026:
`layout_line` no longer splits a line at U+2028 or U+2029. They reach
DirectWrite as zero-width spaces (no width, no direction, one UTF-16 unit each
so indices still map back), and
the line keeps one base direction, as on CoreText and cosmic-text; each piece
used to take its own. The tab path of `DrawGlyphRun` mirrors the tabs of a
right-to-left run like the glyph path does. `StringIndexConverter` steps back
to an earlier run instead of restarting at the line start, so a long mixed
line converts in linear time. `layout_line` takes the line's runs and levels from UAX #9 (unicode-bidi) and
has DirectWrite shape each single-direction run on its own: DirectWrite's bidi
pass did not keep an isolate (FSI…PDI) apart from its neighbours, so a colon
after an isolated Hebrew name was drawn left of it. The glyphs of each run are
handed over left to right, a letter's points included. `shaping_text_system()` (in `gpui_windows.rs`)
hands out the DirectWrite text system without a window for
`crates/text-conformance`. CI now runs `direct_write::tests` too.

`tabs_preserve_native_advances_and_cursor` checks Hebrew lines again (`אב`,
`aאבb`, `a\tאב\tb`, `א\t\tב`): every character keeps one glyph, a hit test at
a glyph finds its index, a right-to-left line runs backwards in typing order,
and a one-direction line is as wide as DirectWrite's own layout of it. A
cluster that lies past a run's glyphs logs a warning before the rest of the
run is dropped.

## Snapshots & Clipboard

- `src/window.rs`: forwards `snapshot_max_side`, `draw_snapshot` and
  `take_snapshot_losses` to `gpui_d3d11::D3D11Renderer` through `try_borrow`
  (see `third_party/gpui-pre-d3d11/QUILL-CHANGES.md` for renderer details).

- `clipboard.rs`, `platform.rs`: an image write also promises a 24-bit
  `CF_DIB` (delayed rendering). The registered "PNG" format alone pastes
  nowhere in most Windows apps. The hidden platform window owns the
  clipboard and builds the bitmap (transparent pixels over white) only on
  `WM_RENDERFORMAT`, so a copy decodes nothing on the UI thread unless an
  app pastes it; `WM_RENDERALLFORMATS` renders it on quit and
  `WM_DESTROYCLIPBOARD` drops it (`ClipboardRender::{Idle, Pending}`).
- `dib.rs` (moved out of `clipboard.rs`, so Quill tests it on any system):
  reading `CF_DIB`, the pixel offset adds the color masks only after a
  40-byte header, or after a V4 or V5 header that writes them a second time
  (Microsoft documents both). A header under 40 bytes is refused. A palette
  of a picture deeper than 8 bits counts. A 32-bit bitmap whose alpha mask
  is clear in every pixel is made opaque. The registered "PNG" format is read
  in place of a `CF_DIB` offered before it; otherwise the first offered wins.

## App menu bar keyboard activation (`Alt` / `F10`)

Changed by the Quill project in 2026 (`src/window.rs`, `src/events.rs`):

- `WindowsWindow::activate`: skips the synthetic `VK_MENU` `SendInput` wake-up
  when `GetForegroundWindow() == hwnd`, and tags both synthetic `KEYBDINPUT`
  events with `dwExtraInfo = SYNTHETIC_ACTIVATE_ALT_EXTRA_INFO`.
- `events.rs`: drops synthetic `VK_MENU`/`VK_LMENU`/`VK_RMENU` events tagged
  with `SYNTHETIC_ACTIVATE_ALT_EXTRA_INFO` in `handle_keydown_msg`,
  `handle_syskeyup_msg`, and `handle_keyup_msg`, makes `handle_syskeyup_msg`
  return `Some(0)` for `VK_MENU`/`VK_LMENU`/`VK_RMENU`/`VK_F10` even when
  `handle_key_event` returns `None`, suppresses `DefWindowProcW` handling for
  `WM_SYSCHAR` (except `VK_SPACE` and minimized `VK_RETURN`) and `WM_SYSCOMMAND`
  `SC_KEYMENU` (except `VK_SPACE`), handles `VK_LSHIFT`/`VK_RSHIFT`/
  `VK_LCONTROL`/`VK_RCONTROL` in `handle_key_event` via `is_gpui_modifier_vkey`,
  and dispatches `PlatformInput::CancelPendingModifier` when an unmapped key
  (`handle_key_event` returning `None` for a non-modifier virtual key) or a
  `WM_KEYUP` for `VK_MENU`/`VK_LMENU`/`VK_RMENU` interrupts a held modifier.
- Tests: `events::tests` in `src/events.rs`.


## A shown window draws from `WM_PAINT`, not `WM_SHOWWINDOW`

Changed by the Quill project in 2026 after the `RefCell already borrowed`
errors in the `platform.log` of Quill issue #1583 (gpui-pre's "Window
callbacks from inside an App update"). `ShowWindow` sends `WM_SHOWWINDOW`
before it returns, and Quill shows its main window from inside GPUI updates.
`handle_window_visibility_changed` drew the window right there; that draw
could not reach GPUI, and `draw_window` had already drained the pending
Direct Manipulation (touchpad) input into a failing input callback, so that
input was lost.

- `src/events.rs`: `handle_window_visibility_changed` resumes the window's
  frames and invalidates it (`RedrawWindow` with `RDW_INVALIDATE`) instead of
  calling `draw_window`; the message loop draws it with the next `WM_PAINT`.

## Country, region and subdivision flags draw as flags

Changed by the Quill project in 2026 for Quill issue #1705: Segoe UI Emoji has
no flags, so a flag showed as two letters. `src/direct_write.rs` loads the
flags-only font of `crates/flag-font` into its own font collection and sets it
on exactly the flag sequences of every line it lays out, after the line's
metrics are read, as regular upright text. Subdivision flags are shaped as
stand-ins of the black flag's bidi class and UTF-16 length, since DirectWrite
drops tag characters. If the font fails to load, the text system still starts
and flags show as letters. Everything else, other emoji included, shapes as
before.
`docs/decisions/windows-flags.md`; tests in
`crates/text-conformance/tests/flags.rs`.
