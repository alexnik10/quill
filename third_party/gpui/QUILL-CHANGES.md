# Changes made by the Quill project

This directory is gpui 0.3.0 from crates.io (Apache-2.0,
`LICENSE-APACHE`), GPUI's core, used through `[patch.crates-io]` in Quill's
`Cargo.toml`. The commit `c35839251a902cc8ec9430b3a3d5dbe91eadac65`
("Vendor the unmodified gpui 0.3.0 registry copy of gpui") added the
unmodified registry copy (without the registry's `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.toml.orig` and `Cargo.lock`, and without `examples/` and its `[[example]]` tables), so
`git diff c35839251a902cc8ec9430b3a3d5dbe91eadac65 -- third_party/gpui`
shows every change. (The patch was first made on 0.3.8, vendored in `f55b3086`,
and carried to 0.3.9 in `docs/decisions/gpui-kit-0-7-3.md`, to 0.3.10 in `docs/decisions/gpui-kit-0-8-1.md`, to 0.3.11 in `docs/decisions/gpui-kit-0-9-0.md`, to 0.3.12 in `docs/decisions/gpui-pre-0-3-12.md`, to 0.3.14 in `docs/decisions/gpui-kit-0-11-0.md`, to 0.3.15 in
`docs/decisions/gpui-kit-0-12-0.md`, to 0.3.16 in `docs/decisions/gpui-kit-0-13-0.md`, and to the official `gpui` 0.3.0, which replaces `gpui-pre`, in `docs/decisions/gpui-kit-1-0-0.md`.)

Window control hit test at the asked point (#1743): `WM_NCHITTEST` was answered
from the last mouse position, so a touch or pen tap with no mouse move before
it could be taken for a title bar press. `PlatformWindow::window_control_hit_point`
gives the message's point, and `Window::window_control_area_at` decides for it.
Not tried on a touch screen.

0.3.0 note (`docs/decisions/gpui-kit-1-0-0.md`): Zed published GPUI as the
official standalone `gpui` 0.3.0, which replaces the `gpui-pre` 0.3.16
snapshot (same `gpui` library name; the split crates are now `gpui_util`,
`gpui_scheduler`, `gpui_sum_tree`, `gpui_refineable`, `gpui_shared_string`,
`gpui_http_client` and `gpui-macros`, none of which Quill patches). The
pristine commit leaves out `examples/` and its `[[example]]` tables, as
before. All 370 code hunks of the 0.3.16 patch were carried: 360 applied
verbatim and 10 were ported by hand; none was dropped.

- `src/platform.rs`: upstream added `AtlasInvalidationFlag`,
  `AtlasState::glyphs_invalidated_flag` and
  `PlatformAtlas::take_glyphs_invalidated` (a glyph tile removed or the
  atlas cleared), and made `HeadlessAtlas` a struct with `state` and
  `glyphs_invalidated` fields. Quill's `AtlasState` keeps its
  `(AtlasTile, use_mark)` entries, `emoji_glyphs` / `text_glyphs` counts and
  `removals` beside upstream's flag; `remove_where` marks the flag for a
  removed glyph and Quill's `remove_glyphs_unused_since` sweep marks it
  whenever it frees a tile. `HeadlessAtlas`'s Quill forwarders read
  `self.state`.
- `src/window.rs`: upstream added a per-window glyph cache
  (`WindowGlyphCache`, consulted before the atlas in `paint_glyph` /
  `paint_emoji`), cleared when `take_glyphs_invalidated` reports a change.
  A cache hit never reaches `AtlasState::get_or_insert_with`, so an
  on-screen glyph would keep its old use mark and Quill's emoji/text glyph
  sweep would free it. `Window::begin_emoji_glyph_sweep` now empties the
  glyph cache, so the full redraw it asks for marks every painted glyph.
  `KeptWindow` sits next to `WindowGlyphCache`; the `Modified for gpui-pre`
  header line is gone with upstream's.
- `src/text_system/line.rs`: upstream's `paint_line` no longer takes `cx`;
  Quill's `paint_unordered_line` (right-to-left glyph order) drops it too and
  reads `window.text_system()`.
- `src/window/backdrop_glass.rs`: `WindowTextSystem::rasterize_glyph` is gone;
  re-rasterized glass glyphs call `rasterize_glyph_with_bounds` with the
  raster bounds they already have.
- `src/app.rs`: `App::replacing_window_id` names the window that took over
  a closed one, for state filed under the closed window's id
  (gpui-component's `WindowStates`).
- Moved, not changed: `InputRateTracker` stays in `src/input_rate.rs`,
  `Window::display_id` stays upstream's, the hoisted `now` in the frame
  pacer, `bounds_tree.rs` ordering and the `surface.rs` cfg all carry over.
  - Unfocused scroll/interaction pacing: `InputRateTracker::record_interaction`
    (called from `Window::dispatch_event` for `Scroll`, `MouseDown`,
    `MouseUp`, and dragged `MouseMove` that invalidate the window) sustains
    unthrottled native-refresh-rate frames for 500 ms so scrolling an
    unfocused visible window never drops to the 30 fps `inactive_frame_interval`
    while idle/occluded windows still settle to 0 fps.

0.3.16 note: upstream made `App::open_window` async and `App::open_window_sync` `pub(crate)` — Quill exposes `pub fn App::open_window_sync` for macOS `launch-window-first`. Upstream replaced `AtlasBackend::insert_image` with an `is_image: bool` parameter on `AtlasBackend::insert` and added `AtlasBackend::texture_bytes`, `PlatformAtlas::{remove_where, texture_bytes}`, and `WindowImageAtlasCache` / `reap_dropped_images`. Quill removes `insert_image`, updates `AtlasState::remove_where` to maintain `emoji_glyphs`/`text_glyphs`/`removals`, and moves `painted_images.clear()` out of `Frame::clear_all_but_scene` into `Frame::clear` and `Window::draw`'s `after_patch` branch so `patch_live_views` keeps both whole-frame and patched `painted_images` protected across `reap_dropped_images`. Upstream also rewrote `BoundsTree` as a concrete 3-tier SIMD-paged tree over `ScaledPixels`; Quill re-adds `insert_span` and `insert_band` on top of a shared `store_bounds` helper. Upstream added `PlatformWindow::{can_preview_files, preview_file}` and `Window::{can_preview_files, preview_file}`; Quill keeps a single `pub fn Window::display_id` alongside `Window::last_window_bounds`. In `elements/list.rs`, upstream removed `rendered_count`/`unrendered_count` and switched `ListState::new`/`reset` onto `unmeasured_items`/`reset_with_size_hint`; Quill retains `wheel_glider` across `reset_with_size_hint`.

0.3.15 note: upstream caches taffy layouts between frames (keyed measured
layouts, `request_keyed_measured_layout`, dropped on a scale change), hashes
element paths with a `PathHash` type, keeps the bounds tree's nodes as
min/max corners (`NodeBounds`), names accesskit 0.25's `TreeInfo`, and
prepaints deferred draws inside their content mask. Quill's
`BoundsTree::insert_span` and `insert_band` convert their bounds to the corner
form like `insert`; `animation.rs` takes upstream's
`now.duration_since(state.start)`; `window.rs` keeps both sets of imports.

0.3.14 note: upstream rebuilt the scene. A layer's primitives enter the
bounds tree when the outermost layer closes, primitives that share an order
draw by kind, paths are curves binned into tiles (`PaintedPath`), sprites
carry an animation slot, and native views are a primitive. `scene.rs` is the
0.3.14 file with Quill's changes written in again (see the sections below);
`paint_layer` takes no bounds, so `line.rs` no longer needs
`line_paint_bounds`. Patches dropped because upstream now does the same:
the shadow `painted_bounds` margin (a shadow's `bounds` is now its painted
area and `shape_bounds` the shape), the in-place primitive sort (upstream's
`sort_in_place`; Quill keeps only the reused key buffer, `Scene::sort_keys`)
and the duplicate `Window::display_id` (upstream caches the same id).

The Quill project changed it in 2026 so the `surface` element can carry CPU
pixels where CoreVideo doesn't exist, for HDR stills on Windows
(`docs/decisions/hdr-viewer-windows.md`):

- `src/scene.rs`: `SurfaceFrame` (width, height, `SurfaceFormat`, the bytes
  behind an `Arc`, a unique id renderers cache uploads by, and an atomic
  display headroom) and `SurfaceFormat::Rgba16Float`; on non-Apple
  platforms `PaintSurface` carries a `frame: Arc<SurfaceFrame>` (on Apple
  platforms it keeps 0.3.9's `CFRetained<CVPixelBuffer>`).
- `src/elements/surface.rs`: `SurfaceSource::Frame` on non-Apple
  platforms, and `surface()` builds on every platform.
- `src/window.rs`: `Window::paint_surface_frame` (non-Apple), the
  counterpart of `paint_surface`.

Renderers that don't draw surfaces (gpui-pre-wgpu on Linux) ignore them, as
before.

The Quill project changed it again in 2026 so video pictures can reach the
DirectX renderer as YUV instead of BGRA (`docs/decisions/video-player-nv12.md`):

- `src/scene.rs`: `SurfaceFormat::Nv12` (8-bit 4:2:0, luma plane then
  interleaved chroma, even sides). `SurfaceFormat::byte_len(w, h)` replaces
  `bytes_per_pixel` (`w * h * 8` for RGBA16F, `w * h * 3 / 2` for NV12),
  and `SurfaceFrame::new` returns a `SurfaceFrameError` (zero or odd side,
  overflow, wrong length) instead of `None`. `YuvMatrix` (BT.601, BT.709)
  and `YuvColor { matrix, full_range }` ride on the frame
  (`SurfaceFrame::with_yuv`, `yuv`); `YuvColor::rgb_rows` is the one place
  the matrix and range become the numbers a renderer uploads.
  `SurfaceFrame::nv12_planes` splits the two planes.
- The vendored Windows and wgpu (Linux) renderers draw NV12 (the wgpu one
  since `docs/decisions/video-nv12-linux.md`). macOS keeps CoreVideo
  surfaces.
- `SurfaceFrame::draw_state` / `mark_drawn` / `mark_refused` and
  `SurfaceDrawState { Pending, Drawn, Refused }`: the renderer that draws a
  frame says what happened to it, so the producer can replace a frame its
  window can't draw (with an image) and knows when a paused picture is on
  screen. The answer belongs to the frame, so each window answers for
  itself.

## List scroll range counts the padding

Added in 2026 with gpui-kit 0.8.0 (`docs/decisions/gpui-kit-0-8-0.md`).
`src/elements/list.rs`: `ListState::max_scroll_offset`, which backs
`max_offset_for_scrollbar` and the bottom-aligned
`scroll_px_offset_for_scrollbar`, left out the list's vertical padding,
while the list's own wheel scroll and `set_offset_from_scrollbar` include
it. Kit 0.8.0's `ScrollBounce` scrolls a list through the scrollbar handle
and clamps to that smaller range, so on macOS a padded `MessageScroller`
(the chat history) stopped one padding short of its end: tail following
never resumed and the jump-to-latest button stayed up. The range now adds
`padding.top + padding.bottom`, the same bound the list clamps to.

## Animations read the executor clock

Added in 2026 (`docs/decisions/fix-gift-delete-flake.md`).
`src/elements/animation.rs`: `with_animation` and the spring element took
their start and step times from `Instant::now()`, the wall clock, so a test
that advanced the executor's clock never moved them and a loaded machine let
real time decide whether a kit dialog or alert had finished entering. They
now read `cx.background_executor().now()`, which is the wall clock in a
running app and the simulated clock under `TestAppContext`.

## Images get atlas textures of their own

Added in 2026 to give back memory after browsing
(`docs/decisions/sweep-r3-browse-memory.md`). Initially implemented via
`AtlasBackend::insert_image` for `AtlasKey::Image` tiles; in `0.3.16`,
upstream adopted `is_image: bool` on `AtlasBackend::insert`, which Quill
uses directly while keeping separate dedicated image textures in each
GPU backend. A texture is freed only once its last
tile goes, and glyph and SVG tiles are never removed, so a colour emoji
placed in the space a photo left in its texture kept that texture (4 MB
and up) alive for good.

## Color emoji glyphs can be swept

Added in 2026 to give back GPU memory after browsing
(`docs/decisions/idle-wallpaper-and-emoji-trim.md`). GPUI keeps every glyph
it rasterized until the window closes, and color emoji are big (4 bytes a
pixel, often 64 px and up): one look at the emoji panel kept 16 MB.

- `src/platform.rs`: `AtlasState` stores each tile with the use mark it was
  last asked for under and counts its color emoji glyphs. `PlatformAtlas`
  gains `next_use_mark`, `emoji_glyph_count` and
  `remove_emoji_glyphs_unused_since`, which do nothing by default; the
  headless atlas forwards them to its `AtlasState`.
- `src/window.rs`: `Window::emoji_glyph_count`,
  `Window::begin_emoji_glyph_sweep` (a new use mark, then `refresh`, so the
  next frame redraws every view and asks for each glyph on screen) and
  `Window::sweep_emoji_glyphs`, called once that frame is drawn.
- Text glyphs, SVGs and images are never swept.

Tests (in Quill, since the crate's own do not build in Quill's tree):
`glyph_sweep::tests::a_sweep_drops_only_the_emoji_nothing_drew_since_it_began`
and `text_glyphs_stay_whatever_their_mark`, on the headless atlas.

## A drag can start later than 2 pixels

Added in 2026 for dragging a message out by its picture
(`docs/decisions/drag-media-to-chat-row.md`). `src/elements/div.rs`:
`Interactivity::drag_start_distance` and the fluent
`StatefulInteractiveElement::drag_start_distance`, which set how far the
pointer moves (Manhattan distance) before `on_drag` starts (default still 2). Telegram Desktop
starts a drag after 10 pixels, and a press that moves less must still click
the picture it is on.

## A list says how far its viewport is from either end

Added in 2026 so history pages are asked for three screens early, as Telegram
Desktop does (`docs/decisions/history-preload.md`). `src/elements/list.rs`:
`ListState::estimated_distance_to_edges` returns the distance from the
viewport to the list's start and end, counting each item not measured yet at
the mean height of the measured ones, and the viewport's height.

## A list estimates its items' heights

Channel ads go between posts at least two screens apart, as Telegram
Desktop does (`SponsoredMessages::inject`, `docs/decisions/sponsored-placement.md`).
`src/elements/list.rs`: `ListState::estimated_item_heights` returns the
height of each item in a range, measured items at their height and the
others at the mean height of the measured ones.

## The accessibility tree can be forced and read in-process

Added in 2026 for Agent access's UI driver
(`docs/decisions/agent-access.md`, phase 5). GPUI builds its AccessKit tree
only while assistive technology is connected. `src/window/a11y.rs` and
`src/window.rs`: `Window::set_a11y_forced(bool)` builds it every frame
regardless (`A11y::forced` is ORed into the per-frame active check), while
only a tree the system asked for (`A11y::is_system_active`) is sent to the
platform adapter. `Window::a11y_tree_snapshot` returns the last built tree
as plain data (`A11yTreeSnapshot`, `A11yNodeSnapshot`: id, role, label,
value, states, supported actions, children, and bounds in window logical
pixels, from the element bounds GPUI recorded or, for synthetic children,
AccessKit's physical rectangle divided by the scale factor).
`src/window/a11y/debug.rs` exposes the retained update, focus and frame
number to the snapshot.

## Elements carry a tag for in-process readers of the tree

Added in 2026 for Agent access's UI driver, step 1's security redesign
(`docs/decisions/agent-access.md`, phase 5). `InteractiveElement::a11y_tag`
(`src/elements/div.rs`, `AriaProperties.tag`; forwarded by `Stateful`
and read through the new `Element::a11y_tag` default method in
`src/element.rs`) marks an element with a string the application chooses,
such as a region or a chat id. The tag rides two places and nowhere else:
the element's node in `Window::a11y_tree_snapshot` (`A11yNodeSnapshot.tag`,
from `A11y::node_tags` filled at prepaint) and the element's hitbox
(`Frame.hitbox_tags`, `Window::tag_hitbox`); a tagged element always gets
a hitbox. The platform adapter never sees a tag: it is not part of the
`TreeUpdate`. `Window::hovered_a11y_tags` returns the tags of the hitboxes
under the mouse as of the last mouse event, topmost first and stopping at
an occluding hitbox, so a reader can tell what GPUI itself would deliver a
click to after an overlay or a clip. `Window::focused_text_input` says
whether the last frame registered a text input handler, so a reader knows
typed characters would go into a text field.

## Hover tags follow the hit test; the focused element records its tags

Added in 2026 for the UI driver's second security review (phase 5).
`Window::hovered_a11y_tags` (`src/window.rs`) now walks the hit test the
way `Hitbox::is_hovered` does: only the first `hover_hitbox_count` ids
(the rest are reachable by scroll alone, under a
`BlockMouseExceptScroll` hitbox) and no further than an occluding
`BlockMouse` hitbox, tagged or not. `Window.a11y_tag_stack` holds the
tags of the elements being painted; `Interactivity::paint`
(`src/elements/div.rs`) pushes an element's tag around its children's
paint. When a focused element is painted (a `track_focus` div in
`Div::paint`, or any element calling `Window::handle_input`), the stack
is copied into `Frame.focus_tags`; `Window::focused_a11y_tags` returns
it from the last frame, innermost first, so a reader can tell where a
key event would land the way it tells where a click would. A tag
reaches the accessibility node (`A11y::node_tags`, `src/element.rs`)
only when the element has a role; it always tags the hitbox and the
stack.

## The focused text input's caret can be read

Added in 2026 for Agent access's UI driver, step 2 (the takeover state,
`docs/decisions/agent-access.md`). `Window::focused_text_caret` returns the
caret rectangle of the input handler the platform types into, in window
logical pixels, through the same `PlatformInputHandler::selected_bounds`
the input method's candidate window uses; the handler is taken from the
platform window and put back. Quill draws the agent's typing badge there.

## Paint filter and window capture

Added in 2026 for Agent access's UI driver, step 3 (screenshots,
`docs/decisions/agent-access.md`).

- `src/window.rs`: `Window::set_paint_filter(Option<PaintFilter>)`. While
  a filter is set, `push_a11y_tag` / `pop_a11y_tag` ask it, with the tag
  stack, whether what is painted now reaches the scene, and set
  `Scene::suppressed` from the answer. A tagged element the filter turns
  off is covered with `PaintFilter::hidden` over its bounds. Setting a
  filter refreshes the window, and a filtered frame does not replay cached
  paint (`Scene::filtered`), since that paint was never filtered.
  `Window::capture_frame` hands the last drawn scene to
  `PlatformWindow::capture_image`.
- `src/scene.rs`: `insert_primitive` drops primitives while `suppressed`;
  `replay` does nothing while `filtered`. Both reset in `clear`.
- `src/elements/div.rs`: an element's tag is pushed around its own
  background and border as well as its children (it used to wrap the
  children only), so a filtered row loses its background too.
- `src/platform.rs`: `PlatformWindow::capture_image(&Scene)`, by default an
  error. `src/platform/test/window.rs` answers with `render_to_image`.
- `src/window.rs`, `src/elements/div.rs`, `src/elements/text.rs`: a
  tooltip is drawn at the root after everything else, where the tag stack
  is empty. Under a paint filter, the element that owns a tooltip records
  the tag stack it is painted under (`Window::record_tooltip_tags`), and
  the tooltip is painted under the same tags, so the filter cuts it with
  its owner (a tooltip over a hidden chat row is hidden too). Nothing is
  recorded while no filter is set.

## A focused element without a node reports its focusable frame

Added in 2026 for Agent access's UI driver (`docs/decisions/agent-access.md`,
"Phase 5: fixes from a live test"). A text input puts its role on a frame
(gpui-component's `Input` renders `InputBase` with the role and a focus
handle of its own) while the editor inside, which has an id and no role,
takes the focus. `A11y::set_focus` only reported a node that had been
pushed, so the focused composer left the tree with no focus at all, for
the driver and for screen readers alike. `src/window/a11y.rs`:
`A11y::focus_nearest_focusable_ancestor` reports the nearest enclosing
node that registered a focus handle this frame (`set_focusable`) instead,
unless a node already holds the focus; `set_focus` falls back to it for a
focused element with no node. `src/elements/div.rs`: a focused element
with no id falls back the same way before logging that it has no node.
The fallback is marked (`A11yNodeBuilder::focus_is_fallback`): a node
painted later in the same frame that owns the focused handle replaces it
(`clear_fallback_focus`, then `set_focus`) instead of tripping the debug
assertion "set_focus called more than once in a single frame". Only a
second real focus still asserts.
The crate's own tests do not build in Quill's tree (missing dev
dependencies and example assets), so Quill's window test
`the_clicked_message_box_is_the_focused_node` covers it;
`a_node_that_owns_the_focus_replaces_the_fallback` in `src/window/a11y.rs`
documents the takeover for when they do.

## `ShapedLine` keeps one decoration run inline

Changed in 2026 for the memory sweep (`docs/decisions/shaped-line-size.md`).
`ShapedLine::decoration_runs` was a `SmallVec<[DecorationRun; 32]>`: 32
runs of 92 bytes inline made every `ShapedLine` 2,984 bytes, nearly all of
it unused, as a line rarely has more than one or two colours. Quill's
laid-out paragraphs (`src/input/bidi_paragraph.rs` in gpui-base, cached by
Quill's `paragraph_cache`) keep one per visual run, and scrolling three
long Hebrew channels on a Mac left about 137 MB of them. `src/text_system/line.rs`:
the field is now `DecorationRuns`, a `SmallVec<[DecorationRun; 1]>`, and
`src/text_system.rs` builds it in `shape_line` and `shape_line_by_hash`. A
line with more runs keeps them on the heap, a few small allocations at
shaping.

## A cached view replays its part of the accessibility tree

Changed in 2026 for the memory and idle sweep
(`docs/decisions/a11y-cached-views.md`). GPUI builds the AccessKit tree
during prepaint, and a cached view that replays its last frame
(`reuse_prepaint`) skipped that, so its nodes dropped out of the tree.
Quill worked around it by rendering every slice each frame while the tree
was built, and on macOS anything that hit-tests the window (a window
manager such as Tiles) turns the tree on until Quill quits.

- `src/window/a11y.rs`: `A11y::index` returns an `A11yIndex` (finished
  nodes and focus claims so far), which `PrepaintStateIndex` now carries.
  `A11y::replay` adds a range of the last frame's tree again: the nodes
  from the retained update (`A11yDebug::last_update`), those whose parent
  is outside the range as children of the node being built, and their
  bounds, tags, focus handles and action listeners, kept from the last
  frame in `RenderedTables`. Focus is claimed through
  `A11yNodeBuilder::claim` (`FocusClaim`: owner, fallback, active
  descendant), which logs each claim so the claims in a range are made
  again. `begin_frame` returns whether the last frame built a tree;
  `skip_frame` records one that did not. A range holding an id that fresh
  content already added (an element drawn twice) is left out, since
  AccessKit rejects a node listed under two parents, and the next frame
  renders every view.
- `src/window.rs`: `reuse_prepaint` calls `A11y::replay` while the tree
  is built, and copies the `Frame.hitbox_tags` of the hitboxes it reuses.
  `draw_roots` renders every view (`refreshing`) when the tree is built
  and the last frame built none. `PrepaintStateIndex` also records the
  focus, and while the tree is built a cached view whose last prepaint
  saw another focus renders instead of replaying
  (`Window::a11y_focus_moved`, checked in `src/view.rs`): a view that
  focuses something as it renders moves the focus mid-draw, where
  `refresh` does nothing, and replayed claims would be stale. `Frame.focus_tags` keeps every tag stack
  a focused element recorded, indexed by `PaintIndex::focus_tags_index`
  so `reuse_paint` replays them; `Window::focused_a11y_tags` reads the
  last. `Window::simulate_a11y_action` (test support) handles an action
  request as if assistive technology sent it.
- `src/window/a11y/debug.rs`: `A11yDebug::node_info` (debug builds) gives
  a replayed node its provenance.

Quill's `a11y_replay_tests` cover it.

## Live entity and subscription counts for tests

Added in 2026 for the memory sweep (`docs/decisions/entity-leaks.md`).
Upstream's `LeakDetector` only exists in leak-detection builds (gpui-pre's
own tests, the `leak-detection` feature, or `GPUI_LEAK_DETECTION` set at
build time; Quill's builds use none of them), and its
`assert_no_new_leaks` checks nothing in a plain `test-support` build, so a
Quill test could not tell whether closing a surface let go of what opening
it made. Everything here is `test-support` only, except the
`#[track_caller]` on `App::spawn_with_priority`, which is in every build
(it only changes the location a panic or a task reports).

- `src/app/entity_map.rs`: `EntityMap` keeps each live entity's type name
  (`type_names`, filled in `insert`, emptied in `take_dropped`, so an entity
  leased for an update still counts); `live_counts` tallies them by type.
- `src/subscription.rs`: `SubscriberSet::subscriber_count`, the
  subscribers over every emitter that have not been dropped.
- `src/app.rs`: `App::live_entity_counts` (live entities by type name) and
  `App::live_subscription_counts` (observers, event listeners, release
  listeners, global, new-entity, keystroke, window-closed, keyboard-layout,
  thermal, display, sleep, wake, lifecycle, memory-warning, quit and
  restart observers).
- `src/window.rs`: `Window::live_subscription_counts` (focus, bounds,
  appearance, button-layout, activation, visibility, display and
  pending-input observers).
- `src/executor.rs`: `ForegroundExecutor::live_tasks`, the foreground
  tasks of this thread that have neither finished nor been dropped, by the
  `#[track_caller]` location of the spawn (`cx.spawn` and friends pass the
  caller through; `App::spawn_with_priority` gained the attribute for
  this). `spawn`, `spawn_with_priority` and `spawn_when_idle` wrap the
  future in a guard (`LiveTask`) that counts it while it exists.

## A window counts the frames it draws

Changed in 2026 for the memory sweep
(`docs/decisions/paragraph-cache-widths.md`). Quill's `paragraph_cache`
lets the widths a paragraph was only measured at drop their layouts once
the frame that measured them is over, and keeps every width a frame drew.
It needs to tell one frame's requests from the next, in each window.
`src/window.rs`: `Window::draw` adds one to `frames_begun` as it begins,
and `Window::frame_number` returns it.

## A test window can be moved

Added in 2026 for the memory sweep (`docs/decisions/covered-main-window.md`),
test support only. A test could resize a window but not move it, nor move it
to another display through `TestAppContext`. `src/platform/test/window.rs`:
`TestWindow::simulate_move` sets the window's origin and runs the platform's
moved callback, as a window the user dragged reports itself.
`src/app/test_context.rs`: `TestAppContext::simulate_window_move` and
`simulate_window_move_to_display` (the latter calls the existing
`TestWindow::simulate_move_to_display`).

## A replayed range enters the bounds tree once

Changed in 2026 for the deep sweep. `Scene::replay` sent every layer, and every
primitive outside a layer, back through `BoundsTree::insert` on each frame a
cached view replays, to work out orders the last frame had already stored in
`paint_operations`.

- `src/bounds_tree.rs`: `insert_span(bounds, orderings_after_first)` inserts one
  box standing for that many orderings plus one and returns the first, one above
  whatever it meets. Later bounds that meet it come after the last. `insert` is
  `insert_span(bounds, 0)`.
- `src/scene.rs`: `replay` keeps the `filtered` early return, then
  `replay_as_one` takes the union of the range's clipped bounds and its lowest
  and highest stored order, inserts that box once, and moves every primitive by
  the same amount. `StartLayer` and `EndLayer` are copied, since a primitive in
  a layer already stores the layer's order. A primitive in a layer counts in the
  union even where it pokes out of the layer's bounds, which `insert_primitive`
  never put in the tree. `insert_primitive` is split in two, and the second half,
  `push_primitive`, is what both call. (0.3.14 has no path ids.)
- `repaint_operations` is the old loop, for a replay into an open layer (a
  primitive takes that layer's order) or while `suppressed`.
- `Scene::refuse_paint_for_test` (test support) sets `filtered` and `suppressed`.

Primitives the tree saw keep their order where their bounds overlap, but orders
are not always what painting again would give:

- A later primitive over the box but over nothing the range drew sorts higher
  than it had to, so it can land in another batch. On 777 demo frames compared
  with the old loop, 620 kept their batch count, 99 gained up to 4 and 58 lost up
  to 8.
- A layer takes an order whether anything draws in it or not, and a replay only
  knows the orders primitives stored. A view that opens with a layer that drew
  nothing slides down as a whole on its first replay. With views that do not
  touch, that changed the batch count in 9 of 200 random cases, by -3 to +1.
- Painting never shows the tree a primitive past its layer's bounds, such as a
  glyph past its line, and a replayed box counts it. So a later view's quad over
  that overhang sorts above the glyph on a replay and can sort under it on a fresh
  paint. The replay follows paint order, in all 1,246 of 10,387 cross-view
  overlaps that differed in a model with offset glyphs. These are full-strength
  pixels, at glyph edges only, and they can change between a painted frame and
  the next replay.

The tree sees a shadow's whole blur, on paint and on replay, so a tail keeps its
side between a painted frame and the next replay. In random scenes that took
3,113 differing pairs to 0, for about 4% more batches. Since 0.3.14 a shadow's
`bounds` is that painted area upstream, so Quill's `painted_bounds` is gone.

0.3.14: primitives that share an order and a kind draw in the order they
reached the scene's arrays, and a layer's primitives reach them when the
outermost layer closes. `replay_as_one` now pushes a range's primitives in
that order (`deferred_layer_sequence`), so a nested layer still draws above
what its outer layer painted after it. `PaintedPath::order` and
`PaintedPath::color` are Quill accessors for the replay tests. Test:
`a_nested_layer_replays_above_what_its_outer_layer_paints_after_it`.

On a demo chat of 4,813 paint operations with a looping sticker, `Scene::replay`
went from 283 to 75 µs a frame and `Window::draw` from 1,003 to 797 µs of CPU.

The crate's own tests do not build in Quill's tree, so `src/ui/scene_replay_tests.rs`
holds the tests: random overlapping primitives with layers, replayed, replayed
again through outer views, and compared with painting everything from scratch.

The Quill project also changed it in 2026 so a drag doesn't turn every view
cache off:

- `src/window.rs`: a `MouseMoveEvent` during a drag called `refresh`, which
  renders every cached view again, on each update, even with the file held
  still. `dispatch_mouse_event` now refreshes only when the hit test changed,
  since `drag_over` styles follow the hovered hitboxes. A move inside the same
  hitboxes marks the window dirty, because the ghost is painted on every draw,
  and an update at the position the ghost was last painted for
  (`drag_painted_at`) does nothing. `FileDropEvent::Entered` refreshes by itself
  now, since it can arrive with the hit test unchanged. A drawn frame whose
  hovered hitboxes moved under a still pointer (`note_drag_hover`) refreshes
  once, so cached `drag_over` styles follow them. Tests:
  `src/ui/drag_redraw_tests.rs`. Since 0.3.12 upstream resolves the cursor at
  the end of `dispatch_mouse_event` on every event, so the patch only keeps
  the `hit_test_changed` flag the drag branch reads.

The Quill project also changed it in 2026 so the end of a scroll doesn't keep
presenting:

- `src/input_rate.rs`: `InputRateTracker`, moved out of `src/window.rs` with
  injected instants so `scripts/test-input-rate.sh` can test it alone.
  `sustain_duration` goes from 1 s to 150 ms: a gesture that stopped
  re-presented the unchanged frame at display rate for a second, and held off
  the macOS frame idle by as long. Gaps inside a gesture are far shorter.

The Quill project also changed it in 2026 so tests can seed a window's atlas
(`src/ui/glyph_sweep_tests.rs`):

- `src/window.rs`: `Window::sprite_atlas`, in test support only.

## Live views: a frame that redraws one view alone

A notified view dirties every ancestor, and an ancestor that renders renders all
it holds, so a view that only animates rebuilt the window root on every tick.
`Entity::live` embeds a view that can redraw on its own. While only live views
were notified, `Window::draw` renders those and nothing else, in `window/live_views.rs`:

- Each live view's entry in the frame keeps what its place in the tree gave it
  (element ids, text style, image caches, content mask, opacity, rem size, bounds)
  and the paint operations it added to the scene.
- The frame's scene is the last whole frame's, replayed, with those operations
  swapped for new ones. Replay ranges balance, so a swap lands at the stack depth
  the view painted at.
- `rendered_frame` stays the last whole frame: hit tests, the key dispatch tree,
  the accessibility tree and the ranges cached views replay from all read it, and
  nothing a live view builds reaches them. `Window::shown_scene` is the scene last
  drawn, for presenting and for tests.
- Any notify of another view, `Window::refresh`, an inspector, a paint filter, an
  open profiler overlay, or an accessibility tree not up to date draws a whole frame.
- `window/a11y.rs` holds the tree still during a patch: live views add no nodes,
  and nothing is sent.
- A live view whose element path runs through another live view's is drawn by
  that one, so a patch skips it as a site of its own. A cached view between the two
  renders, since a patch refreshes: it has no frame to replay from but the last whole
  one, and replaying would take the listeners that frame still needs. Its state stays
  out of `rendered_frame`, as its ranges index the patch, so it renders in the next
  whole frame too.
- `Window::transact` drops the entries of a prepaint it rolls back, and a view
  prepainted twice is not nested in itself. A notified view no patch reaches draws a
  whole frame, since a tick that draws nothing would stop asking for the next.
- The whole frame after a patch marks every live view it drew dirty, so a cached
  view holding one renders again instead of replaying an older paint.
- A whole frame with no patch before it replays such a cached view: the live views
  in that paint stay in the frame with it, their operations moved, so their next tick
  is a patch too (`Window::replay_live_views`, in `paint_view` and for a replayed
  deferred draw).

A hit test answers only for a whole frame's hitboxes, so a live view that builds
any (a hover, a click, a tooltip) never patches: a notify of it draws a whole frame,
a patch for another view leaves its last paint in place, and a patch that finds new
hitboxes in a view asks for that whole frame. So a live view suits content that only
shows; anything else about it stays correct and costs whole frames.
`Window::frame_number` counts these frames like any other. With `test-support`,
`Window::interactive_live_views` counts the live views that drew in whole frames
alone in the last one.

`Window::element_opacity` and `Window::with_element_opacity` are public so that
content painted away from its place in the tree keeps the opacity it was given there.

`src/ui/layer_tick_tests.rs` holds the tests.

The Quill project also changed it in 2026 so text glyphs can be swept like color
emoji, from a much higher count:

- `src/platform.rs`: `AtlasState` counts text glyphs. `PlatformAtlas` gains
  `text_glyph_count` and `remove_text_glyphs_unused_since`.
- `src/window.rs`: `Window::text_glyph_count`, `Window::sweep_text_glyphs`.

The Quill project also changed it in 2026 so `Scene::finish` stops allocating a
sort buffer each frame:

- `src/scene.rs`: `sort_primitives` leaves a sorted list alone and otherwise
  sorts `(key, position)` pairs in a kept buffer, then moves the primitives by
  swaps. `sort_by_key` took a scratch buffer of whole structs, up to 128 bytes
  each, from `malloc`'s large path on every frame. Test:
  `src/ui/scene_replay_tests.rs`. 0.3.14 sorts the same way upstream
  (`sort_in_place`) with a new key buffer each frame; Quill keeps the buffer
  on the scene (`Scene::sort_keys`).

The Quill project also changed it in 2026 so a warning logged during a quit
reaches the log:

- `src/app.rs`: `App::shutdown` ends with `log::logger().flush()`. macOS exits
  from `applicationWillTerminate`, so `Application::run` never returns there.
  Test: `src/ui/quit_flush_tests.rs`.

The Quill project also changed it in 2026 so the docs say what macOS now
emits (`third_party/gpui-pre-macos/QUILL-CHANGES.md`):

- `src/app.rs`, `src/platform.rs`: the docs of `App::on_app_lifecycle` and
  `Platform::on_app_lifecycle` say macOS emits `AppLifecyclePhase::Active`.

The Quill project also changed it in 2026 so the input can wrap a long line
without shaping it (`third_party/gpui-base/QUILL-CHANGES.md`):

- `src/text_system/line_wrapper.rs`: `LineWrapper::width_for_char` is public.


The Quill project also changed it in 2026 so an app can refuse a quit the OS
started (`third_party/gpui-pre-macos/QUILL-CHANGES.md`,
`third_party/gpui-pre-windows/QUILL-CHANGES.md`):

- `src/platform.rs`: `Platform::on_quit_request`, by default never called,
  whose callback answers a `QuitAnswer`: `Allow`, `Refuse`, or `Later` when
  the app is busy further up the stack. Linux has no session-end hook to call
  it from. `QuitAnswer::step` and `QUIT_ASKS_AGAIN` bound how often a
  platform asks again after `Later` before it takes the quit as refused.
- `src/app.rs`: `App::on_quit_request`. A request that finds the app borrowed
  answers `Later`, so the platform holds the quit and asks again from its
  event loop instead of letting it through unasked.
- `src/platform/test/platform.rs`, `src/app/test_context.rs`:
  `TestAppContext::simulate_quit_request`, which returns the answer.
- `src/platform.rs`, `src/window.rs`: `PlatformWindow::set_shutdown_block_reason`
  (a no-op by default) and `Window::set_shutdown_block_reason`, the text
  Windows shows while the window holds back the end of the session.


The Quill project also changed it in 2026 so the input can wrap a long line
without shaping it (`third_party/gpui-base/QUILL-CHANGES.md`):

- `src/text_system/line_wrapper.rs`: `LineWrapper::width_for_char` is public.

The Quill project also changed it in 2026 so a video player can fill the
same BGRA buffers again instead of allocating one per picture (sweep bundle
B7, `docs/decisions/video-nv12-linux.md`):

- `src/assets.rs`: `RenderImage::with_recycler` takes a callback that gets
  the image's frames when the image is dropped. Images made without one drop
  their frames as before. Tested from Quill
  (`a_picture_hands_its_buffer_back_once_its_image_goes`).

The Quill project changed it in 2026 so a window lost to a dead renderer can
be replaced without rebuilding what it showed
(`src/ui/startup_failure/device_loss.rs` in Quill):

- `src/window.rs`: `Window::keep_when_closed`, `KeptWindow` (the root view,
  focus, the last frame's element states, next-frame callbacks and every
  `SubscriberSet` a window owns) and
  `Window::take_over`, which moves them into a new window.
- `src/app.rs`: `App::take_kept_window`, and `update_window_erased` follows a
  replaced window's id to its replacement, so handles and async window
  contexts made for the old window reach the new one.

`subscribe_in` and `observe_in` need no change: they run in the subscriber's
current window, which is the new one from its first frame.

The Quill project changed it in 2026 so a list pushed against its end stops
rendering its view (sweep item X04):

- `src/elements/list.rs`: `ListState::scroll` notifies only when the anchor or
  the follow state changed. The scroll handler still runs on every wheel
  event.

The Quill project also changed it in 2026 to follow the power mode
(`docs/decisions/gpui-kit-0-9-0.md`): `src/app.rs` adds `App::on_power_mode_change`
and `App::set_low_power_frame_cap`, and applies the platform's report in a
foreground task that waits for the app, since it can arrive with the app borrowed.

The Quill project also changed it in 2026 so a frame does not ask for the
display list (`docs/decisions/launch-time-macos-appkit.md`): `src/window.rs`
adds `Window::display_id`, the id the window already keeps, for callers that
need only the id. 0.3.14 caches the same id upstream; Quill's public accessor
stays and upstream's crate-private duplicate is removed. `Window::display` lists every display through the platform,
a WindowServer round trip on macOS.

The Quill project added `App::active_drag_is::<T>()` in `src/app.rs` in 2026:
whether the active drag's payload is a `T`, so a lifted message drag is told
from any other drag by its payload type instead of by a marker global kept
in step with the drag by hand.

The Quill project added `MenuRole` and `Menu::role` / `OwnedMenu::role` in
`src/platform/app_menu.rs` in 2026, so the platform finds the Window menu by
its role instead of by the English name "Window", which a translated menu bar
does not have.

## Right-to-left glyphs (RTL sweep)

Changed by the Quill project in 2026 (`docs/decisions/rtl-sweep.md`):

- `src/text_system/bidi_paint.rs` (new): `DecorationPlan` gives each glyph of a
  line the decoration run that holds its byte index, and each underline,
  strikethrough and background the span of the glyphs that carry it.
  `paint_line` and `paint_line_background` (`src/text_system/line.rs`) use it
  for a one-row line whose glyphs are not in byte order (right-to-left text),
  where the forward walk over decoration runs gave every glyph the last run's
  style.
- `src/text_system/line_layout.rs`: `x_for_index`, `index_for_x` and
  `closest_index_for_x` work from character clusters with a direction on such
  lines, so the caret of a right-to-left character is its right edge.
  Byte-ordered lines keep the upstream walks.
- `src/platform.rs`: `NoopTextSystem::layout_line` lays characters out in UAX
  #9 visual order (`unicode-bidi`, a new dependency), as the real backends do,
  so tests of right-to-left text on it mean something.
- `src/text_system/line_layout.rs`: `layout_wrapped_line` breaks a line whose
  glyphs are not in byte order at logical row starts (`logical_row_starts`)
  and shapes each row on its own in the paragraph's direction
  (`LineLayoutCache::layout_rows`), with a direction mark in front where the
  row's first strong character would choose the other one; the mark's glyphs
  and advance are removed. `WrappedLineLayout` finds positions row by row on
  such lines. `bidi_paint::wrapped_rows` splits the result for painting, which
  `paint_line` and `paint_line_background` use. Upstream reordered the whole
  line and then wrapped the visual order, so the rows of a wrapped Hebrew
  paragraph read bottom to top.

## Backdrop glass (stage 1)

Changed by the Quill project in 2026 (`docs/decisions/backdrop-glass.md`):

- `src/scene/backdrop_lens.rs` (new): `BackdropLens`, a scene primitive for
  liquid glass that bends, frosts and lights what the frame drew under it,
  and `LensStyle` (with `LensMaterial`, `LensBend`, `LensBorder`,
  `LensTune`), the look a caller asks for. `BackdropLens::fallback_quad` is
  the rounded quad of the glass's colour that renderers which can't read the
  frame draw instead.
- `src/scene.rs`: `Primitive::Lens` (boxed, so the rare lens does not grow
  every recorded primitive), `PrimitiveKind::Lens`, `PrimitiveBatch::Lenses`
  and `Scene::lenses`. A lens takes the next band (a multiple of 2^24) above
  every order it intersects, so it draws after what it covers, lenses with no
  glass under them share one batch, and what is painted over a lens draws
  above it. A lens inside a paint layer, or above the last band, is inserted
  as its fallback quad. A replayed range that holds a lens is repainted
  operation by operation, so the lens is banded against what is under it in
  the new frame.
- `src/bounds_tree.rs`: `insert_band`, the banded insert (computed in `u64`,
  `None` past `u32::MAX`); `insert_span` and it share `insert_ordered`.
- `src/window.rs`: `Window::paint_backdrop_lens(bounds, corner_radius,
  &LensStyle)`.
- Stage 3: `src/scene/backdrop_lens.rs` holds the atlas packing every
  renderer shares, moved out of the Metal and wgpu renderers:
  `LensPacking::pack` shelves a batch's footprints, clipped to the target,
  into slots aligned to `LENS_ATLAS_ALIGN` with `LENS_ATLAS_GUTTER` between
  them (`LensCopy` per lens), and `LENS_ATLAS_LEVELS` is the atlas's mip
  count. Its tests are in Quill's `src/ui/backdrop_lens_tests.rs`.

## Backdrop glass (stage 5)

Changed by the Quill project in 2026 (`docs/decisions/backdrop-glass.md`,
"What stage 5 adds"). Ported from quill-tools/gpui-liquid-glass 0.3.0,
whose `gpui-patches/` carry the same change against crates.io GPUI.

- `src/scene/backdrop_frame.rs` (new): one plan per frame for every lens
  (`LensReuse::plan` gives a `LensFrame` of `LensSlotPlan`s), so each lens
  keeps its own atlas slot for the whole frame. A lens whose last copy
  still holds its footprint, over the same primitives (hashed without
  their draw order), reuses the slot and skips the copy and the blur.
  Anything that changes under the copied region copies again: a primitive
  added, removed, moved, recoloured or reordered, a surface, a freed
  sprite-atlas tile, a new atlas, a new target size. Glass under glass
  counts as that lens, the region it read and what lay there; a label
  inked from some glass counts with what that glass holds. The renderers
  forget the plan before drawing and keep it only after a frame drew every
  batch as planned. Also `LensInk`, `LensInkEntry` and
  `lens_ink_instances`, the shader records for inked labels.
- `src/scene/backdrop_sharp.rs` (new) and `src/window/backdrop_glass.rs`
  (new): `LensDetail::Rendered { density }` records the primitives under a
  lens again as a sub-scene at `density` texels per device pixel, glyphs
  and icons rasterized again at that scale (`SharpBackdrop`). A lens with a
  path or a surface under it copies instead. Glyph sources are recorded
  only while a frame has such a lens, so other frames pay nothing.
- `src/scene.rs`, `src/window.rs`: `Scene::inks`, `Scene::sharp_backdrops`,
  `Scene::insert_inked_sprite`, `Window::with_lens_ink` (labels painted
  inside carry their two inks in `MonochromeSprite::pad` (since 0.3.14 the
  `animation` slot, read back with `MonochromeSprite::ink_entry`) and draw in
  grayscale antialiasing), and each lens's id and density. A replayed
  range carries its inks and glyph sources over.
- `src/scene/backdrop_lens.rs`: `LensDroplet`, `LensBlob` and `LensNeck`
  (shapes melted into the body with a smooth union, in the same lens),
  `LensTune::frost_edge`, `LensDetail`, `LensCopy::density` and
  `BackdropLens::glass_bounds`.
- `src/platform.rs`: `AtlasState::removals`, counted on every freed tile
  and every clear.
- Tests: Quill's `src/ui/backdrop_lens_tests.rs` (reuse, inks, droplet
  bounds, density); the full reuse suite is in gpui-liquid-glass's
  `tests/reuse.rs`.
- 0.3.14: paths are `PaintedPath`s. The reuse hash takes a path's bounds,
  paint, curves and tiles; a path's coverage is its paint's content mask; a
  sprite with an animation makes the backdrop unknowable, so it copies every
  frame. `src/path_winding.rs` adds `PathTiles::mapped(origin, scale)`, which
  `backdrop_sharp.rs` uses to draw a path into the sub-scene at its density.

## Backdrop glass as a style

Changed by the Quill project in 2026 (`docs/decisions/glass-effects.md`):

- `src/style.rs`: `Style::backdrop_glass: Option<Box<LensStyle>>` (boxed so every `Div` stays small on the builders' stack). `Style::paint`
  calls `Window::paint_backdrop_lens` with the element's bounds and its
  top-left corner radius after the drop shadows and before the fill, so a
  `div` (and anything else styled through `Styled`) can be glass without a
  child element to position and order. The element's own fill, border and
  shadow still paint; a glass surface leaves them unset.
- `src/styled.rs`: `Styled::backdrop_glass(Option<LensStyle>)`; `None` adds
  nothing.
- `src/scene/backdrop_lens.rs`: `LensStyle` and the types inside it derive
  `Serialize`, `Deserialize` and `JsonSchema`, which `StyleRefinement`
  needs.
- `src/window.rs`: `Window::rendered_glass`, the lenses of the last drawn
  frame and how many bands they take, for Quill's glass tests and budget
  checks.
- `src/scene/backdrop_lens.rs` and the three lens shaders (Metal, WGSL,
  HLSL): `LensTune::rim_frost` (default 1, no change) thins the frost of
  clear glass across the rim band, carried in the lens's `edge_clear`
  field, which clear glass did not use. The GPU struct is unchanged.
- The same four files: `LensStyle::legible` (`LensLegible`; `None`, no
  change) thickens clear glass over a backdrop its labels would not read
  on, carried in the lens's `legible_side` and `legible_level` (the GPU
  struct grows to 336 bytes). `LensStyle::frost_over` is the shaders'
  `lens_legible_frost` on the CPU, for tests.

## Rounded content masks

Changed by the Quill project in 2026
(`docs/decisions/rounded-content-masks.md`). A content mask is a rectangle,
clipped exactly in the vertex stage as before, and at most one rounded
rectangle, cut per fragment. Upstream files touched, to patch again on every
GPUI update:

- `src/window.rs`: `ContentMask` gains `rounded: RoundedMask` (32 bytes, so
  every primitive instance grows by 32 bytes); its `scale` and `intersect`
  moved to `src/scene/rounded_mask.rs`. `with_content_mask` nests by the
  rules there and counts the one inexact case on the scene;
  `with_rounded_content_mask` pushes a rounded mask; `snapped_content_mask`
  snaps the rounded shape's bounds like a quad's (radii are not snapped);
  the quad and underline splitters keep the shape. Every
  `ContentMask { bounds }` became `ContentMask::rect(bounds)`.
- `src/scene/rounded_mask.rs` (new): `RoundedMask`, `MaskUnit`, `Nesting`,
  `ContentMask::{rect, rounded, contains, nest_in, culled_for}`.
- `src/scene.rs`: `Scene::try_insert_primitive` clears the shape of a
  primitive that reaches none of its corner squares (corner culling), so
  it keeps today's shader path; `Scene::inexact_rounded_masks`.
- `src/scene/backdrop_sharp.rs`: `SlotSpace::mask` maps the rounded shape
  too. The reuse hash of `backdrop_frame.rs` hashes whole instances, so it
  covers the shape; `hash_path` hashes it explicitly.
- `src/style.rs`: `ContentClip` and `Style::content_clip`; with
  `ContentClip::Rounded`, `Style::overflow_mask` returns the element's
  rounded shape inside a visible border. `src/styled.rs`:
  `Styled::clip_rounded`. `src/window.rs`: the hit test asks the hitbox's
  mask whether its rounded shape holds the point; `rendered_scene` is also
  built with `test-support`.
- `src/elements/list.rs`, `uniform_list.rs`, `style.rs`, `path_winding.rs`,
  `debug_overlay.rs`: `ContentMask::rect`.

The vendored gpui-base and gpui-component, and Quill's own code, build their
rectangular masks with `ContentMask::rect` too.

## Snapshots

Changed by the Quill project in 2026 (docs/decisions/snapshot-transitions.md).
An element can paint into a texture of its own and draw that texture as one
quad, scaled, moved and faded. Upstream files touched, to patch again on
every GPUI update:

- `src/scene.rs`: `PaintOperation::{StartCapture, EndCapture}` mark what a
  capture holds, and replays copy them. `Scene::push_primitive` takes the
  operation's index and diverts a captured primitive, then
  `push_into_frame` does what it did. `Primitive::Snapshot`,
  `PrimitiveKind::Snapshot` and `PrimitiveBatch::Snapshots`;
  `Scene::{snapshots, snapshot_scenes, snapshot_releases}`.
  `SpriteFlags` replaces `PolychromeSprite::grayscale` with a `flags`
  field (`GRAYSCALE` 1, `PREMULTIPLIED` 2, for sampling a texture that
  holds premultiplied colour); `window.rs` and
  `randomized_element_tree.rs` follow the rename.
- `src/scene/snapshot.rs` (new): captures, how they settle at the end of a
  frame (drawn, kept, or pushed back live), and `Scene::region_snapshot`.
- `src/scene/backdrop_frame.rs`: a lens over a snapshot quad redraws its
  backdrop.
- `src/window.rs`, `src/window/snapshot.rs` (new): `Snapshot`,
  `SnapshotState`, `SnapshotDraw`; `Window::{new_snapshot,
  capture_snapshot, paint_snapshot, snapshot_last_frame,
  snapshots_supported}`; a snapshot the renderer can't draw turns
  `SnapshotState::Failed` and paints live; `Window::scenes_drawn` counts full draws.
- `src/view.rs`: a cached view reuses its paint only when it was painted
  in the previous full draw (always true in Classic, where a re-rendered
  view refreshes its children).
- `src/elements/snapshot.rs` (new): the `snapshot` element.
  `src/elements/snapshot_animation.rs` (new): `with_snapshot_animation`.
- `src/window/snapshot.rs`: `SnapshotSwitch`, an app global the app sets
  with `App::set_snapshot_switch` (Quill from `QUILL_SNAPSHOTS`) and reads
  with `App::snapshot_switch`; each window reads it at the start of its
  frames (`Window::check_snapshots` now takes the `App`). gpui-pre reads no
  environment for it.
- `src/platform.rs`: `PlatformWindow::{snapshot_max_side, draw_snapshot,
  take_snapshot_losses}`, no support and no losses by default.
  `src/platform/test/window.rs` records drawn and released snapshots, and
  can fail every draw.
- `src/scene/snapshot_pool.rs` (new): `SnapshotPool<T>`, the snapshot
  textures every backend keeps (sizes, spares, limit), and
  `SnapshotLosses`, what a renderer lost per slot or with its device.

## Mouse wheel notches glide

Added in 2026 (`docs/decisions/smooth-wheel-scroll.md`). A wheel notch
(`ScrollDelta::Lines` from a pointer) moved a scroll area by the whole
notch at once; on Windows and Linux, where every mouse reports lines, that
read as a jump.

- `src/wheel_glide.rs` (new): `WheelGlide` (`Resting` / `Gliding`), the
  eased 150 ms leg a notch covers (`WHEEL_GLIDE_DURATION`); a notch mid-glide
  adds to what is left and one the other way drops it. `WheelGlider`, the
  glide shared by an area's wheel listener, its handle and the frame steps
  (`Window::on_next_frame`) that move the area until the notch is covered or
  the area stops moving. `wheel_notch_glides` says which events glide: line
  deltas from a pointer while `App::reduce_motion` is off. `src/gpui.rs`
  exports it.
- `src/elements/div.rs`: `ScrollHandleState` and an untracked scroll div's
  element state hold a `WheelGlider`. The scroll listener hands a gliding
  notch to it and stops it on any other scroll; `clamp_scroll_position`
  stops it when the clamp moved the offset (an edge). `ScrollHandle::
  set_offset`, `scroll_to_item`, `scroll_to_top_of_item` and
  `scroll_to_bottom` stop it; `wheel_glider` and `set_glide_offset` (an
  offset write that keeps the glide) are for `ScrollBounce`.
- `src/elements/uniform_list.rs`: a deferred scroll to an item stops the
  glide.
- `src/elements/list.rs`: `StateInner` holds a `WheelGlider`; the list's
  scroll listener glides notches through `StateInner::scroll`, which now
  returns whether the view moved. `reset`, `scroll_by`, `scroll_to_end`,
  `scroll_to`, `scroll_to_reveal_item`, `scrollbar_drag_started` and
  `set_offset_from_scrollbar` stop it; `wheel_glider` and
  `set_glide_offset` as above. `keep_scroll_top` is `scroll_to` without the
  stop, for putting the same content back after rows changed around it.

The crate's own tests do not build in Quill's tree; `src/ui/wheel_glide_tests.rs`
holds them.

## FreeBSD support

Added in PR #1552: `src/gpui.rs`, `src/platform.rs`, and `src/window.rs`
enable the `queue` module, Wayland layer-shell types/methods, and
`PlatformScreenCaptureFrame` on `target_os = "freebsd"` alongside Linux.

## Bottom-aligned list end semantics

Changed by the Quill project in 2026 when adopting `ListAlignment::Bottom`
for short chats (`src/elements/list.rs`):

- `ListState::visible_scroll_top`: resolves the top visible row and pixel
  offset even while a bottom-aligned list shows its end (where
  `logical_scroll_top()` reports `item_count`).
- `ListState::scroll_by`: starts from `max_scroll_offset()` instead of
  `total_height` when `logical_scroll_top().item_ix >= item_count`.
- `ListState::estimated_distance_to_edges`: clamps to `(content - viewport, 0)`
  when `logical_scroll_top().item_ix >= total.count`, so short bottom-aligned
  lists report `above == 0` instead of `above == content`.
- `StateInner::scroll`: starts from `scroll_max` instead of `total_height` when
  `scroll_top.item_ix >= count` (e.g. `wheel_notch_glides` starting from the end
  of a bottom-aligned list).

## Standalone modifier taps and `KeystrokeEvent::is_held`

Changed by the Quill project in 2026 for reliable `Alt` / `F10` menu bar
activation without auto-repeat bounce (`src/app.rs`, `src/window.rs`):

- `KeystrokeEvent::is_held`: exposes whether a keystroke came from an
  auto-repeat `KeyDownEvent` (`false` for synthesized standalone modifier
  taps and replayed pending keystrokes).
- `Window::dispatch_event` and `on_active_status_change`: pointer, scroll,
  pinch, touch, gesture, `capslock` state changes, `PlatformInput::CancelPendingModifier`
  (emitted by platform backends when a platform-level key or system shortcut such
  as NVDA's `VK_NONE`, `WM_KEYUP(VK_MENU)`, or an unmapped key interrupts a held
  modifier without producing a GPUI key event), and window activation changes now
  mark `pending_modifier.saw_other_input = true` and resync modifier state so
  interrupted or focus-boundary modifier sequences do not synthesize spurious
  standalone modifier taps.
- `PlatformInput::CancelPendingModifier` (`src/interactive.rs`): unit input
  variant returning `None` from `mouse_event()`/`keyboard_event()`/`touch_event()`
  and `"cancel_pending_modifier"` from `kind_name()`, handled early in
  `Window::dispatch_event` without invoking element listeners or keystroke
  observers.
- `Window::dispatch_key_event`: updates `pending_modifier` even while the
  window is inactive (gating only standalone modifier keystroke synthesis on
  `self.active.get()`), and switches `last_input_modality` to
  `InputModality::Keyboard` (calling `self.refresh()`) when a standalone
  modifier tap is synthesized so keyboard focus rings render after pointer use.

## `aria_has_popup`, 0-based `position_in_set`, and `A11yNodeSnapshot` fields

Changed by the Quill project in 2026 for screen-reader menu compatibility
(`src/elements/div.rs`, `src/window/a11y.rs`, `src/window/a11y/debug.rs`):

- `InteractiveElement::aria_has_popup(accesskit::HasPopup)`: exposes
  `node.set_has_popup` so menu triggers can advertise `haspopup=menu` without
  also emitting `ExpandCollapseState` announcements.
- `InteractiveElement::aria_position_in_set`: converts WAI-ARIA 1-based
  positions (`1..=N`) into AccessKit's 0-based `position_in_set` (which Windows
  UIA and Linux AT-SPI backends increment by 1 when reporting `PositionInSet`).
- `A11yNodeSnapshot`: exposes `has_popup`, `keyboard_shortcut`,
  `position_in_set`, and `size_of_set` (and `debug.rs` dumps `has_popup`).
- `A11yTreeSnapshot`: `focus` reports effective AccessKit focus
  (`active_descendant.or(gpui_focus)`), alongside explicit `gpui_focus` and
  `active_descendant` fields (`debug.rs` exposes `last_active_descendant`).


## Window callbacks from inside an App update

Changed by the Quill project in 2026 after the `RefCell already borrowed`
errors in the Windows `platform.log` of Quill issue #1583. A platform can
call a window callback synchronously from inside an App update: Win32 sends
`WM_SIZE`, `WM_MOVE`, `WM_SHOWWINDOW` and `WM_ACTIVATE` before `ShowWindow`,
`SetForegroundWindow` and `SetWindowPos` return (Quill raises its main
window from a tray click, a link or a notification click, and moves
notification popups, inside updates), and AppKit sends `windowDidMove:` and
`windowDidResize:` from `setFrame:`. The callbacks could not borrow the App
there, so the window kept stale bounds, the frame went undrawn and the
modifier change from activation was dropped.

- `src/window/after_borrow.rs`: `now_or_after_app_borrow` runs a callback
  now, or as a foreground task once the App borrow on the stack has ended.
- `src/window.rs` (`Window::new`): the resize, move, display, visual
  viewport, insets, button layout, active status, visibility and hover
  callbacks go through it. The active status and hover callbacks carry their
  state, so they go through `latest_now_or_after_app_borrow`, which numbers
  their reports (`Reports`) and skips a deferred one that a later report
  overtook before it ran. The display callback uses `AsyncApp::try_update`
  (crate-private), which fails instead of panicking when the App was
  released, is borrowed (the task ran from a nested platform message loop;
  the change is logged, not re-deferred, so such a loop cannot spin on it)
  or is quitting. A frame request made while the App is borrowed keeps a
  forced render for the next frame and, once the borrow has ended, marks
  the window dirty and wakes its frame source; a wake made during the
  borrow would not last, because the platform draw path that asked (Windows'
  `draw_window`) parks and validates the window when the request returns
  without drawing. A `PlatformInput::ModifiersChanged`
  made while the App is borrowed is dispatched once the borrow ends, with the
  modifiers the platform window reports then; other input still has to be
  answered at once.
- `AppCell::is_borrowed` and `AsyncApp::app_is_borrowed` (crate-private).
- Test support: `TestAppContext::test_window` and `TestWindow` are public,
  so a test can call a window back from inside an update
  (`src/ui/link_inbox_reentry_tests.rs` in Quill), with
  `TestWindow::simulate_active_status_change` public and
  `TestWindow::simulate_hover_status_change` added.

## A click is one button's press and release

Added in 2026 for issue #1601. A press of one button followed by another
button's release completed a click with the first button: on Windows the
system move loop swallows the release of a left press on a caption, so the
next right click on the same element ran its left-click listeners (a right
click on the title bar's update button restarted Quill).
`src/elements/div.rs`: the click listener's mouse-up capture drops a pending
press of another button without a click (tested in Quill's
`src/ui/window_frame_tests.rs`). Test support:
`src/platform/test/window.rs` adds `TestWindow::hit_test_window_control`,
which runs the window's control-area hit test as Windows' `WM_NCHITTEST`
does, so a test can tell the caption from the client area.

## Touch events carry the platform's time

Added for Wayland touchscreens on slow devices. The touch gesture
recognizer timed velocity samples with `Instant::now()` when it handled an
event, so touch events that queued behind a long frame were handled in a
burst a few microseconds apart and a gentle swipe flung far.
`src/interactive.rs`: `TouchEvent::timestamp: Option<Instant>`, when the
platform recorded the touch (`None` when it does not say: then the time it
is handled, as before). `src/gestures.rs`: `TouchGestureRecognizer::handle_event`
uses it for every time it keeps. The Wayland backend (`gpui-platform-linux`) fills
it from `wl_touch` event times. Test:
`gestures::tests::platform_timestamps_set_velocity_over_handling_time`.

## A touch long press nobody claims is a right click on Linux and FreeBSD

Added for Wayland touchscreens. Quill's chat and message menus (forward,
select) open on a right mouse down, and nothing in Quill claims a
`LongPressEvent`, so a long press did nothing. `src/window.rs`:
on Linux and FreeBSD (both use `gpui-platform-linux`), an unclaimed long
press dispatches a right `MouseDownEvent` and `MouseUpEvent` where it
started (`Window::dispatch_long_press_right_click`) and is then resolved as
claimed, so lifting the finger is not also a tap, and its later moves and
release reach `LongPressEvent` listeners. macOS, Windows and the web are
unchanged. Tests in `window::tests`:
`unclaimed_long_press_is_a_right_click_where_it_started`,
`stale_default_prevention_still_right_clicks`,
`claimed_long_press_is_no_right_click`; `long_press_is_claimed_only_when_started_prevents_default`
and `stale_default_prevention_does_not_claim_long_press` expect the claim on
these platforms.

## wasm32 monotonic clock in input rate and interactive timing

Changed by the Quill project for the interactive WASM website demo
(`crates/quill-wasm-demo`). `src/input_rate.rs` and `src/interactive.rs`:
use `gpui_scheduler::Instant` (which wraps `web_time::Instant` on
`wasm32`) instead of `std::time::Instant` so `wasm32-unknown-unknown`
never panics on clock reads.

## Releasable CPU pixels on `RenderImage`

Added to avoid pinning 50 MB full-window wallpaper CPU buffers in memory once
uploaded to the GPU atlas:

- `src/assets.rs`: `RenderImage::new_releasable` wraps frames in a `Mutex` so
  [`RenderImage::release_pixels`] can drop the CPU pixels while keeping
  immutable `FrameMeta` (`size`, `delay`, `frame_count`) intact. Added
  `RenderImage::with_bytes`, crate-private `lock_pixels`, and unit test
  `assets::tests::releasable_render_image_keeps_metadata_after_release`.
- `src/window.rs`: `Window::paint_image` locks `data.lock_pixels()` across
  `sprite_atlas.get_or_insert_with` and returns an explicit `Err` when CPU
  pixels were already released on an atlas miss instead of panicking with
  `expect`.

## High-rate input bypasses the power-saver frame cap

Added in PR #1669 so touchpad scrolls (and their coast) keep the display's
refresh rate instead of being capped to 30 fps in power-saver mode:

- `src/frame_limit.rs` (new): `minimum_frame_interval`, extracted from
  `src/window.rs` so `scripts/test-frame-limit.sh` can build and run its unit
  tests standalone in CI. Drops `low_power_frame_interval` while
  `high_rate_input` is true; `thermal_frame_interval` still applies.
- `src/gpui.rs`: declares `mod frame_limit;`.
- `src/window.rs`: `minimum_frame_interval` delegates to
  `crate::frame_limit::minimum_frame_interval` and passes `high_rate_input` from
  the frame pacer.

## Flush dirty frame before mouse-down hit-testing

Changed by the Quill project in 2026:
`src/window.rs` (`Window::dispatch_event`): when the window was already dirty
before `last_input_modality` changed, flush `self.draw(cx).clear(cx)` before
calling `dispatch_mouse_event` on a `MouseDownEvent` (matching
`dispatch_key_event`), so clicks after a scroll, list recycle, layout shift or
state update hit-test the live layout instead of the previous frame.
`MouseMove`, `Scroll`, `MouseUp`, and dirtiness caused only by flipping
`last_input_modality` do not flush.

## A test window's control hit point

Test support: `TestWindow::set_window_control_hit_point` sets what
`window_control_hit_point` answers
(`src/platform/test/window.rs`), so Quill can test that its interface zoom
window forwards it (`src/ui/interface_zoom/tests.rs`).

## Pictures in place of text (emoji sets)

`src/text_system/pictures.rs` (new): an application global `TextPictures`
gives, for a line of text, stretches to paint as pictures. `paint_line` and
`paint_unordered_line` in `src/text_system/line.rs` skip those stretches'
glyphs and paint the picture centred on the space the glyphs take (nothing in
a fully transparent text colour, as a covered spoiler has), so layout,
measuring, truncation, selection and the text are unchanged.
`Window::without_text_pictures` (`src/window.rs`) turns it off for a subtree,
and (with `test-support`) `Window::painted_images_at` lets tests see where a frame
painted each image.
Lines painted from a bare `LineLayout` (no text) are not touched.

A picture is never wider than the room of the glyphs it replaces. Also in
`line.rs`, with or without pictures: a colour emoji glyph is not painted in a
fully transparent text colour (it takes no colour, so a covered spoiler showed
it). With `test-support`, `Window::painted_emoji_at` lists the emoji glyphs a
frame painted.

## A ripple in place of the active style

`src/elements/press.rs` (new): `StatefulInteractiveElement::press_ripple` has an element
show a wave that starts at the pointer, is cut to the element's corners, and fades once the
element is let go. From the keyboard it starts in the middle. The wave is one stage
(`Wave`) in the element's state; the element asks for the next frame only while it moves,
so a wave that is done, or one waiting under a held button, costs no frame. With reduced
motion there is none and the active style is drawn as ever. `track_press` shares the press
with another element that draws the same thing a second time.

`src/elements/div.rs`: the two builders, `Interactivity::press_of`, `paint_ripple` and
`paint_press_listeners`, and one more condition where the active style is applied. An
element with neither builder takes the same path as before.

## A released focus is told apart from a blur

`Window::focus_was_released` (`src/window.rs`; `release_dropped_focus_handles`
in `src/app.rs` marks the windows it blurs): nothing has the focus because the
focused handle was released. Upstream blurs the window then, which a
focus-lost listener cannot tell from a blur on purpose. Quill's keyboard
home moves the keyboard after the first and leaves the second (issue 1765,
`src/ui/keyboard_home.rs`; tests `src/ui/account_focus_tests.rs`).

## A font family on part of a run

`src/elements/text.rs`: `StyledText::apply_font_family_overrides` cuts a run
where a range starts or ends inside it, and is public. Upstream changes only
runs that lie wholly inside a range, so inline code with no highlight of its
own (`message.code.fill: none`) stayed in the text font. Quill's measurement
and bidi lines call the same function.

## No line break inside a link

`src/text_system/line_wrapper.rs`: `LineWrapper::break_indices` offers no
break inside an unbroken stretch that holds `://` or starts with a domain name,
in any script; Chinese and Japanese characters end it. The domain is read
without the punctuation around it and without a port.
Upstream breaks after `https://`, and the room Quill keeps for a message's
time is glued to the word before it, so a link that fitted was cut in two.
A link longer than a line breaks where the line ends.

## `aria_active_descendant_for` for non-ancestor focus owners

Added by the Quill project in 2026 so comboboxes whose options live in a sibling list or deferred overlay (such as
the sidebar global search input and `#search-results`) can report an active
descendant while keyboard focus stays on their dedicated owner handle:

- `src/elements/div.rs`: `StatefulInteractiveElement::aria_active_descendant_for(&FocusHandle)`
  and `Interactivity::active_descendant_focus: Option<ActiveDescendantFocus>`
  (replacing `report_active_descendant_focus: bool`). During
  `Interactivity::prepaint`, `ActiveDescendantFocus::Owner(FocusId)` checks
  `owner.is_focused(window)` and calls `A11y::set_active_descendant_for_owner`.
- `src/window/a11y.rs`: `A11y::set_active_descendant_for_owner` preserves the
  `node_is_focused`, `has_node`, and single-claim-per-frame guards and records
  `FocusClaim::ActiveDescendant` so `A11y::replay` keeps the claim across cached
  view frames.

Tests: `src/ui/search_ui/a11y_tests.rs`.

## File drags count as pointer input

`src/window.rs`, `dispatch_event`: `FileDrop` `Entered`, `Pending` and
`Submit` set the input modality to `Mouse`. A window sees no mouse move
while a file is dragged in from another app, so after a key press the
modality stayed `Keyboard`, no hitbox was hovered and the drop reached no
`on_drop`.

Test: `a_file_dropped_right_after_a_key_press_still_lands` in
`src/ui/chat_list/drop_topic_tests.rs`.

## Subtree tab-stop suppression (`skip_tab_stops`)

Added by the Quill project in 2026 so unfocused message rows and hover-only
corner buttons stay out of the keyboard `Tab` cycle without mutating shared
`FocusHandle`s or patching every inner widget:

- `src/tab_stop.rs`: `TabStopMap::skip_depth`, `TabStopOperation::{SkipStart,
  SkipEnd}` (replayed in `TabStopMap::replay` for cached views), and
  `TabStopMap::{begin_skip, end_skip}`. `TabStopMap::insert` still inserts the
  handle into `by_id` and records `tab_stop: focus_handle.tab_stop &&
  self.skip_depth == 0`, so `Tab` from a mouse-clicked control inside a
  suppressed subtree still continues from its document position.
- `src/elements/div.rs`: `InteractiveElement::skip_tab_stops(bool)` and
  `Interactivity::skip_tab_stops`, calling `TabStopMap::{begin_skip, end_skip}`
  in `Interactivity::paint` around `window.with_tab_group(...)`.

Tests: `src/ui/history_a11y_tests.rs`.
