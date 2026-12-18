# Accessibility kit foundations for sidebar keyboard navigation (2026-12-18)

## Why these patches are needed

Phase 1 of chat-list, folder-tab, and sidebar-search accessibility relies on
four small vendored primitives across `gpui`, `gpui-base`, and `gpui-component`
that let Quill expose accurate AccessKit trees and keep keyboard focus visible
without changing visual styling or pointer behavior:

1. Sibling comboboxes (`#sidebar-search` and `#search-results`) need an
   active-descendant claim driven by a non-ancestor `FocusHandle`.
2. Scrolling tab bars and vertical folder rails need a keyboard focus-move
   callback so arrow/`Home`/`End` navigation reveals off-screen tabs.
3. `TabBar` needs an accessible label for its `Role::TabList` container and
   LTR/RTL-safe focus reveal when keyboard navigation moves focus.
4. `Button` and `Toggle` tooltip accessibility needs W3C AccName / Chromium
   Views fallback, duplicate-announcement elimination, custom-child safety, and
   an explicit `Button::aria_description` override.

## Changes

### 1. `third_party/gpui`: `StatefulInteractiveElement::aria_active_descendant_for`

- **Problem:** `StatefulInteractiveElement::aria_active_descendant` requires the
  focused node to be an ancestor on the accessibility stack, which cannot cover
  a combobox whose input and results list are siblings or deferred overlays.
- **Design:** Replaced `Interactivity::report_active_descendant_focus: bool`
  with `Option<ActiveDescendantFocus>` (`Ancestor | Owner(FocusId)`), added
  `StatefulInteractiveElement::aria_active_descendant_for(&FocusHandle)` in
  `src/elements/div.rs`, and added `A11y::set_active_descendant_for_owner` in
  `src/window/a11y.rs`. Storing `FocusId` avoids `FocusHandle` `RwLock`/refcount
  overhead on every rendered element while `owner.is_focused(window)` checks
  live focus directly. Existing `node_is_focused`, `has_node`, and
  single-claim-per-frame guards are preserved, and `FocusClaim::ActiveDescendant`
  integrates with `A11y::replay` and `Window::a11y_focus_moved` across cached
  view frames.

### 2. `third_party/gpui-base`: `Tabs::on_focus_tab` and `Tabs::reversed_children`

- **Problem:** Arrow/`Home`/`End` navigation inside `gpui_base::Tabs` moved
  focus to off-screen tabs without notifying scrolling wrappers, and scrolling
  strips that reverse their rendered DOM children in RTL (`TabBar`) suffered
  from double-inversion because `Tabs` assumed `registry` was in logical order.
- **Design:** Added `Tabs::on_focus_tab(Fn(usize, &mut Window, &mut App))`
  (invoked only when keyboard navigation changes focus to a different enabled
  tab, after `window.focus` and `sync_tab_stops` with no `RefCell` borrow held)
  and `#[doc(hidden)] pub fn reversed_children(bool)` in `src/tabs.rs`, which
  reverses the collected `TabRegistry` back into logical order after
  `TabListScope::request_layout` so arrow keys, `Home`/`End`, fallback tab-stop
  selection, and `on_focus_tab` indices stay logical.

### 3. `third_party/gpui-component`: `TabBar::aria_label` and `TabReveal` on focus

- **Problem:** `TabBar` had no way to name its `Role::TabList` (`"Chat Folders"`),
  and `TabReveal` only scrolled on selection clicks rather than keyboard focus
  movement.
- **Design:** Added `TabBar::aria_label` forwarding directly to `self.base`
  (`gpui_base::Tabs`, adding zero bytes to `TabBar`) and wired
  `tabs.reversed_children(rtl).on_focus_tab(move |ix, _, cx| reveal.reveal(ix, cx))`
  in `src/tab/tab_bar.rs` so arrow/`Home`/`End` navigation reveals off-screen
  tabs accurately in both LTR and RTL bars, including with disabled tabs,
  `prefix`, `suffix`, and `menu`.

### 4. `third_party/gpui-component`: `Button` / `Toggle` tooltip AccName resolution

- **Problem:** `gpui-component 1.0.0` emitted duplicate `aria_description` when
  a tooltip repeated `accessibility_label` or `label` (causing screen readers to
  announce `"Search, button, Search"`), overwrote custom-child names with
  tooltips, emitted blank/whitespace tooltips, and lacked an inherent
  `Button::aria_description` field (so tooltips clobbered trait-level
  `InteractiveElement::aria_description`, since `Interactivity::aria` is
  `pub(crate)` in `gpui`).
- **Design:** Added shared `resolve_tooltip_a11y` and `same_text_ignore_case`
  (trimmed, Unicode-aware with exact-match fast path) in `src/button/mod.rs`,
  added `Button::aria_description` in `src/button/button.rs`, and added
  `Toggle::accessibility_label` plus `Toggle::has_custom_children` tracking in
  `ParentElement::extend` (`src/button/toggle.rs`) so `Toggle::icon` (which
  pushes into `self.children`) continues to treat icon-only toggles as
  icon-only while custom `.child(...)` controls do not have their child-derived
  names overwritten by tooltips. Because plain string children inside an
  un-roled `div()` do not emit AccessKit child nodes in GPUI, custom-child
  callers that previously relied on tooltip-to-label fallback set
  `.accessibility_label(...)` explicitly: `src/ui/stat_chart/mod.rs` (legend
  series `Toggle`) and `third_party/gpui-component/src/pagination.rs`
  (`Pagination::render_nav_button` Previous/Next `Button`), which keeps both
  controls named and deduplicates their identical tooltips.

## Considered and deliberately left out

- `aria_live` support in `third_party/gpui` (deferred to Phase 2).
- `Toggle::aria_description` (no Quill caller needs it; keep the vendored
  `Toggle` API surface minimal).
- Substring tooltip deduplication (would drop useful descriptions such as
  `"Save"` / `"Save the document"` or `"Italic"` / `"Italic (Ctrl+I)"`).
- Exposing `Interactivity::aria.description` in `gpui` (unnecessary when
  `Button` carries its own inherent `aria_description` field alongside
  `accessibility_label`).

## Follow-up

Stacked PRs `chat-list-a11y-row-labels`, `chat-list-a11y-focus-nav`,
`chat-list-a11y-folders-stories`, and `chat-list-a11y-search-combobox` build on
these four primitives.

## Tests

- `third_party/gpui-base/src/tabs.rs`: `Tabs::on_focus_tab` (horizontal,
  vertical, disabled skip, wrap, `Home`/`End` no-ops, single-enabled-tab no-op)
  and `Tabs::reversed_children` under `LayoutDirection::Rtl` (run by
  `cargo test -p gpui-base --features test-support --lib --locked`).
- `src/ui/a11y_kit_foundations_tests.rs`: headless GPUI AccessKit tree and
  scroll tests covering `aria_active_descendant_for` (sibling owner, DOM order,
  role-less ignore, cached-view replay, debug double-claim and focused-self
  guards), `Button` and `Toggle` tooltip AccName resolution, and
  `TabBar::aria_label` plus LTR/RTL keyboard focus reveal (run by
  `cargo test --features demo-capture --locked --bin quill`).
