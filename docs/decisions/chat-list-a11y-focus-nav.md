# Chat-list accessibility: focus split, row semantics, keyboard navigation, and drawer trap

## Problem

Before this slice, `QuillApp::focus_sidebar` was attached directly onto `#sidebar`
inside `sidebar_column()` together with `CHAT_LIST_CONTEXT` and the chat-list
action handlers:

- Under Glass Bar (`chat_list_header_over`) and left `folder_rail`
  (`sidebar-with-folder-rail`), `#chat-rows` and `#folder-rail` were siblings of
  `#sidebar`, so `focus_sidebar.contains_focused()` missed them and actions
  dispatched from `#chat-rows` could not bubble to `chat_list_key_handlers`.
- Every row inside `#chat-rows` was exposed as `Role::Button` inside a
  `Role::Group` with no `aria_position_in_set`, no `aria_size_of_set`, no
  `aria_active_descendant()`, and no explicit AccessKit `Click`/`Focus`/
  `ScrollIntoView` actions.
- `#chat-rows` had no dedicated single tab-stop (`focus_chat_list`), empty lists
  could not skip tab-stop cleanly, disappearing rows left stale highlights, and
  the held sidebar drawer had no focus trap.

## Decisions

1. **Outer `focus_sidebar` vs. inner `focus_chat_list` (in `OnScreen`) and `focus_drawer` (in `FrameUi`):**
   - `QuillApp::sidebar()` attaches `.track_focus(&self.focus_sidebar)`
     (`tab_stop: false`) and `chat_list_key_handlers` once on the single outer
     `Stateful<Div>` root returned across normal, Glass Bar, `folder_rail`,
     Newsfeed, and auth modes — adding zero wrapper elements.
   - `ChatListUi` (owned by `OnScreen`, satisfying `check-screen-state.py`) owns
     `focus_chat_list: FocusHandle` (`tab_stop: true`) and the two
     `on_focus_in`/`on_focus_out` subscriptions so they automatically drop on
     account switch. `FrameUi` owns `focus_drawer: FocusHandle` (dedicated
     handle for `DismissLayer::focus_trap`) alongside `frame.sidebar` so it
     shares the drawer's lifetime across account switches.
   - `#chat-rows` tracks `focus_chat_list` and `CHAT_LIST_CONTEXT`, updating
     `focus_chat_list`'s `tab_stop` only when `total_selectable_rows > 0`
     changes (GPUI ignores `div().tab_stop(false)` on tracked handles) so empty
     lists — including `[StoryStrip]` alone — skip Tab.
   - `QuillApp::focus_chat_list()` is the shared focus helper used by M3
     (`back_to_chat_list`, `close_search_ui`, `FocusSidebar`, `ToggleSidebar`,
     `esc_stack` `"chat-select"`, `Archive`/`Community` `Escape`), and ready for
     M4 (story scroll-collapse) and M5 (search close).

2. **`AppSlice::Sidebar` cached-view replay & focus-in guarantee:**
   - Both `on_focus_in` and `on_focus_out` defer via `defer_screen_in` wrapped
     in `in_window_scope(None, ...)` and call `notify_sidebar(cx)`, preventing
     `A11y::replay` from replaying stale `ActiveDescendant` claims or focus
     rings across cached frames.
   - `chat_list_focus_in` guards on `is_focused(window)` and
     `!self.context_menu_open()`, and gates automatic row highlight strictly on
     `window.last_input_was_keyboard() || self.screen_reader_on(window)` (never
     `a11y_tree_wanted`, which activates on macOS window managers). Priority is:
     existing valid highlight -> open chat -> first selectable row, always
     scrolling with `ScrollStrategy::Nearest` and never changing the open chat.

3. **Strict normal vs. multi-select Role/State contract, deduplication, and AccessKit Actions:**
   - `#chat-rows` stays unnamed (`PART_ROWS`), switches between `Role::ListBox`
     (normal) and `Role::List` (multi-select), and reports `aria_size_of_set`
     counting selectable rows only (excluding `StoryStrip`).
   - Normal mode: `Chat` rows expose `Role::ListBoxOption` +
     `aria_selected(is_open_chat)` (no `aria_toggled`); `ArchiveRow`, `ArchiveBar`,
     and `Community` rows expose `Role::ListBoxOption` + `aria_selected(false)`.
   - Multi-select mode: `Chat` rows expose `Role::CheckBox` + `aria_toggled` (no
     `aria_selected`); `Archive` and `Community` rows expose `Role::Button` (no
     `aria_selected`, no `aria_toggled`).
   - `sidebar_chats` deduplicates `archived` against `main` chats in `Unread`
     mode so a chat transiently in both lists never emits duplicate rows
     (preventing GPUI's duplicate `ActiveDescendant` debug panic). Rows compute
     1-based `aria_position_in_set` using `item.list_row().is_some()` (matching
     `aria_size_of_set`), `aria_active_descendant()` on keyboard highlight only,
     and explicit AccessKit `Click`, `Focus`, and `ScrollIntoView` handlers.
   - `reconcile_list_highlight(window)` clamps disappeared rows to
     `min(old_ix, new_len - 1)` within the same view (arming `ReenterView` when
     the last row disappears while `#chat-rows` is keyboard/screen-reader
     focused) and consumes `ChatListKeys::view_focus` (`ListViewFocus`) before
     `v_virtual_list` computes its visible range: `RevealSelected` scrolls
     restored `Archive`/`Community` rows on `Escape`, and `ReenterView` (armed
     by `on_view_changed`, `chat_list_focus_in` on an empty view, or
     disappearance-to-empty) stays armed across empty loading frames while
     `#chat-rows` remains focused, clears on blur/`on_focus_out` or unfocused
     renders (zero ghost `nav_fill`), and selects the open chat or row 0 as
     soon as rows are available.

4. **Shortcuts, `ESC_LAYERS`, anchored menus, forum menu items, and header/bar polish:**
   - Added `Space` (`ChatListToggleSelect`: toggle chat in multi-select, no-op
     on Archive/Community in multi-select, propagate outside multi-select) and
     `Cmd/Ctrl+Enter` (`ChatListOpenNewWindow`: open highlighted chat in new
     window in normal mode, inactive in multi-select) in `CHAT_LIST_CONTEXT`.
   - Shared `on_context_menu_shortcut` reuses existing global `ShowContextMenu`
     (`Shift+F10`) and `ShowChatMenu` (`Cmd/Ctrl+\`) without adding global
     keybindings: opens the highlighted `Chat`/`Archive`/`Community` menu
     anchored beside its row in normal mode, and swallows in multi-select mode.
   - Added `"chat-select"` to both `ESC_LAYERS` and `MENU_BAR_OPEN_LAYERS` so
     `Escape` exits multi-select from `#chat-rows`, `#select-bar`, or the
     conversation pane and returns sidebar focus to `focus_chat_list`.
   - Exposed forum topic jump (`Open topic {topic}`) and retry
     (`Retry loading topics`) in the forum row context menu (`chat_menu_submenus.rs`)
     without adding inner tab-stops to forum rows.
   - Polished `#select-bar` (`Role::Toolbar`, localized `qll_chatlist_selected_count`,
     icon-only tooltip labels, `HasPopup::Menu` on `select-more`), `main-menu`
     unread status, and keyboard-focusable `suggestion-body` (strictly when
     `!phone_check`). `proxy-shield` keeps `accessibility_label` (`Proxy settings`)
     with live status delivered via its tooltip (`aria_description`).

5. **Hidden sidebar & drawer (`Peek::Held`):**
   - `FocusSidebar` and `ToggleSidebar` reveal the hidden sidebar or closed
     drawer and focus `focus_chat_list` (or the search input when search is open),
     mounting the 0px `sidebar-docking` box on Frame 0 of docked un-hide so
     `keyboard_home` does not steal focus back while suppressing
     `sidebar_peek_layer` double-mounting. Clicking `sidebar-reveal-edge` in
     drawer mode also focuses the revealed drawer so `focus_trap` engages.
   - `sidebar_peek_held` keeps peeking sidebars open while `focus_sidebar`
     contains focus (not gated on `last_input_was_keyboard()`, which `MouseMove`
     clears when the pointer leaves the column).
   - Held drawers wrap `DismissLayer` with `.focus_trap("sidebar-drawer-layer", &self.frame.focus_drawer)`.

6. **Vendored `gpui-component` `Button` / `Toggle` tooltip AccName (`third_party/gpui-component`):**
   - Replaced raw tooltip-to-description forwarding in `src/button/{mod.rs,button.rs,toggle.rs}`
     with shared `resolve_tooltip_a11y` / `same_text_ignore_case` helpers following
     W3C AccName / Chromium Views: unlabeled icon-only buttons/toggles promote
     their non-empty tooltip to `accessibility_label` (without setting
     `aria_description`), matching tooltips are deduplicated case-insensitively
     so `#select-bar`, `main-menu`, and `community-mode-clear` never echo, and
     custom-child buttons (`children` non-empty / `Toggle::has_custom_children`)
     preserve child labels.
   - Added explicit `.accessibility_label(...)` on the two custom-child callers
     that previously relied on tooltip fallback (`src/ui/stat_chart/mod.rs` and
     `third_party/gpui-component/src/pagination.rs`), documented in
     `third_party/gpui-component/QUILL-CHANGES.md` and covered by
     `src/ui/button_tooltip_a11y_tests.rs`.

## Out of this slice

- Folder tabs, vertical `folder_rail` migration to `gpui_base::Tabs`, and
  stories strip (`story-compact` / `#story-tray`) live in
  `chat-list-a11y-folders-stories`.
- Search combobox (`aria_active_descendant_for`, no-expand-on-Tab, per-section
  `ListBox`, `search_tab_strip` migration, Recents keyboard delete) lives in
  `chat-list-a11y-search-combobox`.
- `aria_live`, read-only `focus_opened_chat`, `main_menu_grid` /
  `chat_preview_overlay`, Contacts/Calls, and window landmarks remain deferred.
