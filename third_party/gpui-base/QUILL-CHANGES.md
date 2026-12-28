# Changes made by the Quill project

This directory is gpui-base 1.1.0 from crates.io (Apache-2.0,
`LICENSE-APACHE`), used through `[patch.crates-io]` in Quill's
`Cargo.toml`. The commit `2ec7603d5af8af97687a0115aae038096b0414bd`
("Vendor the unmodified gpui-base 1.1.0 registry copy of gpui-base") added the
unmodified registry copy (without the registry's `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.toml.orig` and `Cargo.lock`), so
`git diff 2ec7603d5af8af97687a0115aae038096b0414bd -- third_party/gpui-base`
shows every change. (The patch was first made on 0.7.0, vendored in `eb465597`,
carried to 0.7.1 in `docs/decisions/codex-gpui-kit-0.7.1.md`, to 0.7.3 in
`docs/decisions/gpui-kit-0-7-3.md` and to 0.8.0 in
`docs/decisions/gpui-kit-0-8-0.md`, to 0.8.1 in `docs/decisions/gpui-kit-0-8-1.md`, to 0.11.0 in
`docs/decisions/gpui-kit-0-11-0.md`, to 0.12.0 in `docs/decisions/gpui-kit-0-12-0.md`, to 0.13.0 in
`docs/decisions/gpui-kit-0-13-0.md`, to 1.0.0 in `docs/decisions/gpui-kit-1-0-0.md`, and to 1.1.0 in `docs/decisions/gpui-kit-1-1-0.md`.)

1.1.0 note (`docs/decisions/gpui-kit-1-1-0.md`):

- Left out of upstream 1.1.0: incremental budgeted wrapping after a wrap-width
  change (#4920: `begin_wrap_width`, `has_stale_rows`, `wrap_stale_rows`,
  `LineItem::generation`, `wrap_for_frame`, `ScrollAnchor` and its three tests
  in `input/base/element.rs`). Upstream builds it on `valid_widths: WidthRange`,
  which Quill omits in favor of `row_wrap.rs` and `LineWindow` (same precedent
  as #4348).
- Removed upstream's new `benches/selection.rs` alongside `benches/{motion,text_view_scroll}.rs`
  and bench dev-dependencies; kept `rustc-hash = "2"` and upgraded `ashpd` to
  `0.14` (#4931) while keeping Quill's `any(target_os = "linux", target_os = "freebsd")`
  target predicate.
- `input/base/state.rs`: upstream #4889 and #4896 added `ctrl-insert` (`Copy`),
  `shift-insert` (`Paste`), and `shift-delete` (`Cut`) outside macOS, but
  registered `ctrl-insert` after `ctrl-c` and `shift-insert` after `ctrl-v`,
  which made `highest_precedence_binding_for_action` display `Ctrl+Insert` /
  `Shift+Insert` in menus. Quill keeps `ctrl-insert` before `ctrl-c` and
  `shift-insert` before `ctrl-v` (dropping the duplicate `shift-insert`
  binding). PR #1671's direct right-press context menu and removal of
  `is_in_deferred_context` stay rebased alongside upstream's #4823/#4828/#4878
  `on_blur` fixes.
- `input/editor/display_map/{inline_line,mod}.rs`: kept Quill's `Content::Bidi`
  and visual-step helpers alongside upstream's `bidi_caret::BidiCaretMap` on
  `Content::Text` (#4792).
- `text_boundary.rs` and `text_selection.rs`: adopted upstream's
  `offset_beside_text` (#4825), CRLF stripping in `line_range_at` (#4900),
  `is_word_character` helpers for `offset_beside_text` (#4899),
  `TripleClickSelection::Rows` (#4882), and `pub fn in_paint_order` (#4806),
  ported onto Quill's UAX #29 word boundaries and `RunGeometry`.
- `motion/reveal.rs`: kept upstream's `progress == 0.0` early return (#4851)
  with Quill's `ContentMask::rect`.
- `scroll_bounce.rs`: kept `WheelGlider` before upstream's #4909 `wheel_pixels`
  / `precise` handling.
- `slider.rs`: kept `SliderState::label` fallback alongside upstream's
  `accessibility_id` (#4937).
- Documented previously unenumerated patches: `src/number_input.rs`
  (`open_window_sync` in the stepper unit test), `src/input/base/blink_cursor.rs`
  (`BlinkCursor::is_blinking`), and `ContentMask::rect` in
  `src/motion/reveal.rs`, `src/scrollable_mask.rs`, `src/text/text_view.rs`,
  and `src/virtual_list.rs`.

1.0.0 note (`docs/decisions/gpui-kit-1-0-0.md`): 283 hunks of the 0.13.0
patch: 264 applied verbatim, 8 ported, the 9 file removals kept (`benches/`
and the `text_wrapper/` width-cache submodules), 2 dropped.

- Dropped, upstream absorbed (2 hunks): `src/text/inline.rs` and the
  `tab_stops.rs` test built glyphs with `ShapedGlyphs::from_vec`; upstream
  collects them, through gpui 0.3.0's `impl FromIterator<ShapedGlyph> for
  ShapedGlyphs` (`src/text_system/line_layout.rs`).
- Left out of upstream 1.0.0: the windowed shaping of long monospace lines
  (#4348: `display_map/cell_index.rs`, `base/long_lines.rs`,
  `InputLine::windowed`, `InlineFragment::cells`, `text_window` and its
  tests). Quill's `LineWindow` and `row_wrap.rs` already lay out only the
  rows near the viewport, as when 0.11.0's unshaped rows were left out.
- `display_map/text_wrapper.rs` stays on `row_wrap.rs`. Upstream's batched
  multi-cursor wrap (`update_batch`, `adjust_inline_metrics_batch`) is
  implemented on it: a batch wraps again as one edit from the first edit's
  start to the last edit's end.
- `input/base/state.rs`, `replay_history`: upstream replays a multi-line
  undo in one batch. A replay with formatting spans (`text_spans`, or a
  change that carries spans) takes Quill's change-by-change path, which
  moves the spans with each change; other multi-line replays take
  upstream's batch, which also clears `value_memo`.
- `text_selection.rs`: upstream projects a drag over `TextLayout` runs by
  walking wrapped rows (#4423). Runs with a Quill `RunGeometry` (bidi
  paragraphs) keep the per-character walk (`selection_range_for_geometry`,
  `point_in_selection_band`); `RunGeometry for TextLayout` measures its rows
  with upstream's `rows_extent_for_lines`.
- `text_boundary.rs` keeps UAX #29 words; upstream's Hangul, Greek and
  Devanagari double-click tests are added and pass on it. `movement.rs`
  keeps visual arrow steps, so upstream's per-line `arrows_mirrored` stays
  out.
- `scroll_bounce.rs`: a wheel notch still glides (`WheelGlider`) before
  upstream's new `precise` check; upstream's focus reveal (#4759) and
  wheel chaining are kept. `overscroll.rs` keeps both upstream's
  `is_dragging` / `interrupt_drag` and Quill's `is_held`.
- `undo_manager.rs` takes upstream's `web_time::Instant`; `display_map.rs`
  and `wrap_map.rs` keep both upstream's `on_text_changed_batch` and Quill's
  span-font staging; the dev-dependency on `gpui` is the official 0.3.0.

New in the 1.0.0 bump (Quill's own, not ports of the 0.13.0 patch):

- `src/tabs.rs`: when a tab list's Tab stop moves (every tab switch), 1.0
  refreshes the whole window on the next frame so the tabs pick up the
  flag. Quill notifies only the view that draws the tab list
  (`window.current_view()`), so a folder switch does not redraw every
  cached view.
- `src/radio.rs`, `src/tabs.rs` (`set_position`) and
  `src/questionnaire/control.rs`: 1.0 converts the 1-based position to
  AccessKit's 0-based value itself. Quill's `gpui` converts in
  `aria_position_in_set` (which gpui-component's lists, menus, carousel and
  stepper rely on), so these pass the 1-based position and each value is
  converted once.
- `src/root.rs` (`_unfocused_tab`) and `src/reveal_tab_focus.rs`
  (`observe_navigation`): both keystroke hooks remember the window Root was
  made in and ignore other windows. Quill's GPU reset reopens a window
  around the kept Root (`Window::take_over`) under a new id, so they compare
  through `App::replacing_window_id` (Quill's gpui) and keep answering in
  the replacement: `replacing_window_id` maps the id Root was made in to
  the window that took it over (or to itself), so the replacement matches
  and any other window still does not. Covered by
  `tab_with_nothing_focused_still_moves_focus_after_a_reset` and
  `tab_scrolls_the_focused_control_into_view_after_a_take_over`
  (`src/ui/startup_failure/device_loss_tests.rs`).
- Tests: upstream's wheel-chaining tests (`virtual_list`, the textarea and
  text view ones) step the wheel glide's frames; the mixed-direction half of
  `test_rtl_layout_keeps_arrows_logical_in_ltr_runs` is left out (Quill's
  carets step visually).
- `src/input/base/movement.rs` and `src/input/base/state.rs`: added
  `page_step_lines`, set `reach_document_edge = true` with a
  `last_layout == None` edge fallback on `MovePageUp` / `MovePageDown` (so
  single-line drafts and first/last rows in a textarea reach `0` or
  `text.len()` on page navigation), and bound `shift-pageup` /
  `shift-pagedown` to `SelectPageUp` / `SelectPageDown` on `Input` (`CONTEXT`).

0.13.0 note: drops Quill's macOS `ctrl-f`/`ctrl-b`/`ctrl-h`/`ctrl-k` patch in
`src/input/base/state.rs` (upstreamed in gpui-kit #4355), keeping `ctrl-n`/`ctrl-p`/`ctrl-d`
and FreeBSD bindings plus `0.13.0`'s `undo_group_interval`. `src/text_boundary.rs`
keeps UAX #29 word segmentation (`צה"ל`, `ג'ירפה`, `don't`, ZWNJ), `is_detachable_point`,
and `RTL_WORD_CASES`, adopting `0.13.0`'s end-of-text fallback in `word_range_at`;
`src/text/selection.rs` continues delegating to `text_boundary::word_range_from_chars`.
`src/input/base/element.rs` keeps `LineWindow` / `laid_out_paragraph` / `layout_bidi_row`
/ `wrapped_indent` integrated with `0.13.0` inlay hints; `src/scroll_bounce.rs` and
`src/virtual_list.rs` keep `0.13.0`'s `ScrollKey` / `paint_scroll_claim` scroll
ownership alongside `WheelGlider`; `benches/` is removed with bench dev-deps.

0.12.0 note: upstream places rows by walking down from the first visible
row, with spacer rows between lines (`LastLayout::spacers`, `row_extents`,
`row_at`), and added ghost lines, a gutter on either side (`text_origin_x`,
`gutter_side`), `hit_test` and `row_bounds`, decoration font spans
(`FontSpan`), a `DisplayMap` version and spell checking
(`misspellings_shown`). Quill's engine takes the walk: a line's height is
still `LineLayout::size(line_height)` (every row, laid out or not), and rows
sit at `line_top + row_top(row)`. The decoration font spans are wrapped
together with the formatting spans' (`effective_fonts`, with the formatting
change winning where both cover a byte), through one row rewrap
(`rewrap_rows_of`). Quill's `caret_bounds` and `range_to_rects` measure from
`text_origin_x`. The highlights compose formatting spans, then decoration
layers, then misspelled words. `benches/` is removed with its dev-dependencies.

0.11.0 note: upstream moved the input to a new row model (`f64` scrolling,
rows placed by `local_row_y` and aligned one by one by `LineLayout::row_x`)
and added its own long-line work: rows far from the viewport left
unshaped (`InputLine::unshaped`), natural alignment (`start_align`) and
width caches (`char_widths`, monospace detection, `measurements`,
`wrap_width`). Quill's engine sits on the new row model: a right-to-left
paragraph aligns its rows to the right edge (`align_lines` in
`element.rs`), rows a long line leaves out count toward row offsets
(`LineLayout::row_count`), and the caret clamp, bidi rows, formatting
spans, `row_wrap.rs` and the `LineWindow` layout stay. Upstream's
unshaped rows, natural alignment and width caches are left out (and their
`text_wrapper/` submodules and benches removed), since `LineWindow`, the
bidi direction and `row_wrap.rs` cover the same ground. Upstream's
single-pass line walk (`LinesFrom`), `RunIndex`, `prepare_wrap_width` and
`f64` scroll are kept. `start_align`'s test became
`a_right_aligned_paragraph_aligns_each_row_by_its_own_width`.

The Quill project changed it in 2026 to add bidirectional text support to the
input engine:

- Added `src/input/bidi_paragraph.rs` and `src/input/editor/display_map/bidi.rs`.
- Modified `Cargo.toml` (adds the `unicode-bidi` and `unicode-bidi-mirroring`
  dependencies), `src/lib.rs`, `src/text_selection.rs`, `src/input/mod.rs`,
  `src/input/base/{element,movement,state}.rs` and
  `src/input/editor/display_map/{inline_line,mod,text_wrapper}.rs`.

In `src/input/base/element.rs`, upstream applies the horizontal scroll offset to
every caret after layout and clamps carets of right-aligned text to the right
edge; the patch adds a per-caret `rtl` flag (`CursorRenderInfo::rtl`) so a
caret on a right-to-left paragraph gets the same clamp.

Each changed file starts with a comment saying so. The changes are licensed
under Apache-2.0, like the rest of the crate. Background:
`docs/decisions/codex-rtl-composer.md`.

`fragment_extent` (in `display_map/bidi.rs`) uses the advance of the rightmost
character only for a glyph that starts at or past the reported width. A letter
at the start of an Arabic or Persian word is drawn in a narrower contextual
form, so its own advance overstated the fragment and right-aligned rows sat a
few pixels in from the edge. `BidiParagraph` no longer stores the unused
`wrap_width`.

## Formatting spans and inline tokens in right-to-left text

Added in 2026 for the formatted composer field
(`docs/decisions/codex-composer-input.md`):

- `src/input/base/text_spans.rs` (new): formatting spans, named tags over
  UTF-8 byte ranges (`TextSpan`), kept as part of the document of an `Input`
  or `Textarea`. Edits move them (text typed inside a span joins it, text
  typed at its end continues it over letters and digits only, as Telegram
  Desktop's `InputField` does), undo and redo restore them (each change
  records a before/after snapshot), and `InputContent` carries them
  (`with_span`, `spans`). New API on `InputState` and `TextareaState`:
  `spans`, `set_spans` (one undo step), `set_typing_spans` /
  `typing_spans` (the tags the next typed text gets),
  `replace_range_with_content` (text, tokens and spans as one undo step) and
  `set_span_styler` (how a tag is drawn: a `HighlightStyle` plus an optional
  font family). Copy and cut put the spans and tokens of a single selection on
  the clipboard as JSON metadata; paste restores them when the clipboard text
  still matches.
- The wrapper measures a line that holds spans with their fonts, so bold text
  wraps where it is drawn (`text_wrapper.rs`: `styled_wrap_boundaries`,
  `set_span_fonts`); lines without spans keep the old path.
- Inline tokens in a paragraph with right-to-left text take the bidi path:
  each visual run is cut at its tokens and a token is an object of its
  measured width in the run's visual order (`element.rs`:
  `layout_bidi_token_row`; `inline_line.rs`: a bidi row's shaped lines are
  optional). Tokens are placed at the left edge of their own box
  (`LineLayout::object_position`), which in a right-to-left run is not where
  the caret of their start offset is. Token rows paint backgrounds now.
- Modified: `src/input/mod.rs`, `src/input/base/{change,element,inline_tokens,state,undo_manager}.rs`,
  `src/input/editor/display_map/{display_map,inline_line,mod,text_wrapper,wrap_map}.rs`.
  Inputs without spans or tokens take the unchanged code paths.

## Tooltips hide when the pointer leaves

`src/tooltip.rs`: `TooltipOverlay::request_hide` clears the tooltip at once
instead of after the grace period (`TooltipDefaults::grace_period`, 300 ms by
default since 0.7.3), which left it on screen after the pointer moved off (or
a scroll carried the trigger away). The grace period still keeps the
"recently shown" state, so a neighbouring trigger shows its tooltip without
the show delay. The doc comments of `TooltipDefaults::with_grace_period` and
`grace_period` say so.

## Slider labels

`src/slider.rs`: `SliderState::label` stores an accessible name, and `Slider`
sets it as the root's `aria_label`. The kit `Slider` and composed sliders
both render through the base `Slider` from the same state, so a label set
where the state is built names either one. Quill uses it for the video
player's "Seek" and "Volume" sliders (`docs/decisions/video-player-controls.md`).
0.8.0 adds `Slider::accessibility_label` on the element (#3494). That label
wins when both are set; the state's label is the fallback, so a slider
drawn in several places keeps its name without repeating it at each one.

## Text style accessor

`InputState::text_style` (through `DisplayMap`, `WrapMap` and `TextWrapper`)
returns the font and size the input lays its text out with. Quill's inline bot
hint is drawn over the field and uses it, so the hint follows the field's own
style (`docs/decisions/composer-gaps-2.md`).

## Scroll bounce reports its displacement

`src/scroll_bounce.rs`, `src/overscroll.rs`, `src/lib.rs`:
`ScrollBounce::displacement(Rc<Cell<ScrollBounceDisplacement>>)` writes the
edge's offset and whether a finger still holds it, once per prepaint. The
wrapper keeps the stretch private, so Quill's chat list could not tell a pull
(a drag past the top, which expands the stories strip) from a fling that
throws the edge. Nothing else changes: the offset the list is drawn at and
the physics are untouched. Background:
`docs/decisions/elastic-chat-list.md`.

`ScrollBounceMotion::with_max_throw` caps how far a fling throws the edge
while `max_stretch` still bounds a finger's pull. Quill's chat list lets a
finger pull the top 96 px (to open the stories strip) but a fling throws it
no farther than a normal bounce.

## Element wrappers forward the accessibility tag

Added in 2026 for Agent access's UI driver. GPUI's `Element::a11y_tag`
(a Quill addition to `gpui-pre`, see its `QUILL-CHANGES.md`) is forwarded
by the wrappers that forward `a11y_role`: `test_support.rs`,
`focus_trap.rs` and `a11y_disabled.rs`. Without it a tagged `div` that
passes through `.test_support()` or a focus trap lost its tag.

## Cocoa Ctrl text keys on macOS

`src/input/base/state.rs`: the input binds the rest of macOS's standard
Ctrl text keys next to the existing Ctrl+A / Ctrl+E: Ctrl+F / B / N / P move
the caret, Ctrl+D deletes forward, Ctrl+H deletes back, Ctrl+K deletes to the
end of the line. GPUI hands a key to AppKit's text system only when no
binding matches, and then drops the command, so a field had none of these
unless the keymap names them. Background:
`docs/decisions/native-macos-shortcuts.md`.

## The caret blinks in an active window only

`src/input/base/state.rs`: a field focused while its window was inactive
(the window in the background, or never made key) started the caret's
blink. Deactivating a window stops it (the blur handler), but nothing
stopped one started after that. An inactive window never draws the caret
(`show_cursor`), yet each blink notified the view, so the window drew two
invisible frames a second for as long as it stayed in the background.
That kept the display link from going idle, so the idle release of its
drawables never ran (one window-sized drawable, about 20 MB, held for
nothing). `focus` and the focus handler now start the blink only in an
active window; activating the window starts it as before.

The input tests' window (`InputView::build_with`) is activated, as a real
window that takes a click or a key is, and the two tests that timed the
blink after a focus wait for the focus handler's restart.

The blur handler returns early while the code editor's completion or
code-action menu is open, so the menu keeps the field looking focused
(`show_cursor`). That left the blink running in two cases: the window
deactivated with the menu open (the background window repainted twice a
second until it was activated again), and the menu closed on a field that
had lost its focus under it (the field repainted twice a second for good,
with no caret drawn). The input's paint (`src/input/base/element.rs`,
`InputBaseState::sync_blink`) now keeps the blink running exactly while the
caret can show in the window painting the field (`caret_can_show`: focused
there or under its menu, and the window active): it stops a blink that shows
nothing and starts one no listener started. The paint, not a listener,
because a field can be drawn in another window than the one it was made in
(Quill's call window draws a message field the main window made), and the
focus and activation listeners watch the window it was made in: stopping
from them left such a field's caret hidden when its window came back. Only
the window that started a blink (`blink_window`) stops it, so a field
painted in two windows can't have them take turns. Background:
`docs/decisions/idle-inactive-redraw.md`.

## The scrollbar keeps the app's clock

`src/scrollbar.rs`: the bar shows on a scroll and hides `DEFAULT_IDLE`
later. It read the wall clock (`Instant::now()`) while its idle timer waited
on the executor's timer. Under the test clock the timer's two seconds pass
in a few real milliseconds, the wall clock said the idle was not over, and
the timer was armed again, a redraw each time, until two seconds of real
time had passed: a test counting a window's frames counted those, more on a
faster machine. Every time the bar reads now comes from
`cx.background_executor().now()`, which is the wall clock outside tests.

## A laid-out paragraph keeps no vector slack

`src/input/bidi_paragraph.rs`: Quill caches laid-out paragraphs
(`docs/decisions/paragraph-cache-widths.md`), so `BidiParagraph` no longer
keeps space it does not use. `shape_row` sizes a row's fragment and shaped
line vectors for its runs instead of letting them double (a slot is 136
bytes), and `layout_unchecked` drops the slack of its row vector (208 bytes
a row). Each run's `ShapedLine` keeps its text, which `ShapedLine::cursor`
and `split_at` read. What is drawn and measured is unchanged.

`BidiParagraph::heap_size` (and `InputLine::heap_size` under it) counts
about how many bytes a laid-out paragraph holds on the heap, from its rows,
runs, shaped lines, glyphs, clusters and text, so Quill's cache keeps
laid-out text to a budget of bytes rather than a count of paragraphs.

## A long line costs in proportion to the edit

A keystroke on a 100 KB line wrapped the whole line through the shaper, then
shaped and painted every row, every frame. `docs/decisions/long-text.md` has
the numbers.

- Added `src/input/editor/display_map/row_wrap.rs`. A row is a pure function of
  where it starts and the text after it, so an edit wraps again from just
  before itself and stops at the first row start the old wrap shares
  (`Resume`). Each row works in a window of text seeded by summed character
  widths and shapes only to settle the last few characters. A line of
  `LONG_LINE` bytes or more, or any line of a text of `LONG_TEXT` bytes or
  more, trusts the sum and shapes nothing. `TextWrapper::update` wraps every
  line again when an edit takes the text across `LONG_TEXT`.
- `src/input/editor/display_map/text_wrapper.rs`: `TextWrapper::update` goes
  through `wrap_rows` for every line, so tokens, spans and tabs share one path.
  The `LineFragment` token path, the plain path and the `WrappingIndent::None`
  second pass are gone. `LineLayout` can hold only some rows of a line
  (`OmittedRows`); offsets and positions stay relative to the whole line.
- `src/input/base/element.rs`: `layout_lines` and `layout_token_lines` shape a
  long line's rows near the viewport (`LineItem::window`) in an input with no
  gutter. When the caret scrolls the viewport past those rows, prepaint lays out
  the rows it landed on in the same frame.
- `src/input/editor/display_map/bidi.rs`: `starts_rtl` and
  `Paragraph::analyze_part` give the laid-out part of a long line the base
  direction of the whole line.
- `src/input/base/movement.rs`, `src/input/base/state.rs`: an arrow key on a
  caret outside the laid-out rows steps logically, and a pointer over those rows
  resolves on the nearest laid-out row.

## Reading the value costs one copy per edit

A keystroke on a 1 MB rich draft read `value()` about ten times, and each read
copied the rope (sweep item X02).

- `src/input/base/state.rs`: `value()` keeps its string in `value_memo` until
  the next edit takes it. Every write to `text` clears it, and a debug assert in
  `value()` compares the two.

0.9.0 note (`docs/decisions/gpui-kit-0-9-0.md`): `text_wrapper.rs` stays on
Quill's `row_wrap.rs`. Upstream's width-range cache for live resize
(`text_wrapper/measurements.rs`, `wrap_width.rs`) solves the same problem on the
algorithm Quill replaced, so those files are removed. `BlinkCursor::is_blinking`
reads upstream's `last_activity` where it read `epoch`.

## Tests that run (RTL sweep)

Changed by the Quill project in 2026 (`docs/decisions/rtl-sweep.md`): the crate
is a member of Quill's workspace so `cargo test -p gpui-base --features
test-support --lib` runs, in CI on every OS. `Cargo.toml` drops the
dev-dependencies only the benches used (`criterion`, `gpui-fast`,
`gpui-fast-platform`, `gpui-pre-reqwest-client`) and the two `[[bench]]`
targets, whose files are removed. `row_wrap.rs` tests pass `wrap_rows` its
`long_text` argument. `src/input/base/movement.rs`: before a line is laid out,
the arrow keys step by the paragraph's own direction (read from its text), so
Right in a Hebrew paragraph moves toward its start as it does once drawn;
`test_rtl_arrow_keys_move_visually` checks it with no layout. The Quill-modified
files are formatted with `cargo fmt`.

Second RTL round (Quill project, 2026-11-22): `input/base/state.rs` Backspace
after a Hebrew or Arabic point removes only that point
(`text_boundary::is_detachable_point`); `display_map/bidi.rs` shapes Hebrew or
Arabic letters at an even level (a left-to-right override) one grapheme at a
time, so the platform cannot reorder them; `input/bidi_paragraph.rs` adds
`BidiParagraph::row_shapes` (each row's width and direction).

## Rounded content masks

Changed by the Quill project in 2026
(`docs/decisions/rounded-content-masks.md`): gpui-pre's `ContentMask` gained
a rounded part, so the masks built here are made with `ContentMask::rect`
instead of a struct literal. Nothing else changes.

## Mouse wheel notches glide

Added in 2026 with gpui-pre's `WheelGlider` (`docs/decisions/smooth-wheel-scroll.md`).

- `src/scrollbar.rs`: `ScrollbarHandle::wheel_glider` (default `None`) and
  `set_glide_offset` (default `set_offset`), implemented for `ScrollHandle`,
  `UniformListScrollHandle` and `ListState`; `src/virtual_list.rs` for
  `VirtualListScrollHandle`.
- `src/scroll_bounce.rs`: the wheel-owning listener hands a gliding notch
  (`gpui::wheel_notch_glides`) to the handle's glider instead of moving by
  the whole notch. Each frame step clamps to the range, writes with
  `set_glide_offset`, notifies and runs `on_scroll`, so the history and the
  chat list see every step as they saw the one jump. The overscroll is still
  reset at once, and pixel input still bounces and stops a glide through
  `set_offset`. Tests that assumed the jump step the glide's frames:
  `ordinary_mouse_wheel_keeps_the_shared_viewport_undisplaced`,
  `wheel_scrolling_interrupts_the_shared_return`, the `wheel` helper of
  the `scrollable_mask` tests, and `virtual_list::tests::wheel_over_list`.

## FreeBSD support

Added in PR #1552: `Cargo.toml` enables `ashpd` on `target_os = "freebsd"`
alongside Linux, `src/reduce_motion.rs` reads the portal setting on FreeBSD,
and `src/input/base/state.rs` (including its keybinding tests) shares Linux's
non-macOS word/block-selection bindings on FreeBSD.

## Shift+Insert pastes

Changed by the Quill project in 2026
(`docs/decisions/feat-shift-insert-paste.md`): `input/base/state.rs` binds
`shift-insert` to `Paste` everywhere but macOS, registered before `ctrl-v` so
menus continue to show `Ctrl+V`; `input/base/text_spans.rs` tests both the
binding and the displayed shortcut.

## Open input context menus on right-down and inside deferred popovers

Changed by the Quill project in 2026 (`src/input/base/state.rs`):
- `handle_right_click_menu`: removed the overbroad
  `GlobalState::is_in_deferred_context` early return that dropped the first
  right-click on an input whenever any `Popover`, `DropdownMenu`, `Select`,
  `Combobox`, or `list_popup` was open.
- `on_mouse_down` / `on_mouse_up`: removed `pending_context_menu` and call
  `handle_right_click_menu` directly on `MouseButton::Right` press so slight
  pointer drift between down and up (or a mismatched button release) cannot drop
  the input context menu, matching `ContextMenu` and macOS behavior.

## A selection never cuts a visible character

Changed by the Quill project in 2026 for Quill issue #1705. A drag tested each
code point's place, so it could stop between the two halves of a flag (and the
same for skin tones, joined emoji, keycaps and combining marks).
`src/text_selection.rs` now walks grapheme clusters, takes each by its middle
(Telegram Desktop selects an emoji as one symbol, lib_ui
`ui/text/text_renderer.cpp`), and grows every projected range to cluster
boundaries, so the highlight and the copied text are the same whole characters.
In the input field, the offset under the pointer and the one an up or down move
lands on go down to a cluster boundary too (`grapheme_floor`); arrows,
Backspace and Delete already stepped by clusters. `TextView`'s own projection
(`src/text/inline.rs`) grows its range the same way, for a row that wraps
inside a character.

## Tab focus callback and `set_position` logical ordering

Changed by the Quill project in 2026 (`src/tabs.rs`):
- Adds `Tabs::on_focus_tab`, invoked with a tab's zero-based logical index when
  non-pointer focus arrives (`Tab`/`Shift+Tab`, arrows/`Home`/`End`, or
  AccessKit `Action::Focus`), excluding pointer presses (`Left`/`Right`/`Middle`)
  so scrolling tab bars and rails reveal off-screen tabs on keyboard and screen-
  reader focus without snapping on pointer clicks or context-menu right-clicks.
  Non-left mouse presses on `Tab` call `window.prevent_default()` without
  stopping propagation so `Div`'s automatic focus listener does not focus the
  tab while context-menu listeners still receive the press.
- When every `Tab` in a `Tabs` list declares `set_position`, `TabListScope`
  sorts the registered entries by `position_in_set` during `request_layout` so
  arrow keys, `Home`/`End`, fallback tab-stop selection, and `on_focus_tab`
  indices stay in logical order even when DOM children are reversed for RTL
  scrolling.

## Where a selection and a row end

For link preview cards cut to a few lines. `TextSelectionSnapshot::is_select_all`
says a select all made the selection, so its end points are not where a
pointer went. `BidiParagraph::row_range` gives the text of one wrapped row.

## A scrollbar whose thumb alone takes a press

Changed by the Quill project in 2026 (`src/scrollbar.rs`). Quill lays bars
over lists whose rows and buttons reach the edge, and the track took every
press in its strip and jumped the list. `Scrollbar::thumb_press_only(true)`
lets a press beside the thumb through to what is under it, and sets the arrow
cursor over a shown thumb only. Off by default: other bars behave as before.
