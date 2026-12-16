# Changes made by the Quill project

This directory is gpui_platform_apple 0.3.0 from crates.io (Apache-2.0,
`LICENSE-APACHE`), GPUI's Metal renderer and, since 0.3.9, its CoreText text system, used through `[patch.crates-io]` in Quill's
`Cargo.toml`. The commit `4d4b2f5b3c32cd7251aadc3e3ce9a68aa410ca5b`
("Vendor the unmodified gpui_platform_apple 0.3.0 registry copy of gpui_platform_apple") added the
unmodified registry copy (without the registry's `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.toml.orig` and `Cargo.lock`), so
`git diff 4d4b2f5b3c32cd7251aadc3e3ce9a68aa410ca5b -- third_party/gpui-platform-apple`
shows every change. Changed code is marked `QUILL`. (The patch was first made on 0.3.8, vendored in
`088b96c3`, and carried to 0.3.9 in `docs/decisions/gpui-kit-0-7-3.md`, to 0.3.10 in `docs/decisions/gpui-kit-0-8-1.md`, to 0.3.11 in `docs/decisions/gpui-kit-0-9-0.md`, to 0.3.12 in `docs/decisions/gpui-pre-0-3-12.md`, to 0.3.14 in `docs/decisions/gpui-kit-0-11-0.md`, to 0.3.15 in
`docs/decisions/gpui-kit-0-12-0.md`, to 0.3.16 in `docs/decisions/gpui-kit-0-13-0.md`, and to the official `gpui_platform_apple` 0.3.0, which replaces `gpui-pre-apple`, in `docs/decisions/gpui-kit-1-0-0.md`.)

0.3.0 note (`docs/decisions/gpui-kit-1-0-0.md`): official
`gpui_platform_apple` 0.3.0 replaces `gpui-pre-apple` 0.3.16 (library
`gpui_platform_apple`, root `src/gpui_platform_apple.rs`). 129 hunks: 119
applied verbatim, 10 ported; none dropped.

- Ported: the `vendor/gpui/src/scene.rs` (3 hunks) and
  `vendor/gpui/src/window.rs` (1 hunk) mirrors of Quill's shader-facing
  types (`SpriteFlags`, `BackdropLens`, `LensInkInstance`, `RoundedMask` in
  `ContentMask`). 0.3.0 ships no `vendor/gpui`: `build.rs` reads the sibling
  `../gpui` (the `sibling.join("src/gpui.rs").is_file()` check in
  `gpui_dir()`), which in Quill is the patched `third_party/gpui`. Those
  types live in their own modules there, so `build.rs` adds
  `src/scene/rounded_mask.rs`, `src/scene/backdrop_lens.rs` and
  `src/scene/backdrop_frame.rs` to the sources cbindgen reads, and the
  shader header is built from the real definitions instead of copies kept
  in step by hand. Quill's other `build.rs` changes (glass and rounded-mask
  types in the header, `lens.rs` as a source, the metallib tried whatever
  `runtime_shaders` says) are kept; the upstream `vendor/gpui` header line
  is gone.
- `Cargo.toml`: upstream's macOS dev-dependency on `objc2-core-video` only
  added features for a test; `CVBase` joins the normal dependency's
  features instead, because Cargo refuses to test a crate outside the
  workspace that has dev-dependencies (`cargo test -p gpui_platform_apple`
  in the `macos-metal` job).
- `src/metal_atlas.rs`: upstream made `MetalAtlas` a struct with `state` and
  `glyphs_invalidated`; Quill's `removals()` and glyph sweep forwarders read
  `self.state`, and its 512² `small_image` packing is unchanged.
- `src/text_system.rs`: Quill's test font paths now read
  `../../gpui/test_fonts`; the `Lilex` lines upstream's tests read from Zed's
  tree stay removed.
- `src/metal_renderer.rs`, `src/metal_renderer/lens.rs`: crate and path
  names only (`gpui-pre` → `gpui`).

0.3.16 note: upstream `metal_atlas.rs` adopted `etagere::AtlasAllocator`,
`is_image: bool` on `AtlasBackend::insert`, dedicated textures for tiles
over 512 px, deferred tile deallocation guarded by `MetalAtlasFrameGuard`
in `metal_renderer.rs`, and `remove_where`/`texture_bytes`; Quill drops its
redundant `insert_image`/`TileClass` and retains 512² `small_image` (<= 128 px)
packing plus `removals()` and the glyph sweep forwarders (adapting upstream's
two in-flight packed-tile tests to a 160x160 keeper so it shares the 1024²
slab with 500x500 tiles). In `text_system.rs`,
upstream switched maps to `FxHashMap`, added `has_color_glyphs` and
`tab_paragraph_styles`, and wrapped glyph storage in `ShapedGlyphs`; Quill
retains `postscript_names_by_font_id` (populated alongside `has_color_glyphs`
in `load_family` and `id_for_native_font`), `line_cache_names_by_font_id`,
`glyph_cache`/`line_cache`, and LRU `SizedFonts` (with `len`/`snapshot`
helpers for upstream's new tests), plus adapting upstream's new `text_system`
tests to `gpui-pre/test_fonts` and system `Helvetica`/`Times` because
crates.io tarballs omit Zed's `assets/fonts/lilex`.

0.3.15 note: upstream replaced its `CAMetalDisplayLink` frame source with
the view's `CADisplayLink` and draws a frame right after input
(`draw_after_input`). Quill took the switch afterwards
(`docs/decisions/view-display-link.md`): `display_link.rs` is upstream's
0.3.15 file plus `DisplayLink::target_timestamp`, and `metal_renderer.rs`
takes every frame's drawable from the layer, as upstream's does. `build.rs`
carries upstream's new header line next to Quill's.

0.3.14 note: upstream draws opaque quads first in a depth pre-pass. A frame
with glass skips it (a lens batch ends the render pass, memoryless depth goes
with it, and opaque quads drawn ahead would show in the backdrop the lens
copies), and the quad shader culls opaque rectangles only when the pre-pass
ran. The lens and downsample shaders build their quads from `vertex_id` like
upstream's, so the unit-vertex buffer is gone, and the lens buffers start
after the frame globals. The 8-bit/EDR pipeline swap covers path tiles, opaque
quads and native views. `shaders.metal` lost two closing braces in the merge
(after `native_view_fragment` and `is_shaped`), restored.

The Quill project changed it in 2026 to show HDR photos in the media viewer
(`docs/decisions/hdr-viewer-macos.md`):

- `src/shaders.metal`: `hdr_surface_fragment` draws a `64RGBAHalf` surface
  (linear extended sRGB, premultiplied). It tone-maps to the display's
  headroom and encodes with the extended sRGB curve. On an 8-bit drawable
  the headroom is 1, so the result is clamped standard range.
- `src/metal_renderer.rs`:
  - `draw_surfaces` picks the pipeline from the surface's pixel format.
    Upstream asserted the bi-planar video format, which crashed on any
    other buffer. The YUV path now also skips a surface whose textures
    can't be made (CoreVideo returns an error, a null texture, or no Metal
    texture), instead of 0.3.9's `assert_eq!`/`expect`. 0.3.9 moved the
    renderer from the `core-video` crate to `objc2-core-video`; the HDR
    path uses the same `CVMetalTextureCache::create_texture_from_image`.
  - The headroom comes from the buffer's `QuillHdrHeadroom` attachment
    (`CVBuffer::attachment`, a CFNumber read as `f32`).
  - The pipelines that draw into the drawable follow its pixel format
    (`match_drawable_format`), so a layer switched to `RGBA16Float` for EDR
    draws correctly. The `BGRA8Unorm` set is kept for the way back. Path
    rasterization keeps its 8-bit intermediate.
  - `render_to_image` draws offscreen to BGRA8, so screenshot captures of an
    HDR still work and no drawable readback is needed.

The Quill project also changed it in 2026 to remove a panic a user can hit
(step 7 of `docs/decisions/no-crash-audit.md`; first made in gpui-pre-macos,
whose text system 0.3.9 moved here):

- `src/text_system.rs`: `layout_line` skips a CoreText glyph run without
  attributes or a font, and a glyph whose string index is negative, instead
  of unwrapping; the font is read with `CFDictionary::find`, since `get`
  panics on a missing key. See `docs/decisions/gpui-fork-panics.md`.

The Quill project also changed it in 2026 to give back idle window memory
(`docs/decisions/idle-drawables.md`):

- `src/metal_renderer.rs`: `MetalRenderer::release_idle_drawables` sets the
  layer's drawable size to 1×1 and back, which empties the drawable pool
  (up to three window-sized surfaces). The surface on screen stays as the
  layer's contents until the next present.
- `src/metal_renderer.rs`: `draw` notes when each drawable (by its
  IOSurface) was handed out, and `trim_spare_drawables` runs the same release
  when the pool holds three and one has gone unused for 3 s while others
  were handed out in the last second: the spare a burst (the first frames,
  a scroll) left in the pool while a slow animation keeps the window
  drawing. A resize or a release forgets the drawables it knew.

The Quill project also changed it in 2026 to give back memory after
browsing (`docs/decisions/sweep-r3-browse-memory.md`):

- `src/metal_atlas.rs`: implements `AtlasBackend::insert_image` (see
  gpui-pre's `QUILL-CHANGES.md`). Each `MetalAtlasTexture` records whether
  it holds images, and `allocate` only places a tile in a texture holding
  the same kind, so an image texture is freed once its images leave.
  Test: `test_glyphs_never_keep_an_image_texture_alive`.

The Quill project also changed it in 2026 for Agent access's screenshots
(`docs/decisions/agent-access.md`, phase 5 step 3):

- `src/metal_renderer.rs`: `render_scene_to_image` and the texture readback
  helpers are built in every configuration (they were test-only), the path
  intermediate textures are resized only when the size changed, and
  `MetalRenderer::capture_scene` renders a scene offscreen at the layer's
  drawable size and reads it back. Nothing is presented and no drawable is
  taken from the layer.

The Quill project also changed it in 2026 so color emoji glyphs can be swept
(`docs/decisions/idle-wallpaper-and-emoji-trim.md`):

- `src/metal_atlas.rs`: `MetalAtlas` forwards `PlatformAtlas::next_use_mark`,
  `emoji_glyph_count` and `remove_emoji_glyphs_unused_since` to its
  `AtlasState` (see gpui-pre's `QUILL-CHANGES.md`).

The Quill project also changed it in 2026 so small pictures don't keep big
textures (`docs/decisions/images-left-behind.md`):

- `src/metal_atlas.rs`: separates image tiles from glyphs/SVGs via
  upstream's `is_image: bool`, and separates small images (<= 128 px) into
  512² textures while 129..=512 px images use 1024² and > 512 px use exact
  dedicated textures. Test: `test_small_pictures_get_small_textures`; the
  tile-reuse test's keeper tile is 200² so it shares the 1024² image texture.

The Quill project also changed it in 2026 so a failed Metal setup costs one
window, not the app:

- `src/metal_renderer.rs`: `MetalRenderer::new`, `from_layer` and
  `new_headless` return `Result`. Building the library, locating a shader
  function, creating a pipeline and creating the CoreVideo texture cache report
  errors where 0.3.10 used `expect` and `assert_eq!`, and a device-less Mac gets
  an error where 0.3.10 called `process::exit`. `with_shaders` retries a failed
  setup once, since `MTLCompilerService` can fail under load. A failed build
  of the pipelines for an EDR drawable is remembered in `failed_format`, keeps
  the stashed set, and takes the layer back to 8-bit with
  `leave_extended_range`, so the window goes on drawing and never rebuilds per
  frame. `MetalHeadlessRenderer::new` keeps its `expect`, because the registry
  crate gpui-pre-platform calls it without a `Result`. It is test support only.
  Tests: `shaders_that_do_not_compile_are_an_error`,
  `a_library_without_our_functions_is_an_error`,
  `one_failed_library_build_is_retried`,
  `a_failed_edr_switch_leaves_edr_and_still_draws`,
  `a_format_that_failed_is_not_built_again`,
  `a_failed_switch_keeps_the_stashed_pipelines`.
- `src/metal_renderer.rs`: `new_renderer` drops its `_native_window` and
  `_native_view` parameters and its `unsafe`. `MacWindow::open` now builds the
  renderer before those objects exist, so a re-vendor whose `new_renderer` uses
  them must fail to compile here instead of dereferencing null at window open.
- `Cargo.toml`, `src/thermal.rs`, `src/metal_renderer.rs`: so CI can run
  `cargo test -p gpui-pre-apple` on its own, `runtime_shaders` is a default
  feature (Quill always builds with it, through gpui-kit), and the thermal test
  and `MetalHeadlessRenderer` no longer need `cfg(test)` to mean
  `gpui/test-support`, which the command line can't turn on for a crate outside
  the workspace.

The Quill project also changed it in 2026 so a new user's first launch doesn't
compile the shaders on the main thread:

- `build.rs`: gpui-kit forces `runtime_shaders` on, which turned the metallib
  off. The script now tries `xcrun metal` whatever the feature says and sets
  `cfg(quill_metallib)` on success. A machine without the Metal toolchain
  carries on with the source, unless `QUILL_REQUIRE_METALLIB` is set, as it is
  in `.github/workflows/package-macos.yml` and in `ci.yml`'s `macos-metal` job.
- `src/metal_renderer.rs`: `built_in_library` loads the metallib under that cfg
  and falls back to compiling the source if it doesn't load. Test:
  `the_precompiled_shaders_build_every_pipeline`, which needs the toolchain.
  Redo this at each GPUI re-vendor. The metallib's minimum version stays the
  crate's `10.15.7`.

The Quill project also changed it in 2026 to stop rebuilding CoreText's font
caches for every line:

- `src/text_system.rs`: `layout_line` shapes with one kept CTFont per font and
  size, where upstream built a new one per run. A new CTFont starts with empty
  shaping and fallback caches, which cost about a third of the CPU cycles of
  scrolling the emoji panel.
- `src/sized_fonts.rs`: the map, std-only and bounded, tested by
  `scripts/test-sized-fonts.sh`. `test_kept_fonts_shape_like_new_ones` in
  `text_system.rs` compares a kept font's shaping with a new font's.

The Quill project also changed it in 2026 so `prevent_app_nap` keeps timers on
time:

- `src/dispatcher.rs`: `prevent_app_nap` adds `NSActivityLatencyCritical`. In a
  hidden app `NSActivityUserInitiatedAllowingIdleSystemSleep` alone leaves
  timers 60 ms late (100 passes with a 10 ms gap: 6.2 s, against 19 s with no
  activity). With the flag they take 1.1 s, as in a visible app. Quill holds
  the activity only while a poll loop has work waiting.


  `scripts/test-sized-fonts.sh`. At the limit it drops the font unused longest,
  so the fonts every line needs survive. `test_kept_fonts_shape_like_new_ones`
  and `test_adjacent_runs_shape_alike_past_the_font_limit` in `text_system.rs`
  compare a kept font's shaping with a new font's, and CI runs them on macOS.

The Quill project also changed it in 2026 so text glyphs can be swept: the atlas
forwards `text_glyph_count` and `remove_text_glyphs_unused_since` to its
`AtlasState` (see gpui-pre's `QUILL-CHANGES.md`).

0.3.11 note (`docs/decisions/gpui-kit-0-9-0.md`): upstream moved this crate from
`metal` to `objc2-metal` and now returns `Result` from setup and pipeline
building, so Quill's error handling for those is upstream's. What stays Quill's
is ported to objc2: the HDR pipelines, `match_drawable_format`, the drawable
trimming, `capture_scene`, `built_in_library` and the one setup retry. Upstream
also made `render_to_image` render offscreen, so the float texture readback is
gone: a capture is always `BGRA8Unorm`. `src/thermal.rs` became upstream's
`process_info.rs`, whose test keeps its plain `cfg(test)`.

The Quill project also changed it in 2026 so a launch's first frame does not
rasterize its text again (`docs/decisions/launch-time-macos-appkit.md`):
`src/glyph_cache.rs` holds the glyph bitmaps the last launch drew, keyed by
the font's PostScript name and the render parameters. The app calls `load`
before the first window draws and `save` once its first full frame is up.
`AppleTextSystemState::rasterize_glyph` takes a bitmap from there when its
size matches the glyph's raster bounds, and records every bitmap it draws
until `save`. Without a `load` call nothing changes.

It also keeps the glyphs' raster bounds there, so `raster_bounds` does not
ask Core Text for a glyph the last launch measured, and `src/line_cache.rs`
keeps the line layouts the first frame shaped
(`docs/decisions/launch-first-frame-text.md`). `layout_line` takes a layout
from there when the line has the same text, font size and font runs, and every
font it draws with opens under its PostScript name (`line_cache_font`: a
fallback font not loaded yet is opened by name, a system one from the
fallback list of a font the line asks for). A run's font is named by its
PostScript name, OpenType features and fallbacks
(`line_cache_names_by_font_id`, filled by `load_family`). Layouts are
recorded from the start until `save`, which hands them to the app as bytes:
they hold the lines' text, so the app decides where they may be kept.

## Display link teardown outside its update (issue #1389)

Retired with the `CAMetalDisplayLink` (`docs/decisions/view-display-link.md`).
A window's `CADisplayLink` is made once and only paused between bursts, so no
link is invalidated inside its own callback any more; it is invalidated when
its window closes. `src/display_link.rs` adds `DisplayLink::target_timestamp`
for Quill's video clock.

## Right-to-left lines (RTL sweep)

Changed by the Quill project in 2026 (`docs/decisions/rtl-sweep.md`):
`src/text_system.rs` moves the glyphs of a line CoreText laid out left of x = 0
(the trailing whitespace of a right-to-left line) back inside the line, so it
sits at the line's left end as on the other backends. `StringIndexConverter`
steps back to an earlier glyph (`seek_to_utf16_ix`) instead of restarting at
the line start for every right-to-left glyph.

## Backdrop glass (stage 1)

Changed by the Quill project in 2026 (`docs/decisions/backdrop-glass.md`):

- `src/metal_renderer/lens.rs` (new): the `PrimitiveBatch::Lenses` arm ends
  the render pass, blits each lens's footprint into a pooled, mip-mapped
  atlas (16 px gutters, shelf-packed, sized up in steps of 256 and kept
  between frames), fills four more levels with dual-Kawase passes whose taps
  stay inside each slot, reopens the pass with `Load` and draws the lenses.
  The pipelines (one set per pixel format) are built on the first frame that
  has glass. When the drawable can't be read, the pipelines failed or the
  atlas can't hold the batch, the lenses draw as their fallback quads.
  `DrawableReads` keeps the layer's drawables readable
  (`framebufferOnly = false`) while frames have glass and for 120 frames
  after, and a display-link drawable handed out as framebuffer-only is
  swapped for `nextDrawable()`.
- `src/metal_renderer.rs`: wires the above in; `release_idle_drawables` frees
  the atlas and returns the layer to framebuffer-only; `draw_quads` takes its
  instance binding so the fallback quads (`lens_fallbacks`) reuse it.
- `src/shaders.metal`: `lens_vertex`/`lens_fragment`, a port of the CPU optics
  in quill-tools/gpui-liquid-glass (itself a port of bilalgursen/liquid-glass,
  MIT): bevel height field, edge or radial bend, colour split,
  magnification, mip-chain frost, inner shading, rim light, caustic, drop
  shadow and border; and `lens_downsample_vertex`/`lens_downsample_fragment`.
- `build.rs` and `vendor/gpui/src/scene.rs`: the shader header exports
  `BackdropLens` and the lens slot and index types.
- Stage 3: `src/metal_renderer/lens.rs` packs with gpui-pre's shared
  `LensPacking::pack` (and `LENS_ATLAS_LEVELS`) instead of its own copy.
- Stage 5 (all five extras): `src/metal_renderer/lens.rs` and
  `src/metal_renderer.rs` make gpui-pre's frame plan before the first batch;
  a lens batch copies and blurs only its fresh slots, and a batch of reused
  slots only draws. Re-rendered backdrops (`LensDetail::Rendered`) draw into
  pooled canvases on their own command buffers, committed before the
  frame's, and are blitted into their slots; the idle release frees the
  canvases with the atlas. `src/shaders.metal`: the gooey signed distance
  (the source kit's `melt`, a neck whose softness peaks at its middle),
  frost that changes towards the rim, a dense slot read at the matching mip
  level, a magnifier that reads finer where it enlarges, and inks: the
  monochrome sprite shader samples the lens atlas under each glyph's centre
  and picks `on_light` or `on_dark` there, in the frame being drawn.
  `src/metal_atlas.rs`: `MetalAtlas::removals`. `build.rs` and
  `vendor/gpui/src/scene.rs`: the new fields and `LensInkInstance` for the
  shader header.
- Glass cost (2026-11-27): `src/shaders.metal`'s `lens_fragment` skips work
  whose result cannot show, as the WGSL and HLSL ports do: the shadow's two
  distance fields deeper than 4 units inside the rim (where `outside` is 0,
  so the shadow is 0 either way), and the three sharp bent taps when the
  frost is mixed in whole (`blur_mix == 1`, every slab), where
  `mix(bent, frost, 1)` gives the frost to its rounding. Same pixels
  (`docs/decisions/backdrop-glass.md`, "Glass cost on Windows and Linux").

## GPU time probe for glass budgets

Changed by the Quill project in 2026 (`docs/decisions/glass-effects.md`).
`src/metal_renderer.rs`: with `QUILL_GPU_PROBE=1` in the environment (read
once), each frame's completion handler prints the command buffer's GPU time
and the frame's lens count to stderr as `GLASSGPU main <ms> <lenses>`.
Without it nothing is read or printed.

## Rounded content masks

Changed by the Quill project in 2026
(`docs/decisions/rounded-content-masks.md`). `vendor/gpui/src/window.rs`:
`ContentMask` gains `rounded: RoundedMask` and `build.rs` exports
`RoundedMask` to the shader header, so every instance grows by 32 bytes.
`src/shaders.metal`: `rounded_mask_coverage` and `has_rounded_mask`; every
fragment function multiplies its coverage by the mask's; a quad, underline,
polychrome sprite or path tile with a rounded mask leaves its fast return
and the opaque pre-pass; monochrome sprites pass their instance index and
surfaces their mask's shape to the fragment; `QUILL-LAYOUT` lines state each
struct's size and mask offset. `src/metal_renderer.rs`: `ContentMask::rect`
and a headless pixel test of the coverage.
`src/shaders.metal`: the monochrome sprite vertex passes a flat `rounded`
flag, and the fragment reads the instance's mask only when it is set.

## Drawing a scene into a texture

Changed by the Quill project in 2026. `src/metal_renderer/scene_target.rs`
(new): `new_scene_target` allocates a texture a scene can be drawn into and
sampled from, and `MetalRenderer::draw_scene_into` encodes a whole scene
into it on a command buffer of its own. `src/metal_renderer/lens.rs`: the
sharp magnifier's canvases are allocated and drawn through them (no change
in output).

## Snapshots

Changed by the Quill project in 2026 (docs/decisions/snapshot-transitions.md).
`src/metal_renderer/snapshots.rs` (new): a texture per live snapshot (gpui's
`SnapshotPool`), drawn
from `Scene::snapshot_scenes` ahead of the frame and freed with
`Scene::snapshot_releases`; snapshot quads draw through the polychrome
pipeline with the snapshot's texture bound. `src/metal_renderer.rs`: the
pool, the batch arm, and `draw_primitives_to_texture` takes its clear
colour. `src/metal_renderer/scene_target.rs`: `draw_scene_into` takes a
clear colour and adds the video textures it reads to the caller's list,
which keeps them until its command buffer completes. Snapshot scenes are
drawn at the top of `MetalRenderer::draw`, before a frame can be skipped,
and first in the headless entry points. `src/shaders.metal`: bit 2 of the
polychrome flags divides the sample by its alpha.
`vendor/gpui/src/scene.rs` mirrors `SpriteFlags` and the `flags` field for
the generated shader header.

## Glass under a display link

Changed by the Quill project in 2026 (docs/decisions/glass-display-link.md):
`release_idle_drawables` no longer makes the layer framebuffer-only again.
The rules for a `CAMetalDisplayLink`'s own drawables (`drawables.rs`,
`owes_present`) went with that link (`docs/decisions/view-display-link.md`):
every frame asks the layer, so glass swaps a framebuffer-only drawable for
the layer's next one, and a drawable in the wrong format likewise.

## Idle Metal memory hygiene and startup glyph cache interning

Changed by the Quill project in 2026:

- `src/metal_renderer.rs`: `INITIAL_INSTANCE_BUFFER_SIZE` drops from 2 MiB
  to 512 KiB; `InstanceBufferPool::trim_idle` resets the buffer size and drops
  pooled buffers. `MetalRenderer::release_idle_drawables` clears
  `depth_texture`, trims `instance_buffer_pool`, and flushes
  `core_video_texture_cache`. `MetalRenderer::render_frame` calls
  `self.lens.release()` when `scene.lenses.is_empty()` so lens surfaces do
  not remain allocated after leaving glass views.
- `src/metal_atlas.rs`: `MetalAtlasTextures::push_texture` uses 512x512
  slabs for polychrome non-image glyphs (`!is_image && Polychrome`) instead
  of 1024x1024; `test_small_pictures_get_small_textures` asserts 512x512 for
  color emoji glyphs.
- `src/glyph_cache.rs`: `Key.font` uses interned `Arc<str>` strings instead
  of per-glyph heap `String`s, cleared when `save()` completes.
