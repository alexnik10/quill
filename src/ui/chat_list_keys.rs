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
        /// Search field focused: step left in the top-people strip.
        ChatListLeft,
        /// Search field focused: step right in the top-people strip.
        ChatListRight,
    ]
);

/// Key context of the chat list column (the sidebar that tracks
/// `QuillApp::focus_sidebar`).
pub(super) const CHAT_LIST_CONTEXT: &str = "QuillChatList";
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
        // The field keeps Home and End for its caret, and its own Enter
        // (`PressEnter`) opens the selected result.
        KeyBinding::new("up", ChatListUp, search),
        KeyBinding::new("down", ChatListDown, search),
        KeyBinding::new("pageup", ChatListPageUp, search),
        KeyBinding::new("pagedown", ChatListPageDown, search),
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

/// A selectable search result, by identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SearchRow {
    Chat(ChatId),
    PublicChat(ChatId),
    Message(ChatId, MessageId),
    /// A person of the top-people strip.
    Top(ChatId),
}

/// The selection state (a `ChatListUi` field).
#[derive(Default)]
pub(crate) struct ChatListKeys {
    /// The chat list's selection: the row the keys selected (painted until
    /// the mouse moves over the list) and the row under the pointer, which
    /// the keys move from and Enter opens.
    list: Pick<ListRow>,
    /// The same for the search results.
    search: Pick<SearchRow>,
    /// The item indexes the chat list's last frame laid out (start, end).
    rendered_items: Cell<(usize, usize)>,
    /// The results in the order the last frame drew them. A `Cell` that is
    /// taken and put back, so there is no borrow to clash with the render
    /// that fills it.
    search_order: Cell<Vec<SearchRow>>,
    /// Where the last frame laid each result out (window coordinates; the
    /// first result of a section includes its heading).
    search_bounds: Rc<Cell<HashMap<SearchRow, Bounds<Pixels>>>>,
}

impl ChatListKeys {
    /// The list laid out the items in `range` this frame.
    pub(super) fn note_rendered_items(&self, range: &std::ops::Range<usize>) {
        self.rendered_items.set((range.start, range.end));
    }

    /// The keys put the selection on `row`.
    pub(super) fn list_highlighted(&self, row: ListRow) -> bool {
        self.list.keys() == Some(row)
    }

    /// Whether the keys have selected a chat row.
    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn has_list_selection(&self) -> bool {
        self.list.keys().is_some()
    }

    pub(super) fn search_highlighted(&self, row: SearchRow) -> bool {
        self.search.keys() == Some(row)
    }

    /// The selection Enter opens: the keys', else the pointer's, while it
    /// is still among the results.
    pub(super) fn search_selection(&self) -> Option<SearchRow> {
        let order = self.search_order.take();
        let selection = self.search.current().filter(|row| order.contains(row));
        self.search_order.set(order);
        selection
    }

    /// The result the keys (not the pointer) selected.
    pub(in crate::ui) fn search_keyboard(&self) -> Option<SearchRow> {
        self.search.keys()
    }

    pub(in crate::ui) fn set_search_keyboard(&mut self, row: Option<SearchRow>) {
        match row {
            Some(row) => self.search.select_by_keys(row),
            None => self.search.drop_keys(),
        }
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
        self.search.keys()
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
    }

    pub(super) fn push_search_row(&self, row: SearchRow) {
        let mut order = self.search_order.take();
        order.push(row);
        self.search_order.set(order);
    }

    /// The laid-out bounds of one result, if the last frame drew it.
    fn search_bounds_of(&self, row: &SearchRow) -> Option<Bounds<Pixels>> {
        let bounds = self.search_bounds.take();
        let found = bounds.get(row).copied();
        self.search_bounds.set(bounds);
        found
    }

    /// A prepaint listener for a container whose children are exactly
    /// `rows`, with no heading (the top-people tiles).
    pub(in crate::ui) fn tiles_bounds_recorder(
        &self,
        rows: Vec<SearchRow>,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let store = self.search_bounds.clone();
        move |bounds, _, _| {
            let mut map = store.take();
            for (row, row_bounds) in rows.iter().zip(bounds.iter()) {
                map.insert(*row, *row_bounds);
            }
            store.set(map);
        }
    }

    /// A prepaint listener for one section of results: `rows` are its
    /// results in order, drawn after the section heading (child 0).
    pub(super) fn section_bounds_recorder(
        &self,
        rows: Vec<SearchRow>,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let store = self.search_bounds.clone();
        move |bounds, _, _| {
            let heading = bounds.first().copied();
            let mut map = store.take();
            for (index, (row, row_bounds)) in rows.iter().zip(bounds.iter().skip(1)).enumerate() {
                // tdesktop reveals a section's heading with its first row
                // (`scrollToFilteredSelected`, `searchedBarHeight`).
                let reveal = match heading {
                    Some(heading) if index == 0 => heading.union(row_bounds),
                    _ => *row_bounds,
                };
                map.insert(*row, reveal);
            }
            store.set(map);
        }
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
fn list_rows(items: &[ChatListItem]) -> Vec<(usize, ListRow)> {
    items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| Some((index, item.list_row()?)))
        .collect()
}

/// Which list the keys drive.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    List,
    Search,
}

impl QuillApp {
    /// The list the keys drive now, or `None` when the chat list does not
    /// have the keyboard (the key then goes to the next binding).
    fn chat_list_key_scope(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Scope> {
        if self.shortcut_blocked(window, cx) || self.chat_list.tab != SidebarTab::Chats {
            return None;
        }
        let list_focused = self.focus_sidebar.is_focused(window);
        if self.search_is_open() {
            let field_focused = self
                .search_ui
                .input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            return (list_focused || field_focused).then_some(Scope::Search);
        }
        list_focused.then_some(Scope::List)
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
            None => cx.propagate(),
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

    /// Enter in the chat list: open the selected row, or select and open
    /// the first one.
    pub(super) fn chat_list_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.chat_list_key_scope(window, cx) {
            Some(Scope::List) => self.open_list_selection(window, cx),
            Some(Scope::Search) => self.activate_first_search_result(window, cx),
            None => cx.propagate(),
        }
    }

    /// The row Enter opens and the arrows move from: the keys' row, else
    /// the pointer's while that row is still laid out. A virtual list unmounts
    /// a row that scrolls away without a hover-out, so the pointer's row is
    /// trusted only inside the window of items the last frame drew.
    fn list_current(&self, rows: &[(usize, ListRow)]) -> Option<ListRow> {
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
            chat_row_height(false, self.appearance.preview_lines, self.row_density()),
        );
        let Some(&(item, row)) =
            step(key, current, rows.len(), page, false).and_then(|next| rows.get(next))
        else {
            return;
        };
        self.chat_list.keys.list.select_by_keys(row);
        // tdesktop `scrollToDefaultSelected`: the least scroll that shows
        // the row.
        self.chat_list
            .scroll
            .scroll_to_item(item, ScrollStrategy::Nearest);
        self.notify_sidebar(cx);
    }

    /// Put the keyboard selection on `row` and scroll it into view when the
    /// list shows it.
    fn select_list_row(&mut self, row: ListRow) {
        self.chat_list.keys.list.select_by_keys(row);
        if let Some((item, _)) = list_rows(&self.chat_list.items)
            .into_iter()
            .find(|(_, candidate)| *candidate == row)
        {
            self.chat_list
                .scroll
                .scroll_to_item(item, ScrollStrategy::Nearest);
        }
    }

    fn open_list_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = list_rows(&self.chat_list.items);
        let selected = self
            .list_current(&rows)
            .filter(|row| rows.iter().any(|(_, candidate)| candidate == row));
        let row = match selected {
            Some(row) => row,
            None => {
                // `Widget::submit`: `selectSkip(1)`, then `chooseRow`.
                let Some(&(item, first)) = rows.first() else {
                    return;
                };
                self.chat_list.keys.list.select_by_keys(first);
                self.chat_list
                    .scroll
                    .scroll_to_item(item, ScrollStrategy::Nearest);
                first
            }
        };
        // The selection stays where it is (tdesktop keeps `_selected`), so
        // Escape from the chat comes back to it.
        match row {
            ListRow::Archive => self.open_archive_folder(cx),
            ListRow::Community(community_id) => {
                self.enter_community_chat_list_mode(community_id, cx)
            }
            ListRow::Chat(id) if self.selecting_chats() => {
                self.toggle_chat_selected(id, cx);
            }
            ListRow::Chat(id) => {
                self.select_listed_chat(id, window, cx);
                self.focus_opened_chat(window, cx);
            }
        }
        self.notify_sidebar(cx);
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

    fn step_search_selection(&mut self, key: NavKey, cx: &mut Context<Self>) {
        let order: Vec<SearchRow> = self
            .chat_list
            .keys
            .search_order()
            .into_iter()
            .filter(|row| !matches!(row, SearchRow::Top(_)))
            .collect();
        let keys = &self.chat_list.keys;
        let current = keys
            .search
            .current()
            .and_then(|row| order.iter().position(|candidate| *candidate == row));
        let row_height = order
            .first()
            .and_then(|row| keys.search_bounds_of(row).map(|b| b.size.height))
            .unwrap_or_else(|| {
                chat_row_height(false, self.appearance.preview_lines, self.row_density())
            });
        let page = rows_per_page(
            self.search_ui.results_scroll.bounds().size.height,
            row_height,
        );
        let Some(&row) =
            step(key, current, order.len(), page, true).and_then(|next| order.get(next))
        else {
            return;
        };
        self.chat_list.keys.search.select_by_keys(row);
        self.reveal_search_row(row);
        self.notify_sidebar(cx);
    }

    /// Scroll the results the least that shows `row` (tdesktop
    /// `scrollToFilteredSelected`).
    pub(in crate::ui) fn reveal_search_row(&self, row: SearchRow) {
        let Some(bounds) = self.chat_list.keys.search_bounds_of(&row) else {
            return;
        };
        let handle = &self.search_ui.results_scroll;
        let viewport = handle.bounds();
        let mut offset = handle.offset();
        if bounds.top() < viewport.top() {
            offset.y += viewport.top() - bounds.top();
        } else if bounds.bottom() > viewport.bottom() {
            offset.y -= bounds.bottom() - viewport.bottom();
        } else {
            return;
        }
        let floor = -handle.max_offset().y;
        if offset.y > px(0.) {
            offset.y = px(0.);
        } else if offset.y < floor {
            offset.y = floor;
        }
        handle.set_offset(offset);
    }

    /// The search result `row` was chosen by key: open it as a click would.
    pub(super) fn open_search_row(
        &mut self,
        row: SearchRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat_list.keys.search.clear();
        match row {
            SearchRow::Chat(id) | SearchRow::PublicChat(id) | SearchRow::Top(id) => {
                self.select_search_chat(id, window, cx)
            }
            SearchRow::Message(chat_id, message_id) => {
                self.select_search_message(chat_id, message_id, window, cx);
            }
        }
        self.focus_opened_chat(window, cx);
    }

    /// Close the open chat and give the list the keyboard (Escape in the
    /// chat, and the one-column back button).
    pub(super) fn back_to_chat_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.session().and_then(|s| s.open_chat_id()) {
            // The closed chat's row becomes the selection (tdesktop
            // keeps `_selected` on it), the one state the list paints
            // and the next key steps from.
            self.select_list_row(ListRow::Chat(chat));
            self.leave_open_chat(window, cx);
            window.focus(&self.focus_sidebar, cx);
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
            cx.notify();
        } else if matches!(self.chat_list.view.filter(), ChatListFilter::Community(_)) {
            self.exit_community_chat_list_mode(cx);
        } else if open.is_some() {
            self.focus_opened_chat(window, cx);
        } else if self.chat_list.view.folder().is_some() {
            self.open_folder_tab(None, cx);
        }
    }

    /// Paint a list row the keys selected, and track the pointer's row.
    pub(super) fn chat_list_nav_row<E>(
        &self,
        row: E,
        key: ListRow,
        open: bool,
        cx: &mut Context<Self>,
    ) -> E
    where
        E: IntoElement + Styled + StatefulInteractiveElement,
    {
        let highlighted = self.chat_list.keys.list_highlighted(key);
        let open = open.then(|| self.selected_row());
        row.when(highlighted, |row| row.bg(nav_fill(open, cx.theme())))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, _, _| {
                this.chat_list.keys.list.hover(key, *hovered);
            }))
    }

    /// Paint a search result the keys selected, and track the pointer's.
    pub(super) fn chat_search_nav_row(
        &self,
        row: Stateful<Div>,
        key: SearchRow,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let highlighted = self.chat_list.keys.search_highlighted(key);
        self.chat_list.keys.push_search_row(key);
        row.when(highlighted, |row| row.bg(nav_fill(None, cx.theme())))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, _, _| {
                this.chat_list.keys.search.hover(key, *hovered);
            }))
    }

    /// A mouse move over the list or the results hands the selection back
    /// to the pointer (tdesktop `mouseMoveEvent` → `selectByMouse`).
    pub(super) fn chat_list_mouse_moved(&mut self, cx: &mut Context<Self>) {
        let keys = &mut self.chat_list.keys;
        let list = keys.list.mouse_moved();
        let search = keys.search.mouse_moved();
        if list || search {
            self.notify_sidebar(cx);
        }
    }

    /// The chat list column's key context and handlers.
    pub(super) fn chat_list_key_handlers(
        &self,
        list: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        list.key_context(CHAT_LIST_CONTEXT)
            .on_action(cx.listener(|this, _: &ChatListUp, window, cx| {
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
            .on_action(cx.listener(|this, _: &ChatListLeft, window, cx| {
                this.chat_list_sideways(StripKey::Left, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChatListRight, window, cx| {
                this.chat_list_sideways(StripKey::Right, window, cx);
            }))
    }

    /// Whether the list column has the keyboard and the last input came
    /// from it: the list (or the results) then shows the focus ring.
    pub(super) fn chat_list_focus_visible(&self, window: &Window) -> bool {
        self.focus_sidebar.is_focused(window) && window.last_input_was_keyboard()
    }
}

/// The selected row's fill: the hover fill of a row, or of the open chat's
/// row (tdesktop paints the keyboard selection as the pointer's).
fn nav_fill(open: Option<quill::layout_style::SelectedRow>, theme: &Theme) -> Hsla {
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
