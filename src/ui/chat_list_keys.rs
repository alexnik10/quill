//! Keyboard navigation of the chat list and of its search results.
//!
//! Telegram Desktop (`Dialogs::InnerWidget::processKeyDispatch`,
//! `selectSkip`, `selectSkipPage`, `chooseRow` in
//! dialogs/dialogs_inner_widget.cpp): with the chat list focused, Up and
//! Down move the selected row, Page Up and Page Down move it by a page,
//! Home and End jump to the ends, and Enter opens it (the first row when
//! none is selected, `Widget::submit`). The selected row is the one the
//! pointer selects too (`_selected`), painted with the hover fill; a mouse
//! move over the list takes the selection back. With the search field
//! focused, Up, Down and the page keys move through the results and Enter
//! opens the selected one; Home and End stay with the field.
//!
//! Escape follows the same file and history/history_widget.cpp: in the chat
//! it closes the chat and focuses the list (`HistoryWidget::escape` →
//! `MainWidget::handleHistoryBack`); in the list it leaves the archive, then
//! goes back to the open chat (`Widget::escape` → `dialogsCancelled`), and
//! with no chat open returns to the first folder.
#![deny(clippy::indexing_slicing)]

use super::app::{ChatListFilter, QuillApp};
use super::chat_list_pick::Pick;
use super::chat_row::{ChatListItem, chat_row_height};
use crate::ui::chat_list_state::SidebarTab;
use crate::ui::recording_leave::MoveTo;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};
use quill::top_people::StripKey;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

actions!(
    quill_ui,
    [
        /// Chat list or search field focused: select the row above.
        ChatListUp,
        /// Chat list or search field focused: select the row below.
        ChatListDown,
        /// Chat list or search field focused: select a page up.
        ChatListPageUp,
        /// Chat list or search field focused: select a page down.
        ChatListPageDown,
        /// Chat list focused: select the first row.
        ChatListHome,
        /// Chat list focused: select the last row.
        ChatListEnd,
        /// Chat list focused: open the selected row (the first when none is).
        ChatListOpen,
        /// Chat list focused in multi-select mode: toggle the highlighted chat's check.
        ChatListToggleSelect,
        /// Chat list focused: open the highlighted chat in a new window.
        ChatListOpenNewWindow,
        /// Search field focused: step left in the top-people strip.
        ChatListLeft,
        /// Search field focused: step right in the top-people strip.
        ChatListRight,
    ]
);

#[cfg(target_os = "macos")]
pub(in crate::ui) const OPEN_NEW_WINDOW_CHORD: &str = "cmd-enter";
#[cfg(not(target_os = "macos"))]
pub(in crate::ui) const OPEN_NEW_WINDOW_CHORD: &str = "ctrl-enter";

/// Key context of `#chat-rows` (tracked by `ChatListUi::focus_chat_list`).
pub(in crate::ui) const CHAT_LIST_CONTEXT: &str = "QuillChatList";
/// Key context of the wrapper around the chat list's search field.
pub(super) const CHAT_SEARCH_CONTEXT: &str = "QuillChatSearch";
/// The search field itself. These bindings tie with the field's own
/// `Input` bindings on depth, so they are installed after `gpui_kit::init`
/// and win; each handler propagates when it has nothing to do, which lets
/// the field's binding run next.
const CHAT_SEARCH_INPUT_CONTEXT: &str = "QuillChatSearch > Input";

/// The chat list's keys. Not user-rebindable, like tdesktop's (they are
/// widget keys there, not `Shortcuts` commands).
pub(super) fn chat_list_bindings() -> Vec<KeyBinding> {
    let list = Some(CHAT_LIST_CONTEXT);
    let search = Some(CHAT_SEARCH_INPUT_CONTEXT);
    vec![
        KeyBinding::new("up", ChatListUp, list),
        KeyBinding::new("down", ChatListDown, list),
        KeyBinding::new("pageup", ChatListPageUp, list),
        KeyBinding::new("pagedown", ChatListPageDown, list),
        KeyBinding::new("home", ChatListHome, list),
        KeyBinding::new("end", ChatListEnd, list),
        KeyBinding::new("enter", ChatListOpen, list),
        KeyBinding::new("space", ChatListToggleSelect, list),
        KeyBinding::new(OPEN_NEW_WINDOW_CHORD, ChatListOpenNewWindow, list),
        // The field keeps Home and End for its caret. Enter opens the
        // selected result and consumes the keystroke (propagating only when
        // an IME composition is active) so `TextareaState::enter`'s own
        // `cx.propagate()` cannot fall through to inserting a literal newline
        // (kept here rather than editing the hotspot `on_screen.rs`).
        KeyBinding::new("up", ChatListUp, search),
        KeyBinding::new("down", ChatListDown, search),
        KeyBinding::new("pageup", ChatListPageUp, search),
        KeyBinding::new("pagedown", ChatListPageDown, search),
        KeyBinding::new("enter", ChatListOpen, search),
        KeyBinding::new("left", ChatListLeft, search),
        KeyBinding::new("right", ChatListRight, search),
    ]
}

/// One navigation key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NavKey {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

/// A selectable row of the chat list, by identity (the list reorders under
/// the selection as messages arrive).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ListRow {
    /// The "Archived chats" row or its collapsed bar.
    Archive,
    Chat(ChatId),
    Community(i64),
}

/// A selectable search result or list-continuation button, by identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SearchRow {
    Chat(ChatId),
    PublicChat(ChatId),
    Message(ChatId, MessageId),
    /// A person of the top-people strip.
    Top(ChatId),
    /// "Show more" / "Show less" under "Channels you joined".
    ChannelsToggle,
    /// "Couldn't load more — Try again" at the end of a paged search list.
    LoadMore,
    /// A mini-app bot on the `Apps` search tab.
    App(i64),
    /// "Retry" button on the `Apps` search tab after a failed load.
    AppsRetry,
    /// "Search public stories for #tag" action button in `Public stories`.
    StorySearchGo,
    /// A found public story `(poster_chat_id, story_id)` in `Public stories`.
    Story(ChatId, i32),
}

/// Follow-up highlight/scroll adjustment to apply on the next `sidebar_chats`
/// pass once `self.chat_list.items` has been rebuilt for the active view, or
/// on the next `chat_list_focus_in` handoff.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) enum ListViewFocus {
    #[default]
    None,
    RevealSelected,
    ReenterView,
    PreserveScrollOnFocus,
}

/// Window bounds recorded for one rendered search row: `row` is the item's
/// own rect (row height and context-menu anchoring); `heading` holds the
/// section heading rect on row 0 so upward scroll reveals it even after an
/// inner viewport (`found_scroll`) shifts `row`.
#[derive(Clone, Copy, Debug)]
pub(in crate::ui) struct SearchRowBounds {
    pub(in crate::ui) row: Bounds<Pixels>,
    pub(in crate::ui) heading: Option<Bounds<Pixels>>,
}

impl SearchRowBounds {
    pub(in crate::ui) fn reveal(&self) -> Bounds<Pixels> {
        self.heading
            .map_or(self.row, |heading| heading.union(&self.row))
    }
}

/// Follow-up highlight for the first search-results render after `Down`
/// opened an empty closed search field before rows arrived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) enum SearchInitialFocus {
    #[default]
    None,
    FirstRow,
}

/// The selection state (a `ChatListUi` field).
#[derive(Default)]
pub(crate) struct ChatListKeys {
    /// The chat list's selection: the row the keys selected (painted until
    /// the mouse moves over the list) and the row under the pointer, which
    /// the keys move from and Enter opens.
    list: Pick<ListRow>,
    /// The same for the search results. Stored in a `Cell` so render-time
    /// lazy `SearchInitialFocus::FirstRow` resolution needs no `&mut self` or
    /// `RefCell`.
    search: Cell<Pick<SearchRow>>,
    /// The item indexes the chat list's last frame laid out (start, end).
    rendered_items: Cell<(usize, usize)>,
    /// Last known selectable index of `list.keys()`, used to clamp to a
    /// neighbor when the highlighted row disappears from the current view.
    list_index: Option<usize>,
    /// Follow-up focus/scroll action once the next `items` build completes
    /// (`RevealSelected` for restoring `Archive`/`Community` highlight on
    /// `Escape`, `ReenterView` when `#chat-rows` stays focused across a view
    /// switch, `PreserveScrollOnFocus` when scroll-collapsing `#story-tray`
    /// hands focus to `#chat-rows` without changing its scroll position).
    view_focus: ListViewFocus,
    /// Deferred row-0 selection when `Down` opened a cold empty search field.
    search_initial_focus: Cell<SearchInitialFocus>,
    /// Frame-scoped guard so at most one search option claims
    /// `aria_active_descendant_for` per frame.
    search_active_claimed: Cell<bool>,
    /// The results in the order the last frame drew them. A `Cell` that is
    /// taken and put back, so there is no borrow to clash with the render
    /// that fills it.
    search_order: Cell<Vec<SearchRow>>,
    /// Where the last frame laid each result out (window coordinates).
    search_bounds: Rc<Cell<HashMap<SearchRow, SearchRowBounds>>>,
}

impl ChatListKeys {
    /// The list laid out the items in `range` this frame.
    pub(super) fn note_rendered_items(&self, range: &std::ops::Range<usize>) {
        self.rendered_items.set((range.start, range.end));
    }

    pub(super) fn rendered_item_range(&self) -> std::ops::Range<usize> {
        let (start, end) = self.rendered_items.get();
        start..end
    }

    /// The keys put the selection on `row`.
    pub(super) fn list_highlighted(&self, row: ListRow) -> bool {
        self.list.keys() == Some(row)
    }

    pub(super) fn list_keyboard(&self) -> Option<ListRow> {
        self.list.keys()
    }

    pub(super) fn list_index(&self) -> Option<usize> {
        self.list_index
    }

    pub(super) fn set_list_index(&mut self, index: Option<usize>) {
        self.list_index = index;
    }

    pub(super) fn select_list_keyboard(&mut self, row: ListRow, index: Option<usize>) {
        self.list.select_by_keys(row);
        self.list_index = index;
        self.clear_reenter_view();
    }

    pub(super) fn drop_list_keyboard(&mut self) {
        self.list.drop_keys();
        self.list_index = None;
    }

    pub(super) fn mouse_moved(&mut self) -> bool {
        let list = self.list.mouse_moved();
        if list {
            self.list_index = None;
        }
        let mut search_pick = self.search.get();
        let search = search_pick.mouse_moved();
        self.search.set(search_pick);
        self.clear_search_initial_focus();
        list || search
    }

    pub(super) fn select_and_reveal(&mut self, row: ListRow) {
        self.select_list_keyboard(row, None);
        self.view_focus = ListViewFocus::RevealSelected;
    }

    pub(super) fn request_reenter_view(&mut self) {
        self.view_focus = ListViewFocus::ReenterView;
    }

    pub(super) fn request_preserve_scroll_on_focus(&mut self) {
        self.view_focus = ListViewFocus::PreserveScrollOnFocus;
    }

    pub(super) fn take_preserve_scroll_on_focus(&mut self) -> bool {
        if matches!(self.view_focus, ListViewFocus::PreserveScrollOnFocus) {
            self.view_focus = ListViewFocus::None;
            true
        } else {
            false
        }
    }

    pub(super) fn clear_reenter_view(&mut self) {
        if matches!(self.view_focus, ListViewFocus::ReenterView) {
            self.view_focus = ListViewFocus::None;
        }
    }

    pub(super) fn has_view_focus(&self) -> bool {
        matches!(
            self.view_focus,
            ListViewFocus::RevealSelected | ListViewFocus::ReenterView
        )
    }

    pub(super) fn take_view_focus(&mut self) -> ListViewFocus {
        match self.view_focus {
            ListViewFocus::RevealSelected | ListViewFocus::ReenterView => {
                std::mem::take(&mut self.view_focus)
            }
            ListViewFocus::None | ListViewFocus::PreserveScrollOnFocus => ListViewFocus::None,
        }
    }

    /// Forget view-local keyboard highlight and index when switching chat-list
    /// views, and request focus-in reconciliation if `#chat-rows` stays focused.
    pub(in crate::ui) fn on_view_changed(&mut self) {
        self.drop_list_keyboard();
        self.view_focus = ListViewFocus::ReenterView;
    }

    /// Whether the keys have selected a chat row.
    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn has_list_selection(&self) -> bool {
        self.list.keys().is_some()
    }

    /// The selection Enter opens: the keys', else the pointer's, while it
    /// is still among the results.
    pub(in crate::ui) fn search_selection(&self) -> Option<SearchRow> {
        let order = self.search_order.take();
        let selection = self
            .search
            .get()
            .current()
            .filter(|row| order.contains(row));
        self.search_order.set(order);
        selection
    }

    pub(in crate::ui) fn search_current(&self) -> Option<SearchRow> {
        self.search.get().current()
    }

    pub(in crate::ui) fn search_keyboard(&self) -> Option<SearchRow> {
        self.search.get().keys()
    }

    pub(in crate::ui) fn set_search_keyboard(&self, row: Option<SearchRow>) {
        self.search_initial_focus.set(SearchInitialFocus::None);
        let mut pick = self.search.get();
        match row {
            Some(row) => pick.select_by_keys(row),
            None => pick.drop_keys(),
        }
        self.search.set(pick);
    }

    fn hover_search_row(&self, row: SearchRow, hovered: bool) {
        let mut pick = self.search.get();
        pick.hover(row, hovered);
        self.search.set(pick);
    }

    /// Clear search selection, deferred initial focus, and cached frame
    /// order/bounds so stale rows from a closed search or previous tab cannot
    /// be activated before the next frame renders.
    pub(in crate::ui) fn clear_search(&self) {
        self.search.set(Pick::None);
        self.search_initial_focus.set(SearchInitialFocus::None);
        self.search_order.set(Vec::new());
        self.search_bounds.set(HashMap::new());
    }

    /// Clear cached frame order/bounds when the search query changes while
    /// keeping pointer hover state intact.
    pub(in crate::ui) fn clear_search_layout(&self) {
        self.search_order.set(Vec::new());
        self.search_bounds.set(HashMap::new());
    }

    pub(in crate::ui) fn arm_search_initial_first_row(&self) {
        self.search_initial_focus.set(SearchInitialFocus::FirstRow);
    }

    pub(in crate::ui) fn clear_search_initial_focus(&self) {
        self.search_initial_focus.set(SearchInitialFocus::None);
    }

    /// Returns `true` for the first option in this frame to claim
    /// `aria_active_descendant_for`, preventing duplicate claims.
    pub(in crate::ui) fn claim_search_active_descendant(&self) -> bool {
        !self.search_active_claimed.replace(true)
    }

    /// The results in the order the last frame drew them.
    pub(in crate::ui) fn search_order(&self) -> Vec<SearchRow> {
        let order = self.search_order.take();
        let copy = order.clone();
        self.search_order.set(order);
        copy
    }

    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn search_highlight(&self) -> Option<SearchRow> {
        self.search.get().keys()
    }

    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn search_rows(&self) -> Vec<SearchRow> {
        self.search_order()
    }

    /// The search results are about to be drawn: start their order and
    /// bounds afresh.
    pub(super) fn begin_search_rows(&self) {
        self.search_order.set(Vec::new());
        self.search_bounds.set(HashMap::new());
        self.search_active_claimed.set(false);
    }

    /// Register `row` in this frame's visual order, lazily consuming
    /// `SearchInitialFocus::FirstRow` onto the first rendered row while
    /// `search_input_focused` is true, and return whether `row` is highlighted.
    pub(in crate::ui) fn register_search_row(
        &self,
        row: SearchRow,
        search_input_focused: bool,
    ) -> bool {
        let mut order = self.search_order.take();
        order.push(row);
        self.search_order.set(order);
        if search_input_focused && self.search_initial_focus.get() == SearchInitialFocus::FirstRow {
            self.search_initial_focus.set(SearchInitialFocus::None);
            let mut pick = self.search.get();
            pick.select_by_keys(row);
            self.search.set(pick);
        }
        self.search.get().keys() == Some(row)
    }

    /// The laid-out bounds of one result, if the last frame drew it.
    pub(in crate::ui) fn search_bounds_of(&self, row: &SearchRow) -> Option<SearchRowBounds> {
        let bounds = self.search_bounds.take();
        let found = bounds.get(row).copied();
        self.search_bounds.set(bounds);
        found
    }

    /// Shared handle to the frame's search-row bounds map (used by search
    /// section prepaint recorders in `search_ui::a11y`).
    pub(in crate::ui) fn search_bounds_store(
        &self,
    ) -> Rc<Cell<HashMap<SearchRow, SearchRowBounds>>> {
        self.search_bounds.clone()
    }
}

/// Where `key` moves the selection among `len` rows, or `None` when it
/// stays. `page` is how many rows fit the viewport (tdesktop: viewport
/// height / row height). `filtered` is the search state, where a page key
/// skips like the arrows (`selectSkipPage` → `selectSkip`).
pub(super) fn step(
    key: NavKey,
    current: Option<usize>,
    len: usize,
    page: usize,
    filtered: bool,
) -> Option<usize> {
    let last = len.checked_sub(1)?;
    // `selectSkip`: nothing selected selects the first row, whatever the
    // direction; otherwise the move clamps at both ends.
    let skip = |back: bool, by: usize| match current {
        None => 0,
        Some(cur) => {
            let cur = cur.min(last);
            if back {
                cur.saturating_sub(by)
            } else {
                cur.saturating_add(by).min(last)
            }
        }
    };
    match key {
        NavKey::Up => Some(skip(true, 1)),
        NavKey::Down => Some(skip(false, 1)),
        NavKey::Home => Some(skip(true, len)),
        NavKey::End => Some(skip(false, len)),
        NavKey::PageUp if filtered => Some(skip(true, page)),
        NavKey::PageDown if filtered => Some(skip(false, page)),
        // The default list's `selectSkipPage`: nothing selected selects the
        // first row going down (and nothing going up); the downward walk
        // counts the row it starts on, so it lands `page - 1` rows on.
        NavKey::PageDown => {
            let from = current.unwrap_or(0).min(last);
            Some(from.saturating_add(page.saturating_sub(1)).min(last))
        }
        NavKey::PageUp => current.map(|cur| cur.min(last).saturating_sub(page)),
    }
}

/// How many rows of `row` height fit `viewport` (`pixels / _st->height`).
pub(super) fn rows_per_page(viewport: Pixels, row: Pixels) -> usize {
    let row = f32::from(row);
    let viewport = f32::from(viewport);
    if row.is_nan() || row <= 0.0 || !viewport.is_finite() || viewport <= 0.0 {
        return 0;
    }
    // Truncating like tdesktop's integer division; `as` saturates.
    (viewport / row).floor() as usize
}

impl ChatListItem {
    /// The selectable row this item is (the stories strip is not a row).
    pub(super) fn list_row(&self) -> Option<ListRow> {
        match self {
            ChatListItem::Chat { id, .. } => Some(ListRow::Chat(*id)),
            ChatListItem::ArchiveRow { .. } | ChatListItem::ArchiveBar => Some(ListRow::Archive),
            ChatListItem::Community { community_id, .. } => Some(ListRow::Community(*community_id)),
            ChatListItem::StoryStrip => None,
        }
    }
}

/// The selectable rows of the chat list with their item index, top to
/// bottom.
pub(super) fn list_rows(items: &[ChatListItem]) -> Vec<(usize, ListRow)> {
    items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| Some((index, item.list_row()?)))
        .collect()
}

/// Which list the keys drive.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    List,
    Search,
}

impl QuillApp {
    /// The list the keys drive now, or `None` when the chat list does not
    /// have the keyboard (the key then goes to the next binding).
    pub(super) fn chat_list_key_scope(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Scope> {
        if self.sidebar_overlay_blocked(window, cx) || self.chat_list.tab != SidebarTab::Chats {
            return None;
        }
        if self.search_is_open() {
            let field_focused = self
                .search_ui
                .input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            return field_focused.then_some(Scope::Search);
        }
        self.chat_list
            .focus_chat_list
            .is_focused(window)
            .then_some(Scope::List)
    }

    /// Up, Down, Page Up, Page Down, Home or End in the chat list.
    pub(super) fn chat_list_nav(
        &mut self,
        key: NavKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.chat_list_key_scope(window, cx) {
            Some(Scope::List) => self.step_list_selection(key, cx),
            Some(Scope::Search) => {
                if !self.nav_top_people(key, cx) {
                    self.step_search_selection(key, cx);
                }
            }
            None => {
                if !self.handle_closed_search_nav(key, window, cx) {
                    cx.propagate();
                }
            }
        }
    }

    /// Left or Right in the search field: the top-people strip takes them
    /// while it shows, else the field keeps its caret.
    pub(super) fn chat_list_sideways(
        &mut self,
        key: StripKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_list_key_scope(window, cx) == Some(Scope::Search)
            && self.sideways_top_people(key, cx)
        {
            return;
        }
        cx.propagate();
    }

    /// Enter in the chat list or search field: open the selected row, or
    /// select and open the first one.
    pub(super) fn chat_list_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.chat_list_key_scope(window, cx) {
            Some(Scope::List) => self.open_list_selection(window, cx),
            Some(Scope::Search) => {
                if self
                    .search_ui
                    .input
                    .update(cx, |input, cx| input.marked_text_range(window, cx))
                    .is_some()
                {
                    cx.propagate();
                    return;
                }
                self.activate_first_search_result(window, cx);
            }
            None => {
                if !self.handle_closed_search_open(window, cx) {
                    cx.propagate();
                }
            }
        }
    }

    /// Space in the chat list: toggle the highlighted chat's check in
    /// multi-select mode (no-op on Archive/Community); outside multi-select,
    /// propagate so global bindings (Quick Look, story pause) keep working.
    pub(super) fn chat_list_toggle_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_list_key_scope(window, cx) != Some(Scope::List) || !self.selecting_chats() {
            cx.propagate();
            return;
        }
        let rows = list_rows(&self.chat_list.items);
        if let Some(ListRow::Chat(id)) = self
            .list_current(&rows)
            .filter(|row| rows.iter().any(|(_, candidate)| candidate == row))
        {
            self.toggle_chat_selected(id, cx);
            self.notify_sidebar(cx);
        }
    }

    /// Cmd/Ctrl+Enter in the chat list: open the highlighted chat in a new
    /// window (inactive in multi-select mode and on Archive/Community rows).
    pub(super) fn chat_list_open_new_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_list_key_scope(window, cx) != Some(Scope::List) {
            cx.propagate();
            return;
        }
        if self.selecting_chats() {
            return;
        }
        let rows = list_rows(&self.chat_list.items);
        if let Some(ListRow::Chat(id)) = self
            .list_current(&rows)
            .filter(|row| rows.iter().any(|(_, candidate)| candidate == row))
        {
            self.open_chat_in_new_window(id, window, cx);
        }
    }

    /// The row Enter opens and the arrows move from: the keys' row, else
    /// the pointer's while that row is still laid out. A virtual list unmounts
    /// a row that scrolls away without a hover-out, so the pointer's row is
    /// trusted only inside the window of items the last frame drew.
    pub(super) fn list_current(&self, rows: &[(usize, ListRow)]) -> Option<ListRow> {
        let pick = self.chat_list.keys.list;
        pick.keys().or_else(|| {
            let row = pick.pointer()?;
            let (item, _) = rows.iter().find(|(_, candidate)| *candidate == row)?;
            let (start, end) = self.chat_list.keys.rendered_items.get();
            (start..end).contains(item).then_some(row)
        })
    }

    fn step_list_selection(&mut self, key: NavKey, cx: &mut Context<Self>) {
        let rows = list_rows(&self.chat_list.items);
        let current = self
            .list_current(&rows)
            .and_then(|row| rows.iter().position(|(_, candidate)| *candidate == row));
        let page = rows_per_page(
            self.chat_list.scroll.bounds().size.height,
            chat_row_height(false, self.appearance.preview_lines, &self.shape()),
        );
        let Some(next) = step(key, current, rows.len(), page, false) else {
            return;
        };
        let Some(&(item, row)) = rows.get(next) else {
            return;
        };
        self.chat_list.keys.select_list_keyboard(row, Some(next));
        // tdesktop `scrollToDefaultSelected`: the least scroll that shows
        // the row.
        self.chat_list
            .scroll
            .scroll_to_item(item, ScrollStrategy::Nearest);
        self.notify_sidebar(cx);
    }

    /// Put the keyboard selection on `row` and scroll it into view when the
    /// list shows it.
    pub(super) fn select_list_row(&mut self, row: ListRow) {
        let found = list_rows(&self.chat_list.items)
            .into_iter()
            .enumerate()
            .find(|(_, (_, candidate))| *candidate == row);
        self.chat_list
            .keys
            .select_list_keyboard(row, found.map(|(sel_ix, _)| sel_ix));
        if let Some((_, (item, _))) = found {
            self.chat_list
                .scroll
                .scroll_to_item(item, ScrollStrategy::Nearest);
        }
    }

    fn open_list_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = list_rows(&self.chat_list.items);
        let selected = self.list_current(&rows).and_then(|row| {
            rows.iter()
                .copied()
                .find(|(_, candidate)| *candidate == row)
        });
        let row = match selected {
            Some((item, row)) => {
                if !self.chat_list.keys.rendered_item_range().contains(&item) {
                    self.chat_list
                        .scroll
                        .scroll_to_item(item, ScrollStrategy::Nearest);
                }
                row
            }
            None => {
                // `Widget::submit`: `selectSkip(1)`, then `chooseRow`.
                let Some(&(item, first)) = rows.first() else {
                    return;
                };
                self.chat_list.keys.select_list_keyboard(first, Some(0));
                self.chat_list
                    .scroll
                    .scroll_to_item(item, ScrollStrategy::Nearest);
                first
            }
        };
        // The selection stays where it is (tdesktop keeps `_selected`), so
        // Escape from the chat comes back to it.
        self.activate_list_row(row, window, cx);
    }

    /// `HistoryWidget::setInnerFocus`: a chat opened by key, click or
    /// notification hands the keys to its composer, or to the conversation
    /// history for a read-only Newsfeed channel so Escape returns cleanly.
    /// Other chats without a composer leave focus where it is.
    pub(super) fn focus_opened_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.session().is_some_and(|s| s.open_chat_id().is_some());
        if open && self.composer_available(self.pane_mode()) {
            self.composer
                .update(cx, |input, cx| input.focus(window, cx));
        } else if open && self.has_newsfeed_return() {
            window.focus(&self.message_ui.history_focus, cx);
        }
    }

    /// A click on `chat` in the list or its search: when the chat opened in
    /// this window, its composer takes the keys as from the keyboard
    /// (tdesktop `MainWidget::showHistory` → `setInnerFocus`).
    pub(super) fn focus_clicked_chat(
        &mut self,
        chat: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_chat_id() == Some(chat) {
            self.focus_opened_chat(window, cx);
        }
    }

    /// Close the open chat and give the list the keyboard (Escape in the
    /// chat, and the one-column back button).
    pub(super) fn back_to_chat_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hold_move(MoveTo::Elsewhere, cx, Self::back_to_chat_list) {
            return;
        }
        if let Some(chat) = self.session().and_then(|s| s.open_chat_id()) {
            // The closed chat's row becomes the selection (tdesktop
            // keeps `_selected` on it), the one state the list paints
            // and the next key steps from.
            self.select_list_row(ListRow::Chat(chat));
            self.leave_open_chat(window, cx);
            self.focus_chat_list(window, cx);
        }
    }

    /// Escape with no layer open.
    pub(super) fn escape_to_chat_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcut_blocked(window, cx) || self.windows.scope.is_some() {
            return;
        }
        let open = self.session().and_then(|s| s.open_chat_id());
        if !self.focus_sidebar.contains_focused(window, cx) {
            // `HistoryWidget::escape` → `handleHistoryBack`: close the chat
            // (`clearSectionStack`) and give the list the keyboard; in a
            // one-column forum the topic list comes first.
            self.step_back(window, cx);
            return;
        }
        // `Widget::escape`: leave the opened folder (Quill's archive view)
        // or community, else go back to the open chat, else to the first
        // folder.
        if self.chat_list.view.filter() == ChatListFilter::Archived {
            self.set_chat_list_view(ChatListFilter::All, self.chat_list.view.folder());
            self.chat_list.keys.select_and_reveal(ListRow::Archive);
            self.focus_chat_list(window, cx);
            cx.notify();
        } else if let ChatListFilter::Community(community_id) = self.chat_list.view.filter() {
            self.exit_community_chat_list_mode(cx);
            self.chat_list
                .keys
                .select_and_reveal(ListRow::Community(community_id));
            self.focus_chat_list(window, cx);
            cx.notify();
        } else if open.is_some() {
            self.focus_opened_chat(window, cx);
        } else if self.chat_list.view.folder().is_some() {
            self.open_folder_tab(None, cx);
        }
    }

    /// Paint a list row the keys selected, attach its AccessKit set position,
    /// active-descendant marker and actions, and track the pointer's row.
    pub(super) fn chat_list_nav_row<E>(
        &self,
        row: E,
        key: ListRow,
        open: bool,
        pos_in_set: usize,
        cx: &mut Context<Self>,
    ) -> E
    where
        E: IntoElement + Styled + StatefulInteractiveElement,
    {
        let highlighted = self.chat_list.keys.list_highlighted(key);
        let open = open.then(|| self.shape().chat_row_open_fill);
        let row = row
            .when(highlighted, |row| row.bg(nav_fill(open, cx.theme())))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, _, _| {
                this.chat_list.keys.list.hover(key, *hovered);
            }));
        self.attach_chat_list_row_a11y(row, key, pos_in_set, highlighted, cx)
    }

    /// Paint a search result the keys selected, attach its AccessKit option
    /// semantics and actions, and track the pointer's row.
    pub(super) fn chat_search_nav_row(
        &self,
        row: Stateful<Div>,
        key: SearchRow,
        pos_in_set: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let search_input_focused = self
            .search_ui
            .input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let highlighted = self
            .chat_list
            .keys
            .register_search_row(key, search_input_focused);
        let row = row
            .when(highlighted, |row| row.bg(nav_fill(None, cx.theme())))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, _, _| {
                this.chat_list.keys.hover_search_row(key, *hovered);
            }));
        self.attach_search_row_a11y(row, key, pos_in_set, highlighted, window, cx)
    }

    /// A mouse move over the list or the results hands the selection back
    /// to the pointer (tdesktop `mouseMoveEvent` → `selectByMouse`).
    pub(super) fn chat_list_mouse_moved(&mut self, cx: &mut Context<Self>) {
        if self.chat_list.keys.mouse_moved() {
            self.notify_sidebar(cx);
        }
    }

    /// The sidebar root's chat-list and search action handlers.
    ///
    /// `CHAT_LIST_CONTEXT` lives on `#chat-rows` and `CHAT_SEARCH_INPUT_CONTEXT`
    /// lives on `search_ui.input`, while bubbling reaches this outer root across
    /// normal, Glass Bar, and folder-rail layouts.
    pub(super) fn chat_list_key_handlers(
        &self,
        list: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        list.on_action(cx.listener(|this, _: &ChatListUp, window, cx| {
            this.chat_list_nav(NavKey::Up, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChatListDown, window, cx| {
            this.chat_list_nav(NavKey::Down, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChatListPageUp, window, cx| {
            this.chat_list_nav(NavKey::PageUp, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChatListPageDown, window, cx| {
            this.chat_list_nav(NavKey::PageDown, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChatListHome, window, cx| {
            this.chat_list_nav(NavKey::Home, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChatListEnd, window, cx| {
            this.chat_list_nav(NavKey::End, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChatListOpen, window, cx| {
            this.chat_list_open(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChatListToggleSelect, window, cx| {
            this.chat_list_toggle_select(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChatListOpenNewWindow, window, cx| {
            this.chat_list_open_new_window(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChatListLeft, window, cx| {
            this.chat_list_sideways(StripKey::Left, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChatListRight, window, cx| {
            this.chat_list_sideways(StripKey::Right, window, cx);
        }))
    }

    /// Whether `#chat-rows` has keyboard focus and the last input came from
    /// the keyboard: `#chat-rows` then shows its focus ring.
    pub(super) fn chat_list_focus_visible(&self, window: &Window) -> bool {
        self.chat_list.focus_chat_list.is_focused(window) && window.last_input_was_keyboard()
    }
}

/// The selected row's fill: the hover fill of a row, or of the open chat's
/// row (tdesktop paints the keyboard selection as the pointer's).
fn nav_fill(open: Option<quill::style::OpenFill>, theme: &Theme) -> Hsla {
    if let Some(selected) = open {
        super::chat_row::open_row_hover_fill(selected, theme)
    } else {
        super::pressable::hover_fill(theme)
    }
}

#[cfg(test)]
mod tests {
    use super::{NavKey, rows_per_page, step};
    use gpui_kit::px;

    #[test]
    fn arrows_select_the_first_row_when_nothing_is_selected() {
        assert_eq!(step(NavKey::Down, None, 5, 3, false), Some(0));
        assert_eq!(step(NavKey::Up, None, 5, 3, false), Some(0));
        assert_eq!(step(NavKey::Up, None, 0, 3, false), None);
    }

    #[test]
    fn arrows_clamp_at_both_ends() {
        assert_eq!(step(NavKey::Down, Some(1), 5, 3, false), Some(2));
        assert_eq!(step(NavKey::Down, Some(4), 5, 3, false), Some(4));
        assert_eq!(step(NavKey::Up, Some(0), 5, 3, false), Some(0));
        assert_eq!(step(NavKey::Up, Some(3), 5, 3, false), Some(2));
        // A stale index past the end clamps first.
        assert_eq!(step(NavKey::Up, Some(9), 5, 3, false), Some(3));
    }

    #[test]
    fn home_and_end_jump_to_the_ends() {
        assert_eq!(step(NavKey::Home, Some(3), 5, 3, false), Some(0));
        assert_eq!(step(NavKey::End, Some(1), 5, 3, true), Some(4));
        // `selectSkip` with nothing selected picks the first row.
        assert_eq!(step(NavKey::End, None, 5, 3, false), Some(0));
    }

    #[test]
    fn page_keys_in_the_list_follow_select_skip_page() {
        // Down counts the starting row; up does not.
        assert_eq!(step(NavKey::PageDown, Some(2), 50, 10, false), Some(11));
        assert_eq!(step(NavKey::PageDown, None, 50, 10, false), Some(9));
        assert_eq!(step(NavKey::PageDown, Some(45), 50, 10, false), Some(49));
        assert_eq!(step(NavKey::PageUp, Some(20), 50, 10, false), Some(10));
        assert_eq!(step(NavKey::PageUp, Some(4), 50, 10, false), Some(0));
        assert_eq!(step(NavKey::PageUp, None, 50, 10, false), None);
        assert_eq!(step(NavKey::PageDown, Some(3), 50, 0, false), Some(3));
    }

    #[test]
    fn page_keys_in_search_skip_like_the_arrows() {
        assert_eq!(step(NavKey::PageDown, Some(2), 50, 10, true), Some(12));
        assert_eq!(step(NavKey::PageDown, None, 50, 10, true), Some(0));
        assert_eq!(step(NavKey::PageUp, Some(5), 50, 10, true), Some(0));
    }

    #[test]
    fn rows_per_page_truncates_and_survives_zero() {
        assert_eq!(rows_per_page(px(640.), px(62.)), 10);
        assert_eq!(rows_per_page(px(640.), px(0.)), 0);
        assert_eq!(rows_per_page(px(0.), px(62.)), 0);
        assert_eq!(rows_per_page(px(f32::NAN), px(62.)), 0);
    }
}
