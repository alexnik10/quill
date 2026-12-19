# Chat-list accessibility: folder tabs, vertical folder rail, and stories strip

## Problem

Before this slice:

- Top `folder-tabs` (`TabBar`) had no `aria_label` on its `Role::TabList`, only
  exposed the folder name (omitting unread/muted counts in every appearance
  mode), lacked an accessible name/tooltip/`HasPopup::Menu` on
  `folder-tabs-more`, and had no keyboard context menu (`Shift+F10` /
  `Cmd/Ctrl+\`).
- Left `folder_rail` placed `Role::TabList` on the outer `#folder-rail` wrapper
  (erroneously including `folder-manage` inside the tab list and labeling it
  `"Folders"`), gave every rail item its own `.tab_index(0)` instead of roving
  tabindex with `Up`/`Down`/`Home`/`End`, lacked vertical overflow scroll
  constraining on the rail viewport wrapper, omitted unread/muted counts from
  rail tab labels, and had no keyboard context menu.
- Collapsed `story-compact` used `.tab_index(0)` with static `"Show stories"`,
  no inset focus ring inside `.overflow_hidden()`, and triggered the 200ms
  animated slide on keyboard activation (racing focus transfer).
- Expanded `#story-tray` gave every visible tile `Role::Button` + `.tab_index(0)`
  (plus mouse-only nested `Role::Button` overlays on upload cancel and add-story
  badges), had no `Role::ListBox` / `focus_story_tray` / `Left`/`Right`/`Home`/
  `End` pre-render scroll / AccessKit actions / `Shift+F10` menu, and dropped
  focus when `#chat-rows` scrolled `#story-tray` out of view.

## Decisions

1. **Shared pure accessible label formatters (`quill::chat_row_a11y`):**
   - Added `format_folder_tab_label`, `format_story_compact_label`,
     `StoryTileUploadView`, `StoryTileA11yInput`, and `format_story_tile_label` to
     `src/chat_row_a11y.rs` so they compile and unit-test under
     `--no-default-features --lib`.
   - Reused existing `keys::Q_CHATLIST_CHAT_FOLDERS` (`"Chat folders"`),
     `keys::Q_CHATLIST_A11Y_UNREAD_CHATS`, `keys::NOTIFICATION_EXCEPTIONS_MUTED`
     (`lng_*`), `keys::STORY_MY_STORY`, `keys::SR_CHAT_FAILED`,
     `keys::Q_MEDIA_STORIES`, `keys::Q_MEDIA_STORY_PRIVACY_CLOSE_FRIENDS`, and
     `keys::Q_MEDIA_STORY_VIEWER_LIVE`. Kept `keys::Q_MEDIA_SHOW_STORIES` as the
     `total == 0` fallback in `format_story_compact_label` so non-English
     overlays remain untouched while `check-lang.py` and `overlays_match_english`
     both pass. Added new English-only `qll_*` keys to `lang/en/chatlist.strings`
     using `{tag}` placeholders and CLDR `#one`/`#other` plural forms.

2. **Horizontal `folder-tabs` (`src/ui/folder_tabs.rs`):**
   - Kept `#folder-tabs-row` as `Role::Group` with `PART_FOLDERS` and set
     `.aria_label(tr(keys::Q_CHATLIST_CHAT_FOLDERS))` on `TabBar::new("folder-tabs")`.
     M1's `TabBar` already wires `TabReveal` into `gpui_base::Tabs::on_focus_tab`
     for LTR and RTL arrow/`Home`/`End` auto-scroll.
   - Kept visible `.label(slot.name.clone())` unchanged while always setting
     `.aria_label(format_folder_tab_label(&slot.name, slot.badge))` across
     `Text`, `Icons`, and `TextAndIcons` modes and all five `FolderSlotKind`
     variants (`All`, `Newsfeed`, `Folder(id)`, `Unread`, `Archived`).
   - Added `.accessibility_label(tr(keys::Q_CHATLIST_ALL_FOLDERS))`, matching
     `.tooltip(...)` (deduplicated by M1's `resolve_tooltip_a11y` so
     `aria_description` stays `None`), and `.aria_has_popup(HasPopup::Menu)` on
     `folder-tabs-more`.
   - Attached M3's `on_context_menu_shortcut` to every folder tab — including
     `Unread` and `Archived` where `menu_target` is `None` — returning `true`
     after opening (or swallowing) so `Cmd/Ctrl+\` never bubbles to the open
     chat's header menu. Menu anchors use `tabs_scroll` (`bounds_for_item` +
     `offset()`, LTR/RTL-aware) with zero `RefCell`.
   - Updated `QuillApp::scroll_history_by_key` and `QuillApp::step_selection_focus`
     (`src/ui/shortcut_pack.rs`) to yield `Home`/`End` and message-selection
     `Up`/`Down` whenever `self.focus_sidebar.contains_focused(window, cx)` is
     true, so global conversation-history actions never steal navigation keys
     from `gpui_base::Tabs` in `folder-tabs`, `folder-rail`, or `list-tabs`.

3. **Vertical `folder_rail` -> `gpui_base::Tabs` (`src/ui/folder_tabs.rs`, `folders_state.rs`, `pressable.rs`):**
   - Moved `Role::TabList` and `PART_FOLDERS` onto `#folder-rail-scroll` via
     `gpui_kit::base::Tabs::new("folder-rail-scroll").axis(Axis::Vertical)` with
     `"Chat folders"` label, leaving `folder-manage` strictly outside the
     `TabList`.
   - Added `rail_scroll: ScrollHandle` and `rail_revealed: Cell<Option<(usize, usize)>>`
     to `FolderUi` (owned by `OnScreen`) and `.flex().flex_col()` to the rail
     viewport wrapper so vertical overflow constrains `#folder-rail-scroll` and
     `on_focus_tab` reveals off-screen tabs while invalidating `AppSlice::Sidebar`
     via `notify_sidebar(cx)`.
   - Generalized `PressableDiv` to `impl<E: StatefulInteractiveElement>` so
     `gpui_base::Tab` (`folder_rail_item`, `#[inline(never)]`) keeps pixel-identical
     hover/active fills, inset focus ring, `rail_indicator` spring/static bar,
     drag-and-drop reorder (`folder_tab_drag`), right-click, and `Shift+F10` /
     `Cmd/Ctrl+\` context menu anchoring via `rail_scroll`.

4. **Stories strip (`story-compact`, `#story-tray`, scroll-collapse):**
   - Constructed `StoryStripState::new(window, cx)` inside `StoryUi::new`
     (`OnScreen` — zero edits to `on_screen.rs`), owning `story_compact_focus`,
     `focus_story_tray`, `active_tile: Option<i64>`, `tray_bounds: Rc<Cell<Bounds<Pixels>>>`,
     and `on_focus_in` / `on_focus_out` subscriptions (`defer_screen_in` +
     `in_window_scope(None, ...)` + `notify_sidebar(cx)`).
   - `story-compact` tracks `story_compact_focus`, draws an inset `focus_visible`
     ring inside `.overflow_hidden()`, exposes localized story & unseen counts,
     preserves mouse-click `expand_story_strip(cx)` (animated slide, or in-place
     under `reduce_motion()`), and calls `expand_story_strip_keyboard`
     (`expand_in_place()` + `scroll_top = 0.` + `reveal_story_tile` + focus
     `focus_story_tray`) on keyboard `Enter`/`Space` or AccessKit `Action::Click`.
   - `#story-tray` takes `interactive: bool` (`true` from `ChatListItem::StoryStrip`,
     `false` from elastic `story_pull_gap` so the pull preview never claims
     `focus_story_tray`, `Role::ListBox`, or `ActiveDescendant`). When active,
     `#story-tray` exposes a horizontal `Role::ListBox` (`"Stories"`,
     `aria_size_of_set`), `STORY_TRAY_CONTEXT` keybindings (`Left`/`Right`/
     `Home`/`End`/`Enter`/`Space`, registered in both `default_bindings` and
     `apply_custom_bindings`), direct `CancelSearch` (`Escape`) collapse back to
     `story_compact_focus`, and `on_context_menu_shortcut` anchored via
     `tray_bounds`.
   - Each tile is a `Role::ListBoxOption` (no `.tab_index(0)`, nested mouse-only
     `story-upload-cancel` / `story-add-badge` overlays stripped of redundant
     `Role::Button`) with 1-based `aria_position_in_set`, localized status label,
     explicit `Click`/`Focus`/`ScrollIntoView` AccessKit actions, and
     `.aria_active_descendant_for(&focus_story_tray)` strictly gated on
     `tray_focused && is_active` so `#story-tray` (a descendant of `#chat-rows`)
     can never double-claim `ActiveDescendant` when `#chat-rows` is focused.
     Pre-render `reveal_story_tile` runs on keyboard expand, arrow/`Home`/`End`,
     keyboard/screen-reader focus-in (gated by `last_input_was_keyboard() ||
     screen_reader_on(window)` and `!context_menu_open()`, matching
     `chat_list_focus_in` so mouse clicks on scrolled tiles never snap scroll
     back), AccessKit `Focus`/`ScrollIntoView`, context menu open, and when a
     disappeared `active_tile` falls back to index 0 — never overriding manual
     horizontal wheel scrolling or `ScrollIntoView`.
   - `ChatListItem::StoryStrip` intentionally remains `items[0]` inside
     `v_virtual_list` (preserving elastic `ScrollBounce` pull and
     `stories_pull_ui_tests`); therefore GPUI's natural `TabStopMap` visits
     `#chat-rows` before `#story-tray` when both are tab stops, while `Enter`/
     `Space` on `story-compact` focuses `#story-tray` directly and `Escape`
     returns to `story-compact`.
   - `follow_story_pull(window, cx)` transfers focus synchronously before
     `#chat-rows` and `story-compact` render: `focus_story_tray` moves to
     `focus_chat_list` on scroll-collapse or context/availability collapse, and
     `story_compact_focus` moves to `focus_story_tray` (when expanded with
     opacity `<= 0`) or `focus_chat_list` (when stories become unavailable) so
     focus never strands on unroled `focus_sidebar`.

5. **Vendored primitives (`third_party/{gpui,gpui-base,gpui-component}`):**
   - `third_party/gpui` (`src/elements/div.rs`, `src/window/a11y.rs`): added
     `StatefulInteractiveElement::aria_active_descendant_for(&FocusHandle)` and
     `A11y::set_active_descendant_for_owner` so `#story-tray` tiles (nested
     inside `#chat-rows`) and future sibling comboboxes can bind active
     descendant to a specific `FocusHandle` while preserving single-claim and
     cached-view `A11y::replay` invariants.
   - `third_party/gpui-base` (`src/tabs.rs`): added `Tabs::on_focus_tab(index)`
     for keyboard arrow/`Home`/`End` scroll reveal (used by vertical
     `folder-rail` and `TabBar`) and `#[doc(hidden)] Tabs::reversed_children`
     so RTL scrolling strips keep logical key order and indices.
   - `third_party/gpui-component` (`src/tab/tab_bar.rs`): added
     `TabBar::aria_label(...)` forwarded to `gpui_base::Tabs` and wired
     `TabReveal` into `on_focus_tab` with `reversed_children(rtl)`.
   - All three vendored changes are documented in their respective
     `QUILL-CHANGES.md` files and tested in `third_party/gpui-base/src/tabs.rs`
     and `src/ui/a11y_tab_descendant_tests.rs`.

## Out of this slice

- Search combobox focus, no-expand-on-Tab, per-section `Role::ListBox`,
  `search_tab_strip` migration, and Recents delete live in
  `chat-list-a11y-search-combobox`.
- `aria_live`, read-only/channel/forum `focus_opened_chat`,
  `main_menu_grid`, `Contacts`/`Calls`, and window landmarks remain deferred.
