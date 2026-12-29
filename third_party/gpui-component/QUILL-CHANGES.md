# Changes made by the Quill project

This directory is gpui-component 1.2.0 from crates.io (Apache-2.0,
`LICENSE-APACHE`), used through `[patch.crates-io]` in Quill's
`Cargo.toml`. The commit `2ade95494d62437db03c98d2dcf105e34f35f5ea`
("Vendor the unmodified gpui-component 1.2.0 registry copy of gpui-component") added the
unmodified registry copy (without the registry's `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.toml.orig` and `Cargo.lock`), so
`git diff 2ade95494d62437db03c98d2dcf105e34f35f5ea -- third_party/gpui-component`
shows every change. (First vendored at 0.7.3 in `255bf944`; carried to 0.8.0 in
`docs/decisions/gpui-kit-0-8-0.md`, to 0.8.1 in `docs/decisions/gpui-kit-0-8-1.md`,
to 0.10.0 in `docs/decisions/gpui-kit-0-10-0.md`, to 0.11.0 in
`docs/decisions/gpui-kit-0-11-0.md`, where the patch applied unchanged, to
0.12.0 in `docs/decisions/gpui-kit-0-12-0.md`, to 0.13.0 in
`docs/decisions/gpui-kit-0-13-0.md`, to 1.0.0 in `docs/decisions/gpui-kit-1-0-0.md`,
to 1.1.0 in `docs/decisions/gpui-kit-1-1-0.md`, and to 1.2.0 in
`docs/decisions/gpui-kit-1-2-0.md`.)

1.2.0 note (`docs/decisions/gpui-kit-1-2-0.md`): every patch group is kept.

- `src/root.rs`: 1.2.0 puts the window's id in `DialogId` and compares a window
  handle in the new Escape hook that hides a tooltip. Both compare through
  `App::replacing_window_id`, so they still answer after a GPU reset
  (`Window::take_over`). Covered by
  `a_reset_keeps_the_open_chat_the_dialog_and_the_session`
  (`src/ui/startup_failure/device_loss_tests.rs`). The per-render
  `dismiss_removed_tooltip` is gone upstream (#5171).
- `src/menu/app_menu_bar.rs`: stays Quill's `MenuBarStage`. Upstream's own
  keyboard bar (#5239) covers part of the same ground, and its workaround for an
  Alt held for the mouse is not needed: Quill's gpui sends a lone Alt only for a
  tap. Taken from upstream: an item that nothing handles from where the focus
  was is disabled (#5238), asked through `Window::is_action_available_in`
  instead of moving the focus first.
- `src/menu/popup_menu.rs`: Home and End (#5004), type-ahead (#4987, #5251),
  Space (#5025), opening on the checked item (#4986) and scrolling a menu taller
  than the window (#5128) sit beside `SubmenuAim`, `on_cancel_action` and
  `PartShape`. In the menu bar's menus Space stays absorbed by the bar, as before.
- Positions: 1.2.0 passes AccessKit's 0-based value (#5043) in `list`, `menu`,
  `carousel` and `stepper`. Quill's gpui converts from the 1-based value, so
  these pass that, as `gpui-base`'s radio and tabs do.
- `src/tab/tab_bar.rs`: the indicator is placed from the start edge of the first
  tab and drawn behind every tab in right-to-left bars (#5169,
  `RtlIndicatorPart`), with Quill's jump counter, label-wide underline, glass
  and external indicator on top. A disabled selection fades from Quill's
  `selection_fill`.
- `src/switch.rs`: upstream's track and thumb are in rems (#5013); the app's own
  sizes (`PartShape`, pixels) are converted. `src/slider.rs`,
  `src/checkbox.rs`, `src/radio.rs`: `PartShape` sizes beside upstream's new
  disabled look.
- `src/notification.rs`: a glass toast draws no shadow while it fades, unless
  the caller set one (#5183).
- `src/theme/registry.rs`: the built-in themes, which 1.2.0 loads again when an
  override goes away (#5160), come from the one parse too.
- `src/avatar/avatar.rs`: initials split at any whitespace (#4954), with the
  whole flag on Windows.
- `src/kbd.rs`: `Kbd::text` reads every keystroke of a chord (#4819).
- `src/chart/candlestick_chart.rs`: `ContentMask::rect`.
- `src/input/popovers/{rename,signature_help}_popover.rs`: pass the window to
  `editor_popover`.
- `Button::active_descendant` (used only by upstream's menu bar) is left out.

1.1.0 note (`docs/decisions/gpui-kit-1-1-0.md`): all 15 Quill patch groups
rebased onto 1.1.0; none dropped.

- `src/input/input.rs`: keeps upstream #4859 floating overlay positioning
  outside the row flex flow alongside Quill's `list_popup.attach(this, window, cx)`.
- `src/input/popovers/hover_popover.rs`: keeps Quill's `.popover_style(window, cx)`
  with upstream #4860 `.w(width)`.
- `src/kbd.rs` and `src/menu/popup_menu.rs`: adapts Quill's `pub(crate) fn text`
  to upstream #4781's `os: OperatingSystem` parameter and passes
  `cx.platform_info().os` when formatting shortcut accessible labels.
- `src/menu/app_menu_bar.rs` and `src/menu/popup_menu.rs`: preserves Quill's
  `MenuBarStage` (including `set_allow_hidden_activation`), `SubmenuAim`,
  `wire_submenus`, and Floating `popover_row_radius(MENU_PADDING, window, cx)`
  while integrating upstream #4908 (`set_opens_on_checked_item(false)` in
  `MenuBarStage::expand` and propagating `opens_on_checked_item = false` inside
  `wire_submenu`), #4925 (1px menu separators), #4722 (layer priority), and
  #4937 (`accessibility_id`).
- `src/menu/context_menu.rs`: preserves Quill's `PassingRightClick` pass-through
  and `drawn_this_frame` / `draw_check_queued` orphan guard alongside upstream
  #4917 (`open_at_position`), #4722 (`layer_priority(POPUP_PRIORITY)`), and
  #4908 (`set_opens_on_checked_item(false)`).
- `src/message_scroller.rs`: merges upstream #4837 (`generation`, `unsettled`,
  `Settled` bottom fade) with Quill's `below` jump-button threshold,
  `MessageScrolled`, and scroll helpers.
- `src/root.rs`: merges upstream #4797's `entity_id()` ownership check in
  `WindowStateHost`'s `on_release` callback with Quill's `Rc<Cell<WindowId>>`
  GPU-reset re-filing (`Window::take_over` / `replacing_window_id`), keeping
  upstream #4824 `TOP_PRIORITY` notifications.
- `src/searchable_list/item.rs`: keeps Quill's `popover_row_radius(DROPDOWN_LIST_PADDING, window, cx)`
  for Floating layout compatibility (superset of upstream #4848).
- `src/tab/tab_bar.rs` and `src/tab/tab.rs`: preserves Quill's sliding indicator
  jump counter, `glass_selection`, `bar_radius`, `selection_fill`,
  `external_indicator`, and `on_selected_bounds` alongside upstream #4796
  (`on_reorder`), #4895 (`menu_when_overflowing`), and #4924
  (`Tab::caller_corners` / `.refine_style(corners)`). Adds `Tab::reorderable(bool)`
  (default `true`) so pinned or synthetic tabs in a reorderable `TabBar` stay
  clickable without starting a drag ghost or drawing a drop insertion line.
- `src/dialog/dialog.rs`: preserves `Dialog::wrap_surface` and `dialog_radius`
  alongside upstream #4722 (`stacked_layer`) and #4554/#4854/#4864
  (`CONTENT_CONTEXT` / `input::Enter` confirm behavior).
- `src/button/{mod.rs,button.rs,toggle.rs}` and `src/pagination.rs`: rebased
  accessible tooltip naming cleanly alongside upstream #4937 (`accessibility_id`).

1.0.0 note (`docs/decisions/gpui-kit-1-0-0.md`): 189 hunks of the 0.13.0
patch: 185 applied verbatim, 4 ported; none dropped.

- `src/button/button.rs`: Quill's `aria_has_popup` / `aria_position_in_set`
  sit beside upstream's new `aria_selected`.
- `src/menu/popup_menu.rs`: upstream's disabled-row fix (a disabled row the
  pointer is over takes no selection, and focus comes back from its
  submenu) is ported to Quill's `SubmenuAim` path: `on_hover` clears the
  selection over a row that is not clickable, and `item_pointer_moved`
  never selects one. Items are numbered over upstream's `is_menu_item`
  (separators and group labels left out) with Quill's one-argument
  `position_in_set`. A rebuilt menu clears `checkable`, rearms
  `scroll_to_checked_frames` and closes `open_submenu_index`.
- `src/menu/app_menu_bar.rs`: Quill's anchored wrapper calls upstream's new
  `extend_beyond_window(cx)`.
- `src/tab/tab_bar.rs`: upstream sizes bar padding in rems; the segmented
  bar's padding is Quill's pixel `segment_inset` converted with the
  window's rem size, so it still matches the pill's concentric radius. Both
  sets of RTL and jump-indicator tests are kept.
- `src/input/popovers/{hover_popover,mod}.rs`: Quill's window-aware
  `popover_style(window, cx)` with its shadow.

New in the 1.0.0 bump (Quill's own, not ports of the 0.13.0 patch):

- `src/root.rs`: 1.0 finds a window's component state through
  `WindowStates`, keyed by window id. Quill's GPU reset reopens a window
  around the kept root (`Window::take_over`), under a new id.
  `WindowStateHost` remembers the id it filed the state under and files it
  again in `RootPlugin::prepare`; until that first draw,
  `WindowState::entity` also finds state filed under a window the current
  one replaced (`App::replacing_window_id`, Quill's gpui), so nothing that
  runs before the first draw finds the window without its state.
- `src/message_scroller.rs`: 1.0 notifies observers only when the list
  starts or stops following its tail, to spare redraws. Every scroll now
  also emits `MessageScrolled`, an event that redraws nothing, for
  subscribers that act on each scroll (Quill's history: saved position,
  preload, date pill, link tooltip). Its `notified` field says the scroll
  also notified observers, so a view that observes and subscribes handles
  each scroll once. `with_jump_button_shown_after` reads the distance when
  the holding view renders, so that view redraws on `MessageScrolled`
  (Quill's history does, for the date pill).
- `src/menu/popup_menu.rs`: upstream handles a pointer over a disabled
  row (or a separator or label) in the row's hover handler. Quill moves
  that into `take_pointer`, which runs only when `SubmenuAim` lets the row
  take the pointer (`item_pointer_moved`, `aim_rested`), so crossing such a
  row on the way to an open submenu keeps it open. Taking the pointer there
  does what `select_by_pointer` does when a submenu closes: it takes the
  focus back if the closing submenu or a nested one holds it
  (`contains_focused_chain`), clears the selection, clears
  `open_submenu_index` in `StepBackToBar` mode, and clears the closed
  submenu's own selection and aim (`clear_selection_recursive`).
- `src/input/popovers/`: the hover and completion popovers use
  `popover_style` alone, as upstream 1.0 does (the 0.13 `.shadow_md()` after
  it is gone).

0.13.0 note: drops Quill's `src/button/button.rs` keyboard-only focus ring patch
(upstreamed in gpui-kit #4294 via `is_focus_visible`), drops `src/root.rs` and
`src/window_ext.rs` custom `last_dialog_id` / `close_dialog_by_id` patches
(upstreamed in gpui-kit #4297 via `DialogId` and `close_dialog_by_id`), and drops
`src/theme/system_font.rs` and `src/theme/mono_font.rs`'s resolve-vs-enumerate
patches (upstreamed in gpui-kit #4354), keeping only `pub fn installed_font_names`
and `pub fn prefetch_installed_font_names` (and their re-exports in `theme/mod.rs`).
`src/input/popovers/hover_popover.rs` adopts 0.13.0's `PopoverSurface` with
Quill's `.popover_style(window, cx)`; `src/searchable_list/state.rs`,
`src/input/list_popup.rs`, and `src/time/date_picker.rs` keep 0.13.0's
`ItemsHeight` / `MenuSide` / `DatePickerState::dismiss` alongside Quill's
window-aware `dropdown_popup` / `popover_style`; `src/menu/popup_menu.rs` keeps
0.13.0's `side: Side` alongside `submenu_anchor` and `SubmenuAim`;
`src/tab/tab_bar.rs` keeps Quill's sliding indicator jump counter, subpixel
jitter threshold, and external indicator patches.

0.12.0 note: upstream's destructive menu item (`PopupMenuItem::danger`) takes
its danger colors through Quill's glass highlight
(`popover_glass::highlight_item`); the hover popover keeps Quill's
window-aware `popover_style`; the message scroller runs upstream's uniform
item height hint next to Quill's jump button distance; the tab bar keeps
upstream's context menu and Quill's glass selection and bar radius, with both
new tests. `table/state.rs` builds its mask with `ContentMask::rect`, since
Quill's `ContentMask` carries a rounded shape.

`src/tab/tab_bar.rs`: the sliding indicator sprang (280 ms) whenever the
selected tab's left or width changed, so a badge appearing in a tab restarted
the spring and kept the window redrawing every frame. The animation parameters
now carry a jump counter that is part of the spring key. A change of the
selected tab keeps the key and springs as before; a bounds-only change
(selection unchanged) bumps the counter, and a fresh spring adopts its first
value immediately, so the indicator jumps. Subpixel bounds jitter within
0.5 px is ignored in both `update_anim_params` and `on_prepaint` so fractional-
DPI scaling or scroll snapping does not bump `jumps` or schedule extra frames.
The indicator carries a `tab-indicator` debug selector under `test` /
`test-support`. `TabBar::external_indicator` and `TabBar::on_selected_bounds`
let Quill paint a sliding underline on `Sidebar`'s `AnimationLayer` instead of
re-rendering cached sidebar rows on every spring frame.
Background: `docs/decisions/folder-tabs-no-badge-spring.md`.

0.8.0's "sliding indicator appears after the first frame" (#3574) is a
different fix: it records where render placed the indicator
(`TabIndicatorBounds::placed`) and asks for one more frame when the selected
tab was measured elsewhere. It still retargets the same spring when only the
selected tab's bounds change, so a badge would still spring the indicator.
The patch is kept and works with it: the extra frame is the one that bumps
the jump counter. `TabVariant::Folder` (#3415) draws no sliding indicator.

`src/message_scroller.rs`: `MessageScrollerState::top_anchor` exposes the
list's top row and its pixel offset, so Quill can remember where a chat was
left and return to it (`docs/decisions/sweep-scroll-restore.md`). Re-apply
when re-vendoring. It gates on the list's follow state, not on
`is_scrolled_up`, so a position set by `scroll_to_offset` reads correctly
before the next layout. 0.8.0's `logical_scroll_top` (#3485) reads the same
position but not the follow state. Quill's `scroll_to_item_offset` setter was
dropped at 0.10.0, whose `scroll_to_offset` (#3922) does the same.

`src/theme/{mod,mono_font}.rs`: `installed_font_names` is public, and
`prefetch_installed_font_names` fills the same once-per-process list on a
background task. Quill starts the prefetch when the platform exists, so theme
init finds the list ready and the font picker reads the same list instead of
listing the fonts a second time on the main thread (commit `cfdb6d7e`,
`docs/decisions/launch-time-fonts.md`).

`src/theme/{system_font,mono_font}.rs`: theme init no longer reads the
installed list when the default fonts load under their own names. The list
takes about 130 ms to build on macOS, and theme init waited about 28 ms for
the prefetch on a warm launch. `resolve_default_font` lists the families only
when `.SystemUIFont` resolved to another family (`substitute` takes the list
as a closure), and the monospace default is kept when GPUI loads it as
itself. Only the web reads the list first, because it starts with no font
and resolving one would panic there (`docs/decisions/launch-warm-waits.md`).

`src/highlighter/{mod,syntect_backend}.rs`: `highlighter::capture_names` is
public with the `syntect` feature (without `tree-sitter`). It returns the
highlight names of a text for a language, so Quill colors message code blocks
from its own theme tokens and runs the parse on a background thread
(`docs/decisions/code-syntax-highlight.md`). Re-apply when re-vendoring.

`src/message_scroller.rs`: `MessageScrollerState::distance_to_edges` passes
`ListState::estimated_distance_to_edges` through, so Quill's history asks for
the next page while three screens are left (`docs/decisions/history-preload.md`).
Re-apply when re-vendoring.

`src/message_scroller.rs`: `MessageScrollerState::estimated_row_heights`
passes `ListState::estimated_item_heights` through, so channel ads go between
posts at least two screens apart (`docs/decisions/sponsored-placement.md`).
Re-apply when re-vendoring.

`src/message_scroller.rs`: `MessageScroller::with_jump_button_shown_after`
keeps the jump-to-latest button hidden until the viewport is more than that
distance above the last row (tdesktop `historyToDownShownAfter`, 480px), and
`jump_button_always` shows it wherever the list is scrolled, for a history
whose loaded window stops short of the latest message. Background:
`docs/decisions/unread-open-landing.md`.

`src/dialog/dialog.rs`: `Dialog::wrap_surface` wraps the dialog's surface
(everything above the backdrop) in an element the caller passes. The base
dialog lays the surface out in place but prepaints and paints it in a
deferred pass after the rest of the window, so an element that sets
something up for its subtree while it draws has to sit inside the surface.
Quill puts its bounded image cache there, so pictures in dialogs leave
memory once off screen (`docs/decisions/dialog-images-bounded-cache.md`).
Re-apply when re-vendoring.

`src/message_scroller.rs`: `MessageScroller::wrap_jump_button` wraps the
built-in jump-to-latest button, while it is drawn, in an element the caller
passes. Quill marks the button as covering the rows' animations
(`anim_layer::occluder`) with its own bounds, only while it shows
(`docs/decisions/codex-history-anim-layer.md`). Re-apply when re-vendoring.

`src/message_scroller.rs`: the built-in jump-to-latest button calls
`block_mouse_except_scroll`. It floats over the rows, and a GPUI hitbox with
the default behavior leaves the hitboxes behind it hovered, so one click on
the button also clicked the row content under it (a clip or photo opened the
media viewer). The wheel over the button still scrolls the list. Background:
`docs/decisions/jump-click-through.md`. Re-apply when re-vendoring.

`src/message_scroller.rs`: `MessageScrollerState::scroll_by` passes
`ListState::scroll_by` through. Quill's history lands a jumped-to message in
the middle of the view and the "Unread messages" bar at its top by measuring
where the paint put them and scrolling by the difference
(`docs/decisions/unread-open-landing.md`). Re-apply when re-vendoring.

`src/root.rs`, `src/window_ext.rs`: `WindowState::last_dialog_id`,
`WindowState::close_dialog_by_id` (with `close_dialog_at` split out of
`close_dialog_internal`) and `WindowExt::{last_dialog_id, close_dialog_by_id}`.
Quill's `QuitGate` must close only its own "Stop and quit?" alert, never a box
that opened on top of it (`src/ui/export_quit.rs`). Closing a dialog by id
moves focus only when it was the newest; otherwise it hands its saved focus
handle to the dialog above. Re-apply when re-vendoring.

`src/theme/mod.rs`, `src/title_bar.rs`, `src/dialog/dialog.rs`: the title-bar
height is a theme value, `Theme::title_bar_height` (default
`TITLE_BAR_HEIGHT`, not serialized), changed with
`Theme::set_title_bar_height`. `TitleBar` draws at that height and a dialog's
backdrop leaves the band above it alone (`dismiss_below_y`). The setter also
moves `sheet.margin_top` and `notification.margins.top` by the same amount,
so sheets and notifications keep their distance from a shorter bar; it is a
plain `&mut self` setter, so callers change it through `Theme::global_mut`
and refresh the windows themselves. Quill's Compact mode sets a 26px bar from
`DensityMetrics::title_bar` in `apply_appearance`
(`docs/decisions/compact-mode-density.md`). Write the height only through the
setter: the field is public, and writing it directly leaves the sheet and
notification margins behind. Re-apply when re-vendoring.

`src/menu/submenu_aim.rs` (new), `src/menu/{mod,menu_item,popup_menu}.rs`:
menu aim, Telegram Desktop's rule for reaching a submenu diagonally (lib_ui
`PopupMenu::SubmenuAim`, `insideSubmenuAim`, 300 ms rest). `SubmenuAim` is
the pure decision, public as `menu::{SubmenuAim, AimGeometry, AimPointer,
SUBMENU_AIM_REST}` because Quill's hand-built menus use it too
(`src/ui/menu_aim.rs`). In `PopupMenu`, an item takes the selection on a
pointer move (`item_pointer_moved`) instead of on hover, and only when the
aim lets it: while the pointer crosses rows inside the triangle from where
it left the submenu's row to the submenu's near edge, the submenu stays,
the crossed rows are not lit (`MenuItemElement::lit_by_pointer`) and the
row under the pointer takes the selection once the pointer rests for 300 ms
(a `Task` held by the waiting stage; the clock is the executor's, so tests
advance it). The corridor takes the submenu's side from the measured
bounds, so it does not depend on `update_submenu_menu_anchor`. Re-apply
when re-vendoring: upstream has no hover intent for submenus.

`src/popover_glass.rs` (new), `src/styled.rs`, `src/notification.rs`: glass
effects (`docs/decisions/glass-effects.md`). `PopoverGlass` is a global
holding one function from `PopoverGlassSurface::{Popover, Toast}` to an
optional `LensStyle`; Quill installs it. While it answers `Some`,
`popover_style` (popovers, menus, selects, comboboxes, the date picker,
input completions) and the notification card draw that glass through
gpui-pre's `Styled::backdrop_glass` instead of their fill, edge ring and
shadow; while it answers `None`, or with no global, they draw exactly as
before. `src/tab/tab_bar.rs` asks it too, with
`PopoverGlassSurface::TabSelection { travel }` (how far the sliding
indicator still has to go, in tab widths), for the segmented variant's
selection pill of a bar built with `TabBar::glass_selection()`. Re-apply
when re-vendoring.

`src/popover_shape.rs` (new), `src/styled.rs`: the Floating layout
(`docs/decisions/floating-layout.md`). `PopoverShapeHook` is a global
holding one function to an optional `PopoverShape` (corner radius and
shadow); Quill installs it. While it answers `Some`, `popover_style` draws
that radius and shadow instead of the theme radius and the ring-and-shadow
edge, and clips the content to its rounded shape (`clip_rounded`); while it
answers `None`, or with no global, popovers draw exactly as before. Glass
popovers take the radius and the clip. With `enter: MenuEnter::Pop`, `dropdown_popup`
(`src/popover.rs`) enters with Web K's pop, a scale from .8 and a fade over
200ms on `cubic-bezier(.4, 0, .2, 1)`, drawn through a snapshot
(`with_snapshot_animation`); with the app's snapshot switch off
(`App::snapshot_switch`) or a glass popover
it keeps the fade and slide. Re-apply when re-vendoring.
The shape may also carry a `fill` (in place of the theme's popover colour)
and an `edge` (a 1px border colour); the app sets both for dark menus,
which would otherwise merge with near-black cards.
The hook takes the window the popover is in (`fn(&Window, &App)`), so each
window answers with its own layout: `popover_style`, `dropdown_popup` and
`searchable_list::menu_popup` take a `&Window` for it, and the callers that
build those (`combobox`, `select`, `date_picker`, `input::list_popup`,
`input::popovers`, `plot::tooltip`, `touch_selection::edit_menu`,
`popup_menu`) pass theirs. `popover_style_shaped` draws a given shape for a
caller that already knows it. The pop's capture margin is the shape's
shadow reach (`popover_shape::shadow_reach`: three blurs plus the offset
and spread), so the shadow is never clipped during the pop.
The shape also carries `dialog_radius`: `src/dialog/dialog.rs` rounds the
dialog surface with it instead of the theme's `radius_lg` while the hook
answers `Some` (Floating's dialogs take its card radius). Likewise
`section_radius`: `src/group_box.rs` rounds its surface with it instead of
the theme's `radius` (Floating's settings groups).

## Rounded content masks

Changed by the Quill project in 2026
(`docs/decisions/rounded-content-masks.md`): gpui-pre's `ContentMask` gained
a rounded part, so the masks built here (`src/shimmer.rs`, `src/table/state.rs`,
`src/chart/mod.rs`, `src/speech/waveform.rs`, and `src/carousel/scroll_mask.rs`)
are made with `ContentMask::rect` instead of a struct literal. Nothing else changes.

## Concentric highlights and glass highlights

Changed by the Quill project in 2026 (`docs/decisions/concentric-highlights.md`).
`popover_shape::concentric_radius(outer, inset)` is the radius of a shape
set `inset` inside a rounded container; `popover_frame` reads the radius and
edge width `popover_style` gives a popover in a window, and
`popover_row_radius(padding, ..)` the radius of a row `padding` inside it.
`PopupMenu` rows (`popup_menu.rs`, padding `MENU_PADDING`) and the rows of
the select and combobox lists (`searchable_list/item.rs`, padding
`DROPDOWN_LIST_PADDING`) take it, in place of the theme radius (which left
the highlight's corners off the popover's own). `PopoverGlassSurface` gained
`Highlight`: `popover_glass::highlight` lights a row as glass where the app
answers with a lens, and with the accent fill otherwise; menu items
(`menu/menu_item.rs`) and select rows use it. `TabBar::glass_selection`
now also covers the Pill variant, whose selected label keeps the theme's text
colour over the glass (`Tab::glass_selection`). A Pill tab with a prefix or
suffix pads its whole content (`tab.rs`, `pill_parts`), so the icon and the
counter sit inside the capsule with the label instead of on its rounded
ends. Re-apply when re-vendoring.

## Concentric segmented bars

Changed by the Quill project in 2026 (`docs/decisions/concentric-highlights.md`,
"Segmented bars"). `TabVariant::segment_inset` is how far a segmented bar's
pill sits inside it on every side (it also sets the bar's side padding);
`inner_radius(size, bar_radius)` is `concentric_radius(bar_radius, inset)`
instead of the bar radius less a fixed 2 or 3 px. `TabBar::bar_radius`
rounds the bar with the app's radius instead of the theme's and hands it to
its tabs (`Tab::bar_radius`), so the sliding selection and the hover follow.
Re-apply when re-vendoring.

`src/message_scroller.rs`: `MessageScrollerState::hold_offset`, `scroll_to_offset`
through gpui-pre's `ListState::keep_scroll_top`, so Quill's view hold (rows
changing around the reader) keeps a mouse wheel glide going instead of
stopping it (`docs/decisions/smooth-wheel-scroll.md`). Re-apply when
re-vendoring.

`src/message_scroller.rs`: `MessageScrollerState::visible_scroll_top` forwards
`ListState::visible_scroll_top` so callers can read the top visible row even
while a bottom-aligned list shows its end (`logical_scroll_top().item_ix ==
item_count`). Re-apply when re-vendoring.

## Button focus ring on keyboard focus only

Changed by the Quill project in 2026 (`docs/decisions/gpui-kit-0-12-0.md`,
"Button focus ring"). `src/button/button.rs`: a focused button draws its ring
only while `Window::last_input_was_keyboard()`. Since 0.12 a dialog moves
focus to its first control when it opens (`root.rs`,
`schedule_initial_focus`), so a dialog opened with a click showed a ring on
its first button; a Tab or any key press brings the ring back. Re-apply when
re-vendoring.

## Centred one-row textareas and an app-driven focus fade

Changed by the Quill project in 2026. `src/input/input.rs` and
`src/input/textarea.rs`: `center_line(true)` with a fixed `h(..)` gives the
multi-line editor the top and bottom padding that centres one line inside
the border (`centered_line_padding`), instead of the size's `input_py`, which
left a search field's line high in a 40–44 px field and low in a 24 px one.
`focus_shown(degree)` lets the app fade the focus border and ring
(`src/styled.rs`, `focus_style_at`) instead of snapping them on with focus;
Quill drives it on its frame clock. Re-apply when re-vendoring.

## App menu bar keyboard navigation and step-back popups

Changed by the Quill project in 2026 (`src/menu/app_menu_bar.rs`,
`src/menu/popup_menu.rs`, `src/menu/menu_item.rs`, `src/button/button.rs`, and
`src/kbd.rs`):

- `PopupMenu` & `MenuItemElement`: added `PopupCancelMode` (`DismissAll`
  default; `StepBackToBar` via `in_menu_bar`), separating `on_cancel_action`
  from `dismiss_all` and visually closing submenus (`open_submenu_index`) on
  `Escape`/`Left` while keeping parent selection intact. Added
  `clear_selection_recursive` (resetting nested submenu selection and `aim`
  when closing or switching away, plus `contains_focused_chain` focus return
  in `select_by_pointer`), submenu hover focus synchronization in
  `StepBackToBar` (`select_by_pointer` focuses the hovered submenu when its
  chain is not yet focused so `Down`/`Enter`/`Escape` target it),
  `wire_submenus` (each submenu through `wire_submenu`, which
  `submenu_with_icon` shares; called from `PopupMenu::build` and `rebuild`, with an
  idempotent fallback in `render` only for direct `PopupMenu::new` callers),
  `select_first_enabled`, `select_last_enabled` (one `select_edge_enabled`
  body), `contains_focused_chain`
  (walking all `PopupMenuItem::Submenu` children so focus in a dismissed
  submenu chain is still detected after `open_submenu_index` clears, paired
  with `dismiss_all_up` propagating child focus without re-reading leased
  submenus), focus guards and RTL symmetry on `select_left`/`select_right`,
  mouse-down propagation stop on the popup root so clicking disabled items or
  separators keeps the menu open, active-descendant focus on the selected item
  (`aria_active_descendant`), `Role::MenuItemCheckBox` for checkable items,
  `aria_has_popup(HasPopup::Menu)` and `aria_expanded` on nested submenus,
  container `aria_size_of_set` on `Role::Menu`, 1-based item `position_in_set`
  forwarded to GPUI, and spoken shortcut labels/keyshortcuts (`"{label}
  {shortcut}"` and `aria_keyshortcuts`).
- `AppMenuBar::set_item_size`: the height of the top-level items, as a button
  of that size with the same words (`None`, the default, keeps their own), so an
  app can frame the bar beside its own buttons.
- `AppMenuBar`, `AppMenu` & `Button`: refactored into a single explicit
  `MenuBarStage` (`Inactive` / `Focused` / `Expanded`) owning active popups
  and subscriptions, adding Windows/Linux `Alt`/`F10` activation, full
  closed-bar and open-dropdown keyboard navigation, RTL layout, RTL top-level
  dropdown anchoring (`logical_anchor` + `inset_s(px(0.), cx)`), and arrow
  navigation (`flex_row_dir`, `LayoutDirection`-aware `on_move_left` /
  `on_move_right`, one `step_horizontal`), `Tab`/`Shift-Tab` trapping,
  capture-phase mouse toggle/dismiss without breaking `TitleBar` dragging,
  pointer-move-gated menu
  switching (`handle_menu_mouse_move`), unmounted-bar dismissal when `Alt`/`F10`
  fires in the menu bar's own window while hidden, `aria_size_of_set` on
  `Role::MenuBar`, `HasPopup::Menu` + `position_in_set` on top-level `Button`
  items (replacing `aria_expanded`), `is_active`, `dismiss`,
  `set_activation_guard`, `set_allow_hidden_activation` (lets an app
  temporarily reveal a hidden menu bar on `Alt`/`F10` while keeping activation
  gated to the owning window, installing the window-deactivation subscription
  on the first activation before any frame draws), `reload(Option<&mut Window>, cx)` (given its window,
  an active bar steps down and gives focus back before the menus rebuild;
  without one the bar just resets), focus restoration on window
  deactivation (`dismiss_and_restore_if_owned`), and active-only key
  context/action trapping.
- `src/menu/submenu_aim.rs`: use `web_time::Instant` on `wasm32`
  (via `#[cfg(target_arch = "wasm32")]`) instead of `std::time::Instant`
  so the interactive WASM website demo never panics on submenu hover
  timing.

## Single parse of default themes at startup

Changed by the Quill project in 2026 (`src/theme/registry.rs`):
`DEFAULT_THEME_SET` parses `DEFAULT_THEME` JSON once in a `LazyLock`, shared
between `DEFAULT_THEME_COLORS` and `ThemeRegistry::init_default_themes`
instead of parsing the embedded theme JSON twice at launch.

## Accessible tooltip naming for `Button` and `Toggle`

Changed by the Quill project in 2026 (`src/button/{mod.rs,button.rs,toggle.rs}`, `src/pagination.rs`):

- `src/button/{mod.rs,button.rs,toggle.rs}`: adds `Toggle::accessibility_label`
  and shared `resolve_tooltip_a11y` / `same_text_ignore_case` helpers following
  W3C AccName and Chromium Views rules: filters blank/whitespace tooltips and
  labels, promotes a non-empty tooltip to `accessibility_label` only when there
  is no resolved label or custom children (`children.is_empty()` on `Button`,
  `has_custom_children` on `Toggle` since `Toggle::icon` pushes into
  `children`), and drops duplicate tooltip descriptions that match the resolved
  label (trimmed, Unicode case-insensitive).
- `src/pagination.rs`: `Pagination::render_nav_button` sets
  `.accessibility_label(label.clone())` on the Previous/Next `Button` so
  non-compact custom-child buttons remain named in AccessKit without
  duplicating the matching tooltip.

Re-apply when re-vendoring.

## Right-click pass-through and orphan guard on ContextMenu

Changed by the Quill project in 2026 (`src/menu/context_menu.rs`):
- `DeferredMenu::scroll_blocker`: when `self.occlude` is true, a
  `MouseButton::Right` press outside the open menu lets capture-phase
  `on_mouse_down_out` dismiss it and then re-dispatches the press after clearing
  the drawn frame (`defer -> draw().clear() -> dispatch_event`) with a
  `PassingRightClick` recursion guard and an open-state check so switching
  menus takes one right-click while left-clicks outside remain dismiss-only.
- `ContextMenu::request_layout` / `prepaint` / `open_menu`: unique-ID triggers
  always draw their open menu even if the trigger shifts or scrolls before the
  deferred frame; `ElementId::CodeLocation` fallback triggers still
  disambiguate by `bounds.contains(&position)`, and if no trigger claims the
  open menu during prepaint, a deferred check closes it and restores focus
  instead of stranding `open = true` invisible.

## A flag is one initial on Windows

Changed by the Quill project in 2026 for Quill issue #1705:
`extract_text_initials` in `src/avatar/avatar.rs` takes a word's leading flag
whole on Windows, where half of one draws as a letter. Other systems are
unchanged.

## `TabBar::aria_label` and keyboard focus reveal

Changed by the Quill project in 2026 (`src/tab/tab_bar.rs`):

- `src/tab/tab_bar.rs`: adds `TabBar::aria_label` (forwarding to
  `gpui_base::Tabs`'s `Role::TabList` node) and wires `TabReveal` into
  `gpui_base::Tabs::on_focus_tab` (relying on each tab's `set_position` for
  logical order in RTL) so non-pointer focus (`Tab`/`Shift+Tab`,
  `Left`/`Right`/`Home`/`End`, AccessKit `Action::Focus`) keeps logical order
  and scrolls off-screen tabs into view in both LTR and RTL bars without
  scrolling on right-clicks (covered by `src/ui/folder_tabs_tests.rs`).

Re-apply when re-vendoring.

## The focus line starts from the field's own line

Changed by the Quill project in 2026 (`src/input/input.rs`): with `focus_shown`
the line of a field turns into the focus colour from the `border_color` the
caller gave it, not always from the theme's `input`. A field without a line at
rest then has none when the focus begins to show either.

Re-apply when re-vendoring.

## A part outside a `Bubble`'s surface

Changed by the Quill project in 2026 (`src/bubble.rs`): `Bubble::outside` takes
one element drawn beside the bubble's surface and not clipped by it. Quill draws
a bubble's tail there. `MessageContent::bubble_within` (`src/message.rs`) takes a bubble
that stands in an element with other parts, such as a bot's buttons below it, and still
tells the message's header and footer that the bubble is a ghost.

Re-apply when re-vendoring.

## Tabs with sizes of their own

Changed by the Quill project in 2026 (`src/tab/tab.rs`, `src/tab/tab_bar.rs`):
`TabBar::metrics` gives the tabs a height, a text size and a weight in place of the
variant's, and `TabBar::underline_style` gives the underline a height, a corner, and
the width of the label instead of the whole tab. Without them a bar is drawn as
before. A tab's bounds are now measured after its content, so the label's are known.

Re-apply when re-vendoring.

## Sizes of the kit's parts from the app

Changed by the Quill project in 2026: `Theme::shape` (`src/theme/part_shape.rs`) holds
sizes and corners an app may give the kit's parts. Every field is empty by default and then
changes nothing. Read by:

- `src/button/button.rs`: the corner of every button with the theme's own; height, space
  beside the text and size of the text at `Size::Medium`; the weight of the text.
- `src/button/foot.rs` (new) and `src/dialog/dialog.rs`: a dialog wraps its footer, and
  with `FooterButtons::Words` the buttons built in it are words without a fill.
- `src/input/input.rs`, `src/input/number_input.rs`, `src/select.rs`, `src/combobox.rs`:
  corner, height and space beside the text of a field with one line at `Size::Medium`.
- `src/switch.rs`, `src/checkbox.rs`, `src/radio.rs`, `src/slider.rs`: the sizes of the
  marks at `Size::Medium`. A mark higher than its label's line moves the label down.
- `src/dialog/dialog.rs`, `src/dialog/title.rs`: corner, padding and title.
- `src/tooltip.rs`: corner, paddings and size of the text.
- `src/theme/mod.rs`: the thumb of the scrollbar in the Base projection.
- `src/menu/popup_menu.rs`: corner, padding and rows of a menu. A separator reaches to the
  menu's edges whatever its padding, and a submenu lines up with its row.
- `src/avatar/avatar.rs`: the line around a picture may be left out.
- `src/button/button.rs`, `src/menu/menu_item.rs`: with `PressShape::Ripple` a press shows a
  wave (`gpui::PressRipple`) in place of the pressed fill.
- `src/popover.rs`, `src/popover_shape.rs`: how a list of choices opens
  (`MenuEnter::AtOnce` is new) and, with `src/theme/motion.rs` (`MotionTokens::scaled`),
  how long the kit's movements take.
- `src/menu/app_menu_bar.rs`: a menu's button is never higher than the title bar over its
  line.

Re-apply when re-vendoring.

## Weekday names in the dark calendar

Changed by the Quill project in 2026: `src/time/calendar.rs` draws the names of the
weekdays in the full muted colour in dark themes. They are disabled items, which are drawn
at half opacity (about 2.9:1 on the dark popover). Light themes are as upstream.

Re-apply when re-vendoring.

## `MessageScroller::with_viewport`

Changed by the Quill project in 2026 (`src/message_scroller.rs`):
`MessageScroller::with_viewport` lets a caller customize the inner list
`viewport` (`Stateful<Div>`) — overriding its default `Role::Log` with
`Role::List`, attaching `track_focus`, `aria_label`, `aria_size_of_set`, and
key/context-menu handlers directly to the list viewport while keeping the
jump-to-latest button a sibling outside `Role::List` and its focus handle.
Callers that do not invoke `with_viewport` (such as `pinned_messages/view.rs`)
keep the default `Role::Log`.

Re-apply when re-vendoring.
