//! Global search accessibility, no-expand-on-Tab focus lifecycle, combobox
//! option actions, keyboard context menus, and row label adapters.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::chat_list_keys::{
    ChatListKeys, NavKey, Scope, SearchInitialFocus, SearchRow, SearchRowBounds, rows_per_page,
    step,
};
use crate::ui::chat_list_state::SidebarTab;
use crate::ui::chat_row::chat_row_height;
use crate::ui::menu_states::ChatMenuState;
use gpui_kit::component::input::InputEvent;
use quill::chat_row_a11y::{
    SearchChatA11yInput, format_search_chat_label, format_search_media_label,
    format_search_message_label,
};
use quill::telegram::envelope::ChatKind;

impl ChatListKeys {
    /// A prepaint listener for a pure list container whose direct children are
    /// `rows` (no heading child).
    pub(in crate::ui) fn tiles_bounds_recorder(
        &self,
        rows: Vec<SearchRow>,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let store = self.search_bounds_store();
        move |bounds, _, _| {
            let mut map = store.take();
            for (row, row_bounds) in rows.iter().zip(bounds.iter()) {
                map.insert(
                    *row,
                    SearchRowBounds {
                        row: *row_bounds,
                        reveal: *row_bounds,
                    },
                );
            }
            store.set(map);
        }
    }

    /// A prepaint listener for a section wrapper whose child 0 is the section
    /// heading and child 1 is the inner `ListBox` (already recorded by
    /// `tiles_bounds_recorder` before this outer listener runs).
    pub(in crate::ui) fn heading_bounds_recorder(
        &self,
        first: SearchRow,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let store = self.search_bounds_store();
        move |bounds, _, _| {
            let Some(heading) = bounds.first().copied() else {
                return;
            };
            let mut map = store.take();
            if let Some(entry) = map.get_mut(&first) {
                entry.reveal = heading.union(&entry.reveal);
            }
            store.set(map);
        }
    }

    /// Prepaint listener for `#search-frequent`: unions the heading onto row 0
    /// in expanded grid mode, and falls back to `heading.union(strip)` for
    /// collapsed horizontal mode where `track_scroll` skips `children_bounds`.
    pub(in crate::ui) fn frequent_heading_bounds_recorder(
        &self,
        rows: Vec<SearchRow>,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let store = self.search_bounds_store();
        move |bounds, _, _| {
            let Some(heading) = bounds.first().copied() else {
                return;
            };
            let mut map = store.take();
            if let Some(first) = rows.first()
                && let Some(entry) = map.get_mut(first)
            {
                entry.reveal = heading.union(&entry.reveal);
            } else if let Some(strip) = bounds.get(1).copied() {
                let reveal = heading.union(&strip);
                for row in &rows {
                    map.entry(*row)
                        .or_insert(SearchRowBounds { row: strip, reveal });
                }
            }
            store.set(map);
        }
    }
}

impl QuillApp {
    /// Step the search-results keyboard highlight; `Up` from row 0 (when no
    /// top-people strip sits above) returns focus to the search input.
    pub(in crate::ui) fn step_search_selection(&mut self, key: NavKey, cx: &mut Context<Self>) {
        let order: Vec<SearchRow> = self
            .chat_list
            .keys
            .search_order()
            .into_iter()
            .filter(|row| !matches!(row, SearchRow::Top(_)))
            .collect();
        let keys = &self.chat_list.keys;
        let current = keys
            .search_current()
            .and_then(|row| order.iter().position(|candidate| *candidate == row));
        if key == NavKey::Up && current == Some(0) {
            self.chat_list.keys.set_search_keyboard(None);
            self.notify_sidebar(cx);
            return;
        }
        let row_height = order
            .first()
            .and_then(|row| keys.search_bounds_of(row).map(|b| b.row.size.height))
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
        self.chat_list.keys.select_search_keyboard(row);
        self.reveal_search_row(row);
        self.notify_sidebar(cx);
    }

    /// Scroll the results the least that shows `row` (tdesktop
    /// `scrollToFilteredSelected`).
    pub(in crate::ui) fn reveal_search_row(&self, row: SearchRow) {
        let Some(bounds) = self
            .chat_list
            .keys
            .search_bounds_of(&row)
            .map(|entry| entry.reveal)
        else {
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

    /// The search result `row` was chosen by key or AccessKit Click: open it.
    pub(in crate::ui) fn open_search_row(
        &mut self,
        row: SearchRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat_list.keys.clear_search();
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

    /// Handle `InputEvent::Focus` and `InputEvent::Blur` from `search_ui.input`.
    ///
    /// - `Focus`: never auto-opens search (so `Tab`/`Shift+Tab` and AT
    ///   `Action::Focus` can reach `#chat-rows` without collapsing folders),
    ///   never clears an intentionally set `search_highlight` (preserving
    ///   neighbor selection after Recents delete and AT `Action::Focus`), and
    ///   defers `notify_sidebar` so `FieldMotion` updates on cached frames.
    /// - `Blur`: synchronously drops `search_highlight` and defers
    ///   `notify_sidebar` so cached `AppSlice::Sidebar` replay never emits a
    ///   stale `ActiveDescendant` claim.
    pub(in crate::ui) fn search_focus(
        &mut self,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Focus => {
                self.defer_screen_in(window, cx, |this, _, cx| {
                    this.notify_sidebar(cx);
                });
            }
            InputEvent::Blur => {
                self.chat_list.keys.set_search_keyboard(None);
                self.defer_screen_in(window, cx, |this, _, cx| {
                    this.notify_sidebar(cx);
                });
            }
            _ => {}
        }
    }

    /// True when the sidebar search field holds focus while search is closed.
    pub(in crate::ui) fn search_input_focused_closed(&self, window: &Window, cx: &App) -> bool {
        !self.search_is_open()
            && self.chat_list.tab == SidebarTab::Chats
            && self.pane_mode() == PaneMode::Ready
            && self
                .search_ui
                .input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    /// `Enter` in the focused closed search field opens search with
    /// `search_highlight = None` (propagating during IME composition so
    /// candidate confirmation commits text first).
    pub(in crate::ui) fn handle_closed_search_open(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) || !self.search_input_focused_closed(window, cx) {
            return false;
        }
        if self
            .search_ui
            .input
            .update(cx, |input, cx| input.marked_text_range(window, cx))
            .is_some()
        {
            return false;
        }
        self.open_search_ui(window, cx);
        true
    }

    /// `Down` in an empty focused closed search field opens search and moves
    /// highlight onto the first available row immediately (or on the first
    /// frame rows arrive).
    pub(in crate::ui) fn handle_closed_search_nav(
        &mut self,
        key: NavKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key != NavKey::Down
            || self.shortcut_blocked(window, cx)
            || !self.search_input_focused_closed(window, cx)
            || !self.search_ui.input.read(cx).value().trim().is_empty()
        {
            return false;
        }
        self.open_search_ui(window, cx);
        if let Some(first) = self.first_available_search_row() {
            self.chat_list.keys.select_search_keyboard(first);
            self.notify_sidebar(cx);
        } else {
            self.chat_list.keys.arm_search_initial_first_row();
        }
        true
    }

    /// First row currently available in the open search session before the
    /// next frame renders (used when `Down` opens a closed empty field).
    fn first_available_search_row(&self) -> Option<SearchRow> {
        let session = self.session()?;
        let tab = SearchTab::of(&session.search.search.filters);
        if tab == SearchTab::Chats
            && session.search.search.is_recents()
            && let Some(first_top) = quill::top_people::top_people(session).first()
        {
            return Some(SearchRow::Top(first_top.chat_id));
        }
        session
            .search
            .search
            .merged_chat_ids()
            .first()
            .copied()
            .map(SearchRow::Chat)
    }

    /// Resolve a deferred `SearchInitialFocus::FirstRow` once rows exist while
    /// `search_ui.input` is still focused, before rows render their
    /// `aria_active_descendant_for` claims.
    pub(super) fn reconcile_search_initial_focus(
        &mut self,
        first_row: Option<SearchRow>,
        window: &Window,
        cx: &App,
    ) {
        if self.chat_list.keys.take_search_initial_focus() != SearchInitialFocus::FirstRow {
            return;
        }
        let focused = self
            .search_ui
            .input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        if !focused {
            return;
        }
        if let Some(row) = first_row {
            self.chat_list.keys.select_search_keyboard(row);
        } else {
            self.chat_list.keys.arm_search_initial_first_row();
        }
    }

    /// Whether global search is currently active, unobscured by a modal/viewer/
    /// menu/Settings overlay, and still contains `row`.
    fn can_handle_search_row_a11y(
        &self,
        row: SearchRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        !self.sidebar_overlay_blocked(window, cx)
            && self.chat_list.tab == SidebarTab::Chats
            && self.search_is_open()
            && self.chat_list.keys.search_order().contains(&row)
    }

    /// Attach combobox `Role::ListBoxOption`, 1-based `aria_position_in_set`,
    /// frame-unique `aria_active_descendant_for(&search_input_focus)`, and
    /// explicit AccessKit `Click` / `Focus` / `ScrollIntoView` actions to one
    /// rendered search result row.
    pub(in crate::ui) fn attach_search_row_a11y(
        &self,
        row: Stateful<Div>,
        key: SearchRow,
        pos_in_set: usize,
        highlighted: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let search_input_focus = self.search_ui.input.read(cx).focus_handle(cx);
        let active_descendant = highlighted
            && search_input_focus.is_focused(window)
            && self.chat_list.keys.claim_search_active_descendant();
        let epoch = self.screen_epoch();
        let click_app = cx.weak_entity();
        let focus_app = cx.weak_entity();
        let scroll_app = cx.weak_entity();
        row.role(gpui_kit::Role::ListBoxOption)
            .aria_position_in_set(pos_in_set)
            .when(active_descendant, |row| {
                row.aria_active_descendant_for(&search_input_focus)
            })
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                let _ = click_app.update(cx, |this, cx| {
                    if this.account.passcode.is_locked() {
                        return;
                    }
                    this.in_screen_scope(epoch, cx, |this, cx| {
                        if !this.can_handle_search_row_a11y(key, window, cx) {
                            return;
                        }
                        this.open_search_row(key, window, cx);
                    });
                });
            })
            .on_a11y_action(AccessibleAction::Focus, move |_, window, cx| {
                let _ = focus_app.update(cx, |this, cx| {
                    if this.account.passcode.is_locked() {
                        return;
                    }
                    this.in_screen_scope(epoch, cx, |this, cx| {
                        if !this.can_handle_search_row_a11y(key, window, cx) {
                            return;
                        }
                        this.search_ui
                            .input
                            .update(cx, |input, cx| input.focus(window, cx));
                        this.chat_list.keys.set_search_keyboard(Some(key));
                        this.reveal_search_row_full(key);
                        this.notify_sidebar(cx);
                    });
                });
            })
            .on_a11y_action(AccessibleAction::ScrollIntoView, move |_, window, cx| {
                let _ = scroll_app.update(cx, |this, cx| {
                    if this.account.passcode.is_locked() {
                        return;
                    }
                    this.in_screen_scope(epoch, cx, |this, cx| {
                        if !this.can_handle_search_row_a11y(key, window, cx) {
                            return;
                        }
                        this.reveal_search_row_full(key);
                        this.notify_sidebar(cx);
                    });
                });
            })
    }

    /// Reveal `row` in `#search-results-body` vertically and, for collapsed
    /// `SearchRow::Top`, horizontally in `top_scroll`.
    pub(in crate::ui) fn reveal_search_row_full(&self, row: SearchRow) {
        self.reveal_search_row(row);
        if let SearchRow::Top(id) = row {
            self.reveal_top_person_horizontal(id);
        }
    }

    /// Keyboard context menu shortcut (`ShowContextMenu`, `Shift+F10`) while
    /// `search_ui.input` holds focus. Always swallows the shortcut when
    /// `Scope::Search` is active (and no blocking overlay covers the sidebar)
    /// so unrelated menus never open behind search.
    pub(in crate::ui) fn open_highlighted_search_context_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.sidebar_overlay_blocked(window, cx)
            || self.chat_list_key_scope(window, cx) != Some(Scope::Search)
        {
            return false;
        }
        if self.context_menu_open() {
            return true;
        }
        let target = self.chat_list.keys.search_selection();
        match target {
            Some(row @ SearchRow::Top(chat_id)) => {
                self.reveal_search_row_full(row);
                let anchor = self.search_row_menu_anchor(row, cx);
                self.message_ui
                    .menu
                    .open_row(ChatMenuState::top_person(chat_id, anchor));
                cx.notify();
            }
            Some(row @ SearchRow::Chat(chat_id))
                if self.session().is_some_and(|s| s.search.search.is_recents()) =>
            {
                self.reveal_search_row_full(row);
                let anchor = self.search_row_menu_anchor(row, cx);
                self.message_ui
                    .menu
                    .open_row(ChatMenuState::recent_search(chat_id, anchor));
                cx.notify();
            }
            _ => {}
        }
        true
    }

    /// Window-coordinate anchor beside `row` inside `#search-results-body`,
    /// clamped to the results viewport and respecting RTL direction.
    fn search_row_menu_anchor(&self, row: SearchRow, cx: &App) -> Point<Pixels> {
        let viewport = self.search_ui.results_scroll.bounds();
        let row_bounds = match row {
            SearchRow::Top(id) => self
                .collapsed_top_tile_bounds(id)
                .or_else(|| self.chat_list.keys.search_bounds_of(&row).map(|b| b.row)),
            _ => self.chat_list.keys.search_bounds_of(&row).map(|b| b.row),
        };
        let is_rtl = gpui_kit::base::LayoutDirection::global(cx).is_rtl();
        if let Some(bounds) = row_bounds {
            let raw_y = bounds.center().y;
            let y = if viewport.size.height > px(0.) {
                let min_y = viewport.top() + px(8.);
                let max_y = (viewport.bottom() - px(8.)).max(min_y);
                raw_y.clamp(min_y, max_y)
            } else {
                raw_y
            };
            let raw_x = if matches!(row, SearchRow::Top(_)) {
                bounds.center().x
            } else if is_rtl {
                (bounds.right() - px(24.)).max(bounds.left())
            } else {
                (bounds.left() + px(24.)).min(bounds.right())
            };
            let x = if viewport.size.width > px(0.) {
                raw_x.clamp(viewport.left() + px(8.), viewport.right() - px(8.))
            } else {
                raw_x
            };
            return point(x, y);
        }
        if viewport.size.width > px(0.) && viewport.size.height > px(0.) {
            let x = if is_rtl {
                (viewport.right() - px(24.)).max(viewport.left())
            } else {
                (viewport.left() + px(24.)).min(viewport.right())
            };
            return point(x, viewport.top() + px(24.));
        }
        point(px(24.), px(96.))
    }

    /// Remove `chat_id` from Recent searches via context menu and move
    /// keyboard highlight onto the neighboring recent row (or back to the
    /// search input when none remain).
    pub(in crate::ui) fn remove_recent_search_with_neighbor_focus(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let recents: Vec<ChatId> = self
            .session()
            .filter(|s| s.search.search.is_recents())
            .map(|s| s.search.search.merged_chat_ids())
            .unwrap_or_default();
        let old_ix = recents.iter().position(|id| *id == chat_id);
        let remaining: Vec<ChatId> = recents.into_iter().filter(|id| *id != chat_id).collect();
        let neighbor = old_ix.and_then(|ix| {
            remaining
                .get(ix.min(remaining.len().saturating_sub(1)))
                .copied()
        });
        self.message_ui.menu.close_menu();
        self.remove_recent_search(chat_id, cx);
        self.chat_list
            .keys
            .set_search_keyboard(neighbor.map(SearchRow::Chat));
        if let Some(next_id) = neighbor {
            self.reveal_search_row(SearchRow::Chat(next_id));
        }
        self.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        self.notify_sidebar(cx);
    }

    /// Remove `chat_id` from Frequent contacts via context menu; when invoked
    /// from the keyboard, move highlight onto the neighboring tile (or return
    /// to the search input if the strip becomes empty).
    pub(in crate::ui) fn remove_top_chat_with_neighbor_focus(
        &mut self,
        chat_id: ChatId,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let neighbor = if keyboard {
            let people: Vec<ChatId> = self
                .session()
                .map(|s| {
                    quill::top_people::top_people(s)
                        .into_iter()
                        .map(|person| person.chat_id)
                        .collect()
                })
                .unwrap_or_default();
            let old_ix = people.iter().position(|id| *id == chat_id);
            let remaining: Vec<ChatId> = people.into_iter().filter(|id| *id != chat_id).collect();
            old_ix.and_then(|ix| {
                remaining
                    .get(ix.min(remaining.len().saturating_sub(1)))
                    .copied()
            })
        } else {
            None
        };
        self.message_ui.menu.close_menu();
        self.remove_top_chat(chat_id, cx);
        if keyboard {
            self.chat_list
                .keys
                .set_search_keyboard(neighbor.map(SearchRow::Top));
            if let Some(next_id) = neighbor {
                self.reveal_search_row_full(SearchRow::Top(next_id));
            }
            self.search_ui
                .input
                .update(cx, |input, cx| input.focus(window, cx));
            self.notify_sidebar(cx);
        }
    }

    /// Build the flat screen-reader label for a search chat/channel row
    /// (`Recents`, `Chats`, `Public chats`, `Channels you joined`,
    /// `Similar channels`).
    pub(super) fn search_chat_a11y_label(
        &self,
        chat_id: ChatId,
        title: &str,
        preview: &str,
        saved: bool,
    ) -> String {
        let session = self.session();
        let chat = session.and_then(|s| s.chats.get(&chat_id.0));
        let is_bot = !saved
            && chat.is_some_and(|chat| {
                matches!(
                    chat.kind,
                    ChatKind::Private { user_id }
                    if session
                        .and_then(|s| s.user(user_id.0))
                        .is_some_and(|user| user.is_bot)
                )
            });
        let title_badge = if saved {
            None
        } else {
            chat.and_then(|chat| session.and_then(|s| s.chat_title_badge(chat)))
        };
        format_search_chat_label(&SearchChatA11yInput {
            kind: chat.map(|chat| &chat.kind),
            is_forum: chat.is_some_and(|chat| chat.is_forum_chat()),
            title,
            self_chat: saved,
            is_bot,
            title_badge,
            preview,
        })
    }

    /// Build the flat screen-reader label for a found message row, restoring
    /// the localized readable audio date/time.
    pub(super) fn search_message_a11y_label(
        &self,
        title: &str,
        preview: &str,
        date: i32,
        saved: bool,
    ) -> String {
        let date_audio = quill::local_time::list_audio_stamp(date);
        format_search_message_label(title, saved, preview, date_audio.as_deref())
    }

    /// Build the flat screen-reader label for a shared-media search row,
    /// including the localized readable audio date/time.
    pub(super) fn search_media_a11y_label(
        &self,
        chat_id: ChatId,
        label: &str,
        chat_title: &str,
        date: i32,
    ) -> String {
        let saved = self.session().is_some_and(|s| s.is_saved_messages(chat_id));
        let date_audio = quill::local_time::list_audio_stamp(date);
        format_search_media_label(label, chat_title, saved, date_audio.as_deref())
    }
}
