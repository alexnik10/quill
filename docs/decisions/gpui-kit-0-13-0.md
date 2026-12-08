# gpui-kit 0.13.0

`gpui-kit`, `gpui-base`, and `gpui-component` move from `=0.12.0` to `=0.13.0`,
every `gpui-pre` crate moves from `=0.3.15` to `=0.3.16`, and Taffy updates to
`0.16.1` (issue #1563). Because `gpui-pre 0.3.16` extracted Windows Direct3D 11
rendering out of `gpui-pre-windows` into a standalone `gpui-pre-d3d11` crate,
Quill now vendors nine crates under `third_party/` (`gpui-pre`, `gpui-pre-apple`,
`gpui-pre-macos`, `gpui-pre-linux`, `gpui-pre-d3d11`, `gpui-pre-windows`,
`gpui-pre-wgpu`, `gpui-base`, and `gpui-component`). `src/pins.rs` records
`GPUI_KIT_VERSION = "0.13.0"`, `.claude/skills/gpui-kit` is refreshed from tag
`v0.13.0` (`gpui-kit-design-guides` had no upstream diff), and
`THIRD_PARTY_LICENSES.md` is regenerated for the updated dependency graph.

## What tdesktop does

Nothing relevant. This is Quill's own dependency policy
(`docs/dependency-updates.md`).

## What changed

### Vendored crates

Each crate has two commits: "Vendor the unmodified ... registry copy ..." (from
crates.io `0.3.16` or `0.13.0`), followed by "Reapply Quill's patch to ..." (or
"Apply Quill's Windows renderer patch to gpui-pre-d3d11 0.3.16"). Each crate's
`QUILL-CHANGES.md` records its pristine commit SHA and `0.3.16` / `0.13.0`
notes; commit `68d1a822d` ("Fix vendored gpui-pre 0.3.16 and gpui-kit 0.13.0
builds and tests") holds the compile and unit-test adaptations needed across
the vendored copies.

| Crate | Pristine SHA | What changed |
|---|---|---|
| `gpui-pre` (`0.3.16`) | `26a8ff028` | Upstream made `App::open_window` async and `App::open_window_sync` `pub(crate)`; Quill exposes `pub fn App::open_window_sync` for macOS startup (`launch-window-first`). Replaced `AtlasBackend::insert_image` with `is_image: bool` on `AtlasBackend::insert` and added `texture_bytes`, `PlatformAtlas::remove_where`, and `WindowImageAtlasCache` / `reap_dropped_images`. Quill keeps `AtlasState::remove_where` updating glyph sweep sets/removals and moves `painted_images.clear()` out of `Frame::clear_all_but_scene` (see below). Re-adds `insert_span`/`insert_band` over a shared `store_bounds` helper on upstream's 3-tier SIMD `BoundsTree`, preserves `Window::display_id`, and keeps `wheel_glider` across `ListState::reset_with_size_hint`. |
| `gpui-pre-apple` (`0.3.16`) | `884247063` | `metal_atlas.rs` adopts `etagere::AtlasAllocator`, `is_image`, dedicated textures for tiles `> 512 px`, `MetalAtlasFrameGuard` deferred deallocation, and `remove_where`/`texture_bytes`; drops Quill's redundant `insert_image`/`TileClass` while retaining 512² `small_image` (`<= 128 px`) packing and `removals()` / glyph-sweep forwarders (adapting two packed-tile tests to a `160x160` keeper so it shares the 1024² slab with `500x500` tiles). `text_system.rs` retains `postscript_names_by_font_id`, `line_cache_names_by_font_id`, `glyph_cache`/`line_cache`, and LRU `SizedFonts`, and adapts upstream's new unit tests to `../../gpui-pre/test_fonts/GpuiTestColor.ttf` + `Helvetica`/`Times` (crates.io tarballs omit `assets/fonts/lilex`). |
| `gpui-pre-macos` (`0.3.16`) | `ead40256c` | Upstream added Quick Look previews (`quick_look.rs` and `PlatformWindow::{can_preview_files, preview_file}`) and moved `keyboard.rs`/`system_notifications.rs` to `FxHashMap`; Quill keeps `quick_look::add_view_methods` alongside `isEditable`, uses `FxHashMap` with `CategoryKey`, and adds `WindowFrameSource::invalidate_link` before `start_display_link` on occlusion changes. |
| `gpui-pre-linux` (`0.3.16`) | `256dba480` | Three-way apply succeeded cleanly without conflicts (including idle frame parking, Wayland activation token helper, and FreeBSD support). **Not cross-compiled or runtime-tested on this macOS host.** |
| `gpui-pre-d3d11` (`0.3.16`) | `c37cb400e` | New ninth vendored crate holding D3D11 rendering split out from `gpui-pre-windows`. Carries Quill's HDR scRGB swap chain (`hdr_output`, `hdr_surface`), NV12 video surfaces (`yuv_surface`), lens backdrop glass (`backdrop_glass.rs`, `shaders_lens.hlsl`), snapshots, shared shaders (`shader_bytes`), and `DirectXAtlas` (`small_image`, `removals()`, glyph sweeps, unconditional `render_to_image`). `rounded_mask_tests.rs` HLSL paths now read from `third_party/gpui-pre-d3d11/`. **Not cross-compiled or runtime-tested on this macOS host.** |
| `gpui-pre-windows` (`0.3.16`) | `434f54588` | Routes device-loss recovery through `GraphicsSession` (`GPUI_WINDOWS_D3D11` / `#[cfg(feature = "d3d11")]` stubs in `graphics.rs`) while retaining backoff retries, `VsyncGeneration` checks, and `FRAME_GATE.forget`; keeps `layout_bidi_runs`, RTL `PlacedRun` normalization, and U+2028/U+2029 -> U+200B substitution without splitting on top of `direct_write.rs`'s `tab_intervals` / `ShapedGlyphs`, and adapts `rtl_runs_are_laid_out_in_visual_order` to UAX #9 P2/P3 base direction (`"שלום abc"`) and per-run mixed-direction tab stops (`"a\tאב\tb"`). **Not runtime-tested on this macOS host.** |
| `gpui-pre-wgpu` (`0.3.16`) | `fc2ff63ed` | `wgpu_atlas.rs` adopts `AtlasBackend::insert(..., is_image)`, `is_dedicated_size` (`> 512 px`), and `take_dropped_textures` / `schedule_reclaim_poll`, keeping 512² `small_image` packing, direct `queue.write_texture` uploads, and oversized video texture spares; `wgpu_renderer.rs` updates `render_path`, `build_subpixel_pipeline`, and `record_frame` (`queries: None`). **Not runtime-tested on this macOS host.** |
| `gpui-base` (`0.13.0`) | `6efda01a5` | Drops Quill's macOS `ctrl-f`/`ctrl-b`/`ctrl-h`/`ctrl-k` patch in `input/base/state.rs` (upstreamed in gpui-kit #4355), keeping `ctrl-n`/`ctrl-p`/`ctrl-d` and FreeBSD bindings plus `undo_group_interval`. Retains UAX #29 RTL word segmentation with `0.13.0`'s end-of-text fallback, keeps `LineWindow`/bidi wrapping alongside inlay hints, and integrates `ScrollKey` / `paint_scroll_claim` with `WheelGlider`. |
| `gpui-component` (`0.13.0`) | `b02a87c3f` | Drops Quill's keyboard-only focus-ring patch in `button.rs` (upstreamed in #4294 via `is_focus_visible`), custom `last_dialog_id`/`close_dialog_by_id` in `root.rs`/`window_ext.rs` (upstreamed in #4297), and `system_font`/`mono_font` resolve-vs-enumerate patches (upstreamed in #4354), keeping only `installed_font_names` / `prefetch_installed_font_names`. Adopts `PopoverSurface` alongside `.popover_style(window, cx)`, `ItemsHeight`/`MenuSide`/`DatePickerState::dismiss`, `PopupMenu`'s `side`, and keeps `TabBar`'s jump counter, jitter threshold, and external indicator patches. |

### `WindowImageAtlasCache` / `reap_dropped_images` audit

Audited `gpui-pre 0.3.16`'s `WindowImageAtlasCache` and `reap_dropped_images`
(`third_party/gpui-pre/src/window.rs`) against Quill's `Scene::replay` and
`Window::patch_live_views` (`window/live_views.rs`):

- `Window::reuse_paint` replays `painted_images` alongside `Scene::replay`.
- `Window::patch_live_views` preserves `rendered_frame.painted_images` for
  replayed ranges and appends live-view paints to `next_frame.painted_images`.
- Moving `painted_images.clear()` out of `Frame::clear_all_but_scene` into
  `Frame::clear` and `Window::draw`'s `after_patch` branch keeps both
  whole-frame and patched `painted_images` visible to `drop_image` and
  `reap_dropped_images`, so neither drops an image still shown by a replayed
  frame or live animation layer.

### Async `App::open_window` and `0.3.16` / `0.13.0` API migrations

Upstream `0.3.16` makes `App::open_window(&mut AsyncApp, ...)` asynchronous;
only `TestAppContext::open_window` remains synchronous in tests.

- **Startup main window (`src/main.rs`)**: macOS continues opening the first
  window synchronously via `open_main_window_sync` (`App::open_window_sync`)
  so the window is on screen before AppKit finishes launching
  (`launch-window-first.md`). Non-macOS startup and GPU-loss recovery
  (`reopen_main_window`) spawn async `open_main_window_async` tasks (`OpeningMainWindow`
  global), with `Root::new` kept inline in `open_main_window_sync` and
  `open_main_window_async` (`scripts/check-window-root.py`) and
  `scripts/lock-surfaces.txt` updated to `src/main.rs::open_main_window_async`.
- **Single-stage async window holders**:
  - `ChatWindows` (`src/ui/chat_window/`): tracks per-chat lifecycle explicitly
    with `ChatWindowEntry` (`Opening` -> `Open`), attaching the window slot
    inside the builder via `attach_opening_window` before `Root::new` so GPUI
    `0.3.16`'s pre-await `window.draw` / `flush_effects` pass never sees an
    unattached slot, and extracted `Shown` / `ShownDialog` / `ShownDialogs` into
    `src/ui/chat_window/shown_dialogs.rs`.
  - Picture-in-Picture (`src/ui/video_player/controls/pip/`, `src/ui/calls/live_pip.rs`,
    `src/ui/media_viewer/pip.rs`): shares one `PipWindowStage` enum across
    video, call, and viewer PiP openers.
  - Notifications (`src/ui/notify_windows/`): migrates popup opening to
    `PopupWindow` and moves popup lifecycle helpers into `src/ui/notify_windows/popup.rs`.
  - Remaining callers: `src/ui/startup_failure/device_loss.rs`,
    `src/ui/calls/open_window.rs`, `src/ui/group_call_window.rs`,
    `src/ui/screen_chooser_window.rs`, and `src/ui/whats_new.rs`.
- **Other `0.3.16` / `0.13.0` API updates**:
  - `Platform` wrapper in `src/ui/interface_zoom/mod.rs` adds `can_preview_files`
    and `preview_file` forwarding plus `KeybindingKeystroke`.
  - `src/ui/keyboard_home.rs` passes `&App` to `Window::is_action_available_in`
    via `reaches_actions(&App)`.
  - `src/ui/composer_rtl.rs` builds `ShapedRun.glyphs` via `ShapedGlyphs::from_vec`.
  - `src/ui/rounded_mask_tests.rs` updates HLSL shader paths from
    `gpui-pre-windows` to `gpui-pre-d3d11`.
  - `RadioGroup` in `0.13.0` preserves each child `Radio`'s own `ElementId`
    instead of overwriting it with `ix.into()`: updated duplicate `Radio::new(0)`
    loops in `src/ui/invite_link_box/sections.rs` to `.enumerate()`, and updated
    `src/ui/group_edit_box/ui_tests.rs` (`"group-history-visible"`) and
    `src/ui/payments/card_form_tests.rs` (`"payment-method-{0,1,2}"`).
  - `src/ui/image_budget/retired_tests.rs` (`a_sweep_frees_pixels_off_the_ui_thread`)
    sets `main.slice_renders = true` and draws one GPUI frame (`window.render_frame(cx)`)
    without `own` before `sweep(None, cx)` because GPUI `0.3.16`'s `Window::drop_image`
    defers atlas eviction while `rendered_frame.painted_images` still references
    the image.

### Kit `0.13.0` features adopted

- **`DialogId` and `Window::close_dialog_by_id`** (`src/ui/shell.rs`,
  `src/ui/chat_window/shown_dialogs.rs`, `src/ui/agent_dialogs.rs`,
  `src/ui/export_quit.rs`): replaces Quill's vendored dialog ID tracking with
  upstream `DialogId` and `close_dialog_by_id` / `has_active_dialog` (`ShownDialogs::take_kind`
  only clears and closes the matching dialog kind). Covered by
  `shell_dialog_closes_by_id_leaving_stacked_alert_above_open` in `src/ui/export_quit_tests.rs`.
- **`SliderState::set_max`** (`src/ui/media_viewer/playback.rs`,
  `src/ui/player_bar.rs`, `src/ui/stat_chart/{mod.rs, state.rs}`, threading
  `window: &mut Window` via `conversation/` and `app_slice/`): updates slider
  bounds in place without recreating `SliderState` entities when changing
  tracks or expanding chart ranges. Covered by
  `chart_state_sync_preserves_range_slider_entity_and_updates_max`.
- **`ContextMenu::occlude(true)`**: chained after `.context_menu(...)` across all
  35 kit context-menu sites in 32 UI modules (excluding `Textarea::context_menu`
  sites in `spellcheck_ui.rs` and `composer_field_view.rs`), absorbing outside
  clicks when dismissing menus. Covered by
  `occluded_kit_context_menu_absorbs_outside_click` in `src/ui/menu_switch_tests.rs`.
- **`SidebarMenuItem::id`** (`src/ui/settings_window/sidebar.rs`): assigns
  unique `page_id(page)` element IDs to settings sidebar items. Covered by
  `page_ids_are_non_empty_and_unique` and `sidebar_items_use_stable_page_ids`.
- **`InputBaseState::undo_group_interval`** (`src/ui/composer_events.rs`): sets
  `COMPOSER_UNDO_GROUP_INTERVAL` (`1s`) on `new_composer_field`. Covered by
  `composer_field_coalesces_immediate_typing_into_one_undo_step`.
- **`TooltipDefaults::with_move_transition(false)`** (`src/ui/tooltip_timing.rs`):
  replaces separate struct mutation with the `0.13.0` builder method.

### Looked at, not used

- **`AvatarSized` initials scale**: `gpui-kit 0.13.0` (`avatar.rs`) still uses
  `size * 0.5` rather than Quill's typography scale, so Quill keeps
  `initials_circle` in `src/ui/message_text/mod.rs`.
- **macOS Quick Look previews (`Window::preview_file`) and bottom-aligned short
  chats (`MessageScrollerState::with_alignment`)**: left out of this dependency
  bump to keep the scope isolated (follow-up work).

## Taffy 0.16 audit and visual verification

Upgrading Taffy from `0.15.1` to `0.16.1` alters percentage cross-axis sizing:
inside content-sized `h_flex()` containers (`height: auto`), `.h_full()` (`100%`)
no longer resolves against sibling heights and collapses. An audit of `.h_full()`
calls identified `src/ui/chat_appearance_dialog.rs` and `src/ui/peer_color_dialog.rs`
using `.h_full()` on stretch-intended rows/swatches, both updated to
`.self_stretch()`.

Demo captures (`demo-capture` at `1200x800`, light and dark) were inspected via
`read_file` across 10 surfaces (20 PNGs, removed from scratch storage afterwards;
no live TDLib account, network, audio, or multi-platform GPU execution in this
offline harness):

- `ready-chats-composer`: chat list, tabs, bubbles, badges, and composer draft
  aligned with no clipping or collapsed regions in light or dark mode.
- `ready-settings` and settings-triggered Peer Color dialog (`Color preview`):
  sidebar items, account cards, color swatches, and buttons render cleanly with
  no collapsed swatches under `.self_stretch()`.
- `ready-chat-setting-dialog` and `ready-chat-look-wallpaper`: notification
  controls, volume slider, wallpaper swatch strip, preview bubbles, and action
  buttons stretch cleanly with no unwanted initial focus rings.
- `ready-item-menus` and scripted right-click `ContextMenu` over a message bubble
  in `ready-chats-composer`: menu alignment, icons, destructive `Delete` styling,
  and footer timestamp render cleanly in light and dark themes.
- `ready-glass`, `ready-statistics`, and `ready-reply`: frosted glass cards/menus,
  backdrop lens pills, statistics growth chart + range slider handles, and
  vertical reply quote bars in both bubbles and composer bars render intact.

## How verified

Host environment: macOS (`aarch64-apple-darwin`, `x86_64-pc-windows-msvc`, and
`x86_64-unknown-linux-gnu` rustup targets installed; all Windows/Linux vendored
`.rs` files syntax-checked cleanly via `rustfmt --edition 2024 --emit stdout`
after fixing stray delimiter typos in `third_party/gpui-pre-d3d11/src/directx_atlas.rs`
and `third_party/gpui-pre-wgpu/src/wgpu_atlas.rs`, removing the accidental
`is_line_separator` split and adapting `rtl_runs_are_laid_out_in_visual_order`
in `third_party/gpui-pre-windows/src/direct_write.rs`, and fixing `self.0` ->
`self.inner` in `third_party/gpui-pre-windows/src/window.rs`; and
`cargo check --locked -p gpui-pre-windows -p quill-text-conformance --lib --tests`
passed for `x86_64-pc-windows-msvc` as did
`cargo check --locked -p quill-text-conformance --tests` for
`x86_64-unknown-linux-gnu` — checking `gpui-pre-wgpu`. Full cross-target
builds of `quill` from macOS stop on native host-tool build scripts — `llvm-rc`
in `third_party/gpui-pre/build.rs` and `x86_64-linux-gnu-gcc` in `wayland-backend` —
so full Windows/Linux compilation and tests are verified in CI). Run after the final commit:

- `/Users/idan/Developer/Projects/quill-tools/gate.sh`: `GATE OK core=9127 0 ui=4295 0`
  (includes `fmt --check`, `check-lang.py`, `third-party-licenses.sh --check`,
  `check-implicit-state.py`, `check-file-size.sh`, `check-window-scope.py`,
  `check-screen-state.py`, `check-window-root.py`, `check-click-through.py`,
  `--no-default-features` clippy + core tests, and `--features demo-capture`
  clippy + UI tests).
- `cargo deny --locked check licenses advisories`: `advisories ok, licenses ok`.
- All 10 `AGENTS.md` / repo guard scripts: `check-implicit-state.py`,
  `check-stage-enums.py`, `check-request-match.py`, `check-owned-timers.py`,
  `check-refcell-borrows.py`, `check-screen-state.py`, `check-window-scope.py`,
  `check-layout-style.py`, `check-file-size.sh`, and `check-hotspots.sh`.
- `cargo test -p gpui-base --features test-support --lib --locked`: `2000 passed; 0 failed`.
- `cargo test -p gpui-pre-apple --lib --locked -- metal_renderer::tests metal_atlas::tests text_system::tests`:
  `39 passed; 0 failed`.
- All 13 Rust `scripts/test-*.sh` scripts (`blocking-pool`, `device-recovery`,
  `frame-idle`, `gpui-message`, `input-rate`, `notification-extras`, `opus-fft`,
  `refresh-interval`, `sized-fonts`, `timer-queue`, `timer-step`, `window-list`,
  `x11-scale`): all passed (`test-bgra-layout.sh` skipped locally due to missing
  `vendor/ffmpeg/prefix`).
