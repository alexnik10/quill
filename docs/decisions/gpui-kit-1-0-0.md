# gpui-kit 1.0.0

`gpui-kit`, `gpui-base`, and `gpui-component` move from `=0.13.0` to `=1.0.0`,
and GPUI moves from the `gpui-pre` 0.3.16 snapshots to Zed's official
standalone `gpui` 0.3.0 family. The seven `gpui-pre` crates Quill vendored
are replaced by their official counterparts, each vendored under a matching
directory (the old `third_party/gpui-pre*` directories are gone):

| Was (0.3.16) | Now (0.3.0) | Directory |
|---|---|---|
| `gpui-pre` | `gpui` | `third_party/gpui` |
| `gpui-pre-apple` | `gpui_platform_apple` | `third_party/gpui-platform-apple` |
| `gpui-pre-macos` | `gpui_platform_macos` | `third_party/gpui-platform-macos` |
| `gpui-pre-linux` | `gpui_platform_linux` | `third_party/gpui-platform-linux` |
| `gpui-pre-windows` | `gpui_platform_windows` | `third_party/gpui-platform-windows` |
| `gpui-pre-wgpu` | `gpui_renderer_wgpu` | `third_party/gpui-renderer-wgpu` |
| `gpui-pre-d3d11` | `gpui_renderer_d3d11` | `third_party/gpui-renderer-d3d11` |
| (unpatched before) | `gpui_platform_web` | `third_party/gpui-platform-web` |

`gpui_shared_string` replaces `gpui-pre-shared-string` as a direct
dependency. Quill's code names the official library crates
(`gpui_platform_macos::…`, `gpui_platform_windows::…`, `gpui_renderer_wgpu::…`);
there are no `package =` aliases left. `src/pins.rs` records
`GPUI_KIT_VERSION = "1.0.0"`, `.claude/skills/gpui-kit` is refreshed from tag
`v1.0.0` (`gpui-kit-design-guides` had no upstream diff), and
`THIRD_PARTY_LICENSES.md` and `THIRD_PARTY.md` are regenerated for the new
graph (wgpu 30 → 31 comes with `gpui_renderer_wgpu`).

The vendored crate list was taken from the tarballs and the resolved graph,
not assumed: official `gpui` 0.3.0 depends on `gpui_util`, `gpui_scheduler`,
`gpui_sum_tree`, `gpui_refineable`, `gpui_shared_string`, `gpui_http_client`
and `gpui-macros`, which are the same split crates `gpui-pre` 0.3.16 had
under `gpui-pre-*` names. Quill never patched those, and no hunk of the old
patch lands in them, so they come from crates.io. `gpui-kit` 1.0.0 also pulls
the unpatched `gpui_platform` umbrella crate (whose platform crates resolve to
the patched copies) and still `gpui-pre-macros` 0.3.16 for its own macros.

## What tdesktop does

Nothing relevant. This is Quill's own dependency policy
(`docs/dependency-updates.md`).

## What changed

### Vendored crates

Each crate has two commits: "Vendor the unmodified … registry copy of …"
(the crates.io `0.3.0` / `1.0.0` tarball without `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.lock` and `Cargo.toml.orig`; `gpui` also
without `examples/` and its `[[example]]` tables, as before), then
"Reapply Quill's patch to …", made by a three-way merge of the old
pristine-to-HEAD patch onto the new pristine copy. Every hunk of each old
patch was classified against the result (applied verbatim, ported, or
dropped, with `third_party/<crate>/QUILL-CHANGES.md` itself left out of
the counts); each crate's `QUILL-CHANGES.md` carries the new pristine SHA and a
`0.3.0` / `1.0.0` note listing the ported and dropped hunks.

| Crate | Pristine SHA | Hunks (verbatim / ported / dropped) | What changed |
|---|---|---|---|
| `gpui` 0.3.0 | `c35839251` | 360 / 10 / 0 | Upstream's per-window glyph cache (`WindowGlyphCache`) answers `paint_glyph` without the atlas, which would leave on-screen glyphs unmarked for Quill's emoji/text glyph sweep: `begin_emoji_glyph_sweep` empties the cache, and Quill's sweeps mark upstream's `AtlasInvalidationFlag`. `AtlasState` keeps Quill's use marks, glyph counts and `removals` beside the flag. `paint_unordered_line` follows `paint_line` in dropping `cx`; glass re-rasterizes through `rasterize_glyph_with_bounds`. |
| `gpui_platform_apple` 0.3.0 | `4d4b2f5b3` | 119 / 10 / 0 | 0.3.0 ships no `vendor/gpui`; its `build.rs` reads the sibling `../gpui` (Quill's patched `third_party/gpui`). The 4 hunks that mirrored Quill's shader types into `vendor/gpui` are ported by adding `src/scene/{rounded_mask,backdrop_lens,backdrop_frame}.rs` to the sources cbindgen reads. `MetalAtlas` is now a struct (`state`, `glyphs_invalidated`); test fonts read `../../gpui/test_fonts`; the test-only `objc2-core-video` dev-dependency folds into the normal one so the crate's tests run. |
| `gpui_platform_macos` 0.3.0 | `5c4d3dfce` | 80 / 1 / 0 | Renamed dependencies (`gpui_platform_apple`, `gpui_scheduler`); upstream's discard of an unconsumed IME composition on mouse down is kept. |
| `gpui_platform_linux` 0.3.0 | `8ab596d79` | 107 / 1 / 0 | Upstream's Wayland preedit cursor range (`SetMarkedText(text, range)`) merged next to Quill's keymap fallback and recovery. **Not compiled on the macOS host; CI compiles and tests it.** |
| `gpui_platform_windows` 0.3.0 | `9dce58e08` | 153 / 1 / 0 | Quill's vsync loop (panic guard, frame gate, device-loss recovery) on `gpui_scheduler::Instant`; upstream's `GPUI_RESTART_*` names. **Cross-checked for `x86_64-pc-windows-msvc` only.** |
| `gpui_renderer_wgpu` 0.3.0 | `2237fe40d` | 125 / 11 / 0 | wgpu 31: Quill's textures set `texture_binding_view_dimension: None`, and `Queue::submit`'s `Option` becomes an error where Quill needs the `SubmissionIndex` (`record_frame`, `render_frame`, `copy_frame`, `capture_scene`). `WgpuAtlas` is now a struct. |
| `gpui_renderer_d3d11` 0.3.0 | `87aaecfbf` | 114 / 3 / 0 | `DirectXAtlas` is now a struct; Quill's forwarders read `self.state`. **Cross-checked for `x86_64-pc-windows-msvc` only.** |
| `gpui-base` 1.0.0 | `c523ce326` | 264 / 8 / 2 (+9 file removals kept) | Dropped the two `ShapedGlyphs::from_vec` hunks (upstream collects through gpui's `FromIterator<ShapedGlyph>`). Left out upstream's windowed shaping of long monospace lines (#4348; `cell_index.rs`, `long_lines.rs`): `LineWindow` / `row_wrap.rs` cover it. Batched multi-cursor wraps run through `row_wrap.rs` as one edit; span-aware undo replays change by change; bidi selection runs keep the per-character walk. See below for the accessibility position and tab-stop changes. |
| `gpui-component` 1.0.0 | `06ba94012` | 185 / 4 / 0 | Upstream's disabled-row hover fix ported to Quill's `SubmenuAim`; `aria_selected` beside Quill's `aria_has_popup` / `aria_position_in_set`; the segmented tab bar's rem padding from Quill's pixel inset; `WindowStateHost` files the window state again under a window that took over a closed one. |

### Patches made for this bump

- **Window state after a GPU reset** (`gpui-component/src/root.rs`): 1.0 finds
  a window's component state through a `WindowStates` map keyed by window id.
  Quill's device-loss reset reopens the window around the kept root
  (`Window::take_over`), which gives it a new id, so the reopened window
  panicked on its first dialog ("component window state is missing"). The
  host plugin now remembers the id it filed the state under and files it
  again in `RootPlugin::prepare` when the id changed; before that first
  draw, `WindowState::entity` also finds state filed under the window the
  current one replaced (`App::replacing_window_id`). Covered by
  `a_reset_keeps_the_open_chat_the_dialog_and_the_session`.
- **Per-scroll history signal** (`gpui-component/src/message_scroller.rs`):
  1.0's `MessageScrollerState` notifies only when the list starts or stops
  following its tail; the history's saved position, page preload, date pill
  and link tooltip need every scroll. The scroller now also emits
  `MessageScrolled` on each scroll (an event, so nothing redraws), and
  `history_fx` subscribes to it. Covered by
  `a_scroll_that_stays_scrolled_up_still_drives_the_date_and_saved_place`
  and `each_scroll_emits_an_event_but_notifies_only_on_a_flip`.
- **Submenu aim over disabled rows** (`gpui-component/src/menu/popup_menu.rs`):
  the ported disabled-row hover branch waits while the menu aims at an open
  submenu. Covered by `crossing_a_disabled_row_toward_a_submenu_keeps_it_open`.
- **unicode-properties 0.1.5** (`third_party/gpui-platform-web`): the
  wasm-only `gpui_platform_web` pinned `=0.1.3`, which pulled Quill's own
  emoji and category checks back to Unicode 16 tables. It is vendored with
  the pin relaxed, so the graph keeps 0.1.5.
- **AccessKit set positions** (`gpui-base` `radio.rs`, `tabs.rs`,
  `questionnaire/control.rs`): 1.0 converts the 1-based position to AccessKit's
  0-based value in these three places, while Quill's `gpui` patch converts in
  `aria_position_in_set` itself (which gpui-component's lists, menus, carousel
  and stepper rely on). They pass the 1-based value again, so each position is
  converted once; upstream's tests (`standalone_radio_keeps_its_set_size`,
  `tabs_report_positions_and_list_size`, ...) pass unchanged.
- **Tab stop sync** (`gpui-base/src/tabs.rs`): 1.0 refreshes the whole window
  on the next frame when a tab list's Tab stop moves (every tab switch). Quill
  re-renders only the view that draws the tab list, so a folder switch does
  not redraw the chat history, composer and other cached views. The folder
  underline test (`classic_folder_switch_springs_underline_on_animation_layer`)
  lets that one frame pass before it counts the spring's renders.
- **Wheel tests**: upstream's new wheel-chaining tests
  (`the_wheel_at_the_list_end_scrolls_the_page`, the textarea and text view
  ones) step the wheel glide's frames like Quill's other wheel tests; the
  mixed-direction half of `test_rtl_layout_keeps_arrows_logical_in_ltr_runs`
  encodes logical arrow steps, which Quill replaced with visual steps, and is
  left out.

### Breaking changes and behavior changes checked in Quill

- **`Colorize::mix` factor** (#4536): Quill has no `Hsla::mix` caller (its
  `mix` calls are on its own `Rgb` and wallpaper `MixTable` types); the
  vendored `gpui-component` uses upstream's own updated callers.
- **`IconName` is `#[non_exhaustive]`** (#4760): Quill has no exhaustive
  `match` on `IconName`; the build is clean.
- **`Sheet::title` takes `'static`** (#4682): Quill builds no kit `Sheet`.
- **`SidebarMenu::children` appends** (#4525): the settings sidebar calls
  `SidebarMenu::new().children(items)` once, on an empty menu, so append and
  replace are the same.
- **Scroll to the focused control** (#4759): kit scroll areas reveal a control
  focused by Tab, arrows, Home/End or Page keys. Quill's keyboard focus tests
  pass; the reveal only runs after a navigation key.
- **Single-line paste turns line breaks into spaces** (#4721): applies to
  Quill's single-line inputs (search, names); the composer is a textarea and
  keeps line breaks.
- **Read-only or disabled inputs clear their undo history** (#4480): Quill
  never toggles read-only, but it disables three inputs while busy: the
  password field while it is checked (`fragment_password.rs:110`), the
  passcode auto-lock hours while saving
  (`passcode/build_passcode_dialog.rs:255`) and the invite link's Stars
  price while the form locks it (`invite_link_box/sections.rs:130`). Each
  loses its undo history when disabled; all are short values typed just
  before, so this is accepted rather than patched.
- **Inline images on the baseline** (#4427): only `TextView` (What's New)
  shows inline images; it renders through the demo capture unchanged.
- **`InputBase::semantic_owner`** (#4432): Quill does not set it.

### Looked at, not used

- **`gpui_kit::driver`** (`driver` feature): Quill keeps its
  `--screenshot-demo` capture for visual checks and does not enable it.
- **Windowed long monospace lines** (#4348): see `gpui-base` above.

## How verified

Host: macOS (`aarch64-apple-darwin`; `x86_64-pc-windows-msvc` and
`x86_64-unknown-linux-gnu` targets installed). Cross-target checks of the
Linux platform crate and the full Windows build stop on native build scripts
(`wayland-backend`, `freetype-sys` and `ring` need a Linux or Windows C
toolchain), so those builds and tests run in CI.

Run after the final change:

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --no-default-features --all-targets --locked -- -D warnings`:
  clean. `cargo clippy --features demo-capture --all-targets --locked -p quill
  -p quill-calls-sys -p quill-webview-protocol -- -D warnings` on macOS reports
  only the two dead-code errors `main` already has there
  (`MainWindowState::Parked`, `main_window_parked`, used on Linux and Windows);
  the Linux CI job runs it for real.
- `cargo check --workspace --all-targets --features demo-capture`: clean.
- `cargo test --features demo-capture --locked --bin quill`: 4377 passed,
  0 failed, 3 ignored.
- `cargo test --no-default-features --locked`: 9070 passed in the core suite,
  every other target green.
- `cargo test -p gpui-base --features test-support --lib --locked`: 2217
  passed, 0 failed.
- `QUILL_REQUIRE_METALLIB=1 cargo test -p gpui_platform_apple --lib --locked`:
  58 passed (the metallib builds from the header made of Quill's `gpui`
  types), and `QUILL_REQUIRE_METALLIB=1 cargo build --features demo-capture
  --bin quill` builds the metallib for the app.
- `cargo test -p quill-text-conformance --locked`: green.
- Cross-target `cargo check` for `x86_64-pc-windows-msvc` of
  `gpui_platform_windows` (lib and tests) and `gpui_renderer_d3d11` (lib and
  tests), and for `x86_64-unknown-linux-gnu` of `gpui_renderer_wgpu` and
  `quill-text-conformance` (lib): clean.
- All guard scripts: `check-implicit-state.py`, `check-stage-enums.py`,
  `check-request-match.py`, `check-owned-timers.py`,
  `check-refcell-borrows.py`, `check-screen-state.py`,
  `check-window-scope.py`, `check-layout-style.py`, `check-click-through.py`,
  `check-window-root.py`, `check-dialog-answers.py`,
  `check-drained-notes.py`, `check-submit-settle.py`, `check-lang.py`,
  `check-file-size.sh`, `check-app-name.sh`, `check-hotspots.sh`: pass.
- `scripts/third-party-licenses.sh` regenerated `THIRD_PARTY_LICENSES.md`;
  `cargo deny --locked check licenses advisories`: `advisories ok, licenses ok`.
- `scripts/test-*.sh`: all 13 Rust ones pass (`test-frame-idle.sh`,
  `test-device-recovery.sh`, `test-sized-fonts.sh`, ... on their new
  `third_party/gpui-*` paths); `test-bgra-layout.sh` needs the local FFmpeg
  build (`vendor/ffmpeg/prefix`), as before.
- `python3 -m unittest discover -s scripts -p 'test_deps_watch.py'`: 16 passed
  (`vendored_versions` now names a vendored crate by its package name, so
  `third_party/gpui-platform-macos` is looked up as `gpui_platform_macos`).

Visual check (demo capture through the Metal renderer, `1200x800`, light and
dark, 16 PNGs read back and deleted afterwards): `ready-chats-composer`,
`ready-settings`, `ready-chat-setting-dialog` (slider, switches),
`ready-chat-look-wallpaper` (swatches, preview bubbles), `ready-item-menus`,
`ready-glass` (backdrop lens, frosted cards, inked labels, rounded masks),
`ready-statistics` (chart and range slider) and `ready-reply`. Text, bubbles,
menus, dialogs and the glass layers render as on `main`. No live TDLib
account, network, sound, or Linux/Windows GPU in this harness; CI runs the
Linux (Xvfb + lavapipe launch smoke) and Windows jobs.
