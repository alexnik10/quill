//! Global search accessibility, no-expand-on-Tab focus lifecycle, combobox
//! option actions, keyboard context menus, and row label adapters.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::chat_list_keys::{
    ChatListKeys, NavKey, Scope, SearchRow, SearchRowBounds, rows_per_page, step,
};
use crate::ui::chat_list_state::SidebarTab;
use crate::ui::chat_row::chat_row_height;
use crate::ui::menu_states::ChatMenuState;
use gpui_kit::component::input::InputEvent;
use quill::chat_row_a11y::{
    SearchChatA11yInput, SearchChatKindPrefix, format_search_chat_label, format_search_media_label,
    format_search_message_label,
};
use quill::telegram::envelope::ChatKind;

/// Which result groups a global-search tab displays for the current query.
/// Shared by `search_results` rendering and `Enter` first-hit fallback so both
/// agree on when chats and messages are eligible.
#[derive(Clone, Copy)]
pub(super) struct SearchTabVisibility {
    pub(super) channels_idle: bool,
    pub(super) show_chats: bool,
    pub(super) show_messages: bool,
}

pub(super) fn search_tab_visibility(tab: SearchTab, query: &str) -> SearchTabVisibility {
    let empty_query = query.trim().is_empty();
    let channels_idle = tab == SearchTab::Channels && empty_query;
    let show_chats = matches!(tab, SearchTab::Chats | SearchTab::Channels) && !channels_idle;
    let show_messages = !matches!(tab, SearchTab::Apps | SearchTab::Downloads)
        && !channels_idle
        && !(tab == SearchTab::Posts && empty_query);
    SearchTabVisibility {
        channels_idle,
        show_chats,
        show_messages,
    }
}

#[derive(Clone, Copy)]
enum SearchRemovableKind {
    Recent,
    Top,
}

/// Static descriptor for an inline search navigation/action button built by
/// [`QuillApp::chat_search_nav_button`].
pub(in crate::ui) struct SearchNavButton {
    pub(in crate::ui) id: &'static str,
    pub(in crate::ui) label: SharedString,
    pub(in crate::ui) a11y_label: Option<&'static str>,
    pub(in crate::ui) key: SearchRow,
    pub(in crate::ui) size: Option<gpui_kit::component::Size>,
}

impl SearchNavButton {
    pub(in crate::ui) fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        key: SearchRow,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            a11y_label: None,
            key,
            size: None,
        }
    }

    pub(in crate::ui) fn a11y_label(mut self, label: &'static str) -> Self {
        self.a11y_label = Some(label);
        self
    }

    pub(in crate::ui) fn with_size(mut self, size: gpui_kit::component::Size) -> Self {
        self.size = Some(size);
        self
    }
}

/// Scroll `handle` vertically by the smallest delta that brings `bounds`
/// inside its viewport, returning the applied vertical offset delta.
fn scroll_handle_to_reveal(handle: &ScrollHandle, bounds: Bounds<Pixels>) -> Pixels {
    let viewport = handle.bounds();
    let old_offset = handle.offset();
    let mut offset = old_offset;
    if bounds.top() < viewport.top() {
        offset.y += viewport.top() - bounds.top();
    } else if bounds.bottom() > viewport.bottom() {
        offset.y -= bounds.bottom() - viewport.bottom();
    } else {
        return px(0.);
    }
    let floor = -handle.max_offset().y;
    if offset.y > px(0.) {
        offset.y = px(0.);
    } else if offset.y < floor {
        offset.y = floor;
    }
    handle.set_offset(offset);
    offset.y - old_offset.y
}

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
                        heading: None,
                    },
                );
            }
            store.set(map);
        }
    }

    /// A prepaint listener for a section wrapper whose child 0 is the section
    /// heading, attaching its bounds to `first` (already recorded by a
    /// descendant `tiles_bounds_recorder` before this outer listener runs).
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
                entry.heading = Some(heading);
            }
            store.set(map);
        }
    }

    /// Prepaint listener for `#search-frequent`: records the heading on row 0
    /// in expanded grid mode, and falls back to `(strip, Some(heading))` for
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
                entry.heading = Some(heading);
            } else if let Some(strip) = bounds.get(1).copied() {
                for row in &rows {
                    map.entry(*row).or_insert(SearchRowBounds {
                        row: strip,
                        heading: Some(heading),
                    });
                }
            }
            store.set(map);
        }
    }
}

impl QuillApp {
    /// Step the search-results keyboard highlight; `Up` with nothing selected
    /// is a no-op, and `Up` from row 0 (when no top-people strip sits above)
    /// returns focus to the search input.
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
        if key == NavKey::Up {
            match current {
                None => {
                    self.chat_list.keys.clear_search_initial_focus();
                    return;
                }
                Some(0) => {
                    self.chat_list.keys.set_search_keyboard(None);
                    self.notify_sidebar(cx);
                    return;
                }
                Some(_) => {}
            }
        }
        let row_height = order
            .first()
            .and_then(|row| keys.search_bounds_of(row).map(|b| b.row.size.height))
            .unwrap_or_else(|| {
                chat_row_height(false, self.appearance.preview_lines, &self.shape())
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
        self.chat_list.keys.set_search_keyboard(Some(row));
        self.reveal_search_row_full(row);
        self.notify_sidebar(cx);
    }

    /// Scroll the results the least that shows `row` (tdesktop
    /// `scrollToFilteredSelected`).
    pub(in crate::ui) fn reveal_search_row(&self, row: SearchRow) {
        let Some(bounds) = self
            .chat_list
            .keys
            .search_bounds_of(&row)
            .map(|entry| entry.reveal())
        else {
            return;
        };
        scroll_handle_to_reveal(&self.search_ui.results_scroll, bounds);
    }

    /// The search result `row` was chosen by key or AccessKit Click: open it.
    pub(in crate::ui) fn open_search_row(
        &mut self,
        row: SearchRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            SearchRow::ChannelsToggle => {
                let expanding = !self.search_ui.channels_expanded;
                self.search_ui.channels_expanded = expanding;
                let next_highlight = if expanding {
                    self.session()
                        .and_then(|s| {
                            super::tab_results::joined_channel_ids(s)
                                .get(super::tab_results::COLLAPSED_CHANNELS)
                                .copied()
                        })
                        .map(SearchRow::Chat)
                        .unwrap_or(SearchRow::ChannelsToggle)
                } else {
                    SearchRow::ChannelsToggle
                };
                self.chat_list
                    .keys
                    .set_search_keyboard(Some(next_highlight));
                self.notify_sidebar(cx);
            }
            SearchRow::LoadMore => {
                self.chat_list.keys.set_search_keyboard(None);
                self.load_more_search_ui(cx);
                self.notify_sidebar(cx);
            }
            SearchRow::App(bot_id) => {
                self.chat_list.keys.set_search_keyboard(None);
                self.open_main_web_app(bot_id, "", cx);
                self.notify_sidebar(cx);
            }
            SearchRow::AppsRetry => {
                self.chat_list.keys.set_search_keyboard(None);
                self.retry_grossing_apps(cx);
                self.notify_sidebar(cx);
            }
            SearchRow::StorySearchGo => {
                let tag = self
                    .session()
                    .and_then(|s| quill::state::story_search_tag(&s.search.search.query))
                    .or_else(|| {
                        quill::state::story_search_tag(&self.search_ui.input.read(cx).value())
                    });
                self.chat_list.keys.set_search_keyboard(None);
                if let Some(tag) = tag {
                    self.search_public_stories_ui(quill::state::StorySearchQuery::Tag(tag), cx);
                }
                self.notify_sidebar(cx);
            }
            SearchRow::Story(chat_id, story_id) => {
                self.chat_list.keys.set_search_keyboard(None);
                self.open_found_story_by_key(chat_id, story_id, cx);
                self.notify_sidebar(cx);
            }
            SearchRow::Chat(id) | SearchRow::PublicChat(id) | SearchRow::Top(id) => {
                self.select_search_chat(id, window, cx);
                if !self.search_is_open() {
                    self.focus_clicked_chat(id, window, cx);
                }
            }
            SearchRow::Message(chat_id, message_id) => {
                self.select_search_message(chat_id, message_id, window, cx);
                if !self.search_is_open() {
                    self.focus_clicked_chat(chat_id, window, cx);
                }
            }
        }
    }

    /// Handle `InputEvent::Focus` and `InputEvent::Blur` from `search_ui.input`.
    ///
    /// - `Focus`: never auto-opens search (so `Tab`/`Shift+Tab` and AT
    ///   `Action::Focus` can reach `#chat-rows` without collapsing folders),
    ///   never clears an intentionally set `search_highlight` (preserving
    ///   neighbor selection after Recents delete, `Shift+F10` -> `Escape`, and
    ///   AT `Action::Focus`), and defers `notify_sidebar` so `FieldMotion`
    ///   updates on cached frames.
    /// - `Blur`: synchronously drops `search_highlight` (unless a context menu
    ///   is taking focus, in which case `search_input_focus.is_focused(window)`
    ///   already suppresses `ActiveDescendant` while preserving the highlighted
    ///   row across `Escape`) and defers `notify_sidebar` so cached
    ///   `AppSlice::Sidebar` replay never emits a stale `ActiveDescendant`.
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
                self.in_window_scope(None, cx, |this, _| {
                    this.chat_list.keys.clear_search_initial_focus();
                    if !this.context_menu_open() {
                        this.chat_list.keys.set_search_keyboard(None);
                    }
                });
                self.defer_screen_in(window, cx, |this, _, cx| {
                    this.notify_sidebar(cx);
                });
            }
            _ => {}
        }
    }

    /// Return AccessKit focus from a highlighted search result row back to
    /// `search_ui.input` when the user moves the caret, adjusts text selection,
    /// clicks inside the open search field, or invokes edit/delete actions at a
    /// no-op edge (empty field / start or end of text / empty undo stack, where
    /// `InputEvent::Change` does not fire). Bare modifier keys (`Ctrl`, `Shift`,
    /// `Alt`) and `Copy` dispatch none of these actions, so pressing `Ctrl` to
    /// silence screen-reader speech never drops the active result highlight.
    pub(in crate::ui) fn return_search_focus_to_input(&mut self, cx: &mut Context<Self>) {
        self.chat_list.keys.clear_search_initial_focus();
        if self.chat_list.keys.search_keyboard().is_some() {
            self.chat_list.keys.set_search_keyboard(None);
            self.notify_sidebar(cx);
        }
    }

    /// Wire `#sidebar-search-field` context-menu, open-on-click, and
    /// capture-phase caret/selection/edit focus-return listeners.
    ///
    /// Capture-phase action listeners ride GPUI's resolved keymap (unlike
    /// `capture_key_down`, which is skipped once `TextareaState` consumes an
    /// action) and keep `propagate_event == true` so `Textarea` handles every
    /// key normally. `Left`/`Right` are bound to `ChatListLeft`/`ChatListRight`
    /// at higher specificity (`QuillChatSearch > Input`), so
    /// `MoveLeft`/`MoveRight` only fire when `sideways_top_people` declined the
    /// key.
    pub(in crate::ui) fn wire_search_field_interactions(
        &self,
        field: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        use gpui_kit::base::actions::{
            SelectDown, SelectLeft, SelectPageDown, SelectPageUp, SelectRight, SelectUp,
        };
        use gpui_kit::component::input::{
            Backspace, Cut, Delete, DeleteToBeginningOfLine, DeleteToEndOfLine,
            DeleteToNextWordEnd, DeleteToPreviousWordStart, MoveEnd, MoveHome, MoveLeft, MoveRight,
            MoveToEnd, MoveToEndOfLine, MoveToNextWord, MoveToPreviousWord, MoveToStart,
            MoveToStartOfLine, Paste, Redo, SelectAll, SelectToEnd, SelectToEndOfLine,
            SelectToNextWordEnd, SelectToPreviousWordStart, SelectToStart, SelectToStartOfLine,
            Undo,
        };
        macro_rules! capture_edit_actions {
            ($field:expr, $cx:expr => $($action:ty),+ $(,)?) => {{
                let mut f = $field;
                $(
                    f = f.capture_action($cx.listener(|this, _: &$action, window, cx| {
                        if !this.sidebar_overlay_blocked(window, cx) {
                            this.return_search_focus_to_input(cx);
                        }
                    }));
                )+
                f
            }};
        }
        let field = field
            .on_action(cx.listener(
                |this, _: &gpui_kit::component::menu::ShowContextMenu, window, cx| {
                    if !this.open_highlighted_search_context_menu(window, cx) {
                        cx.propagate();
                    }
                },
            ))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if !this.sidebar_overlay_blocked(window, cx)
                    && event.button == MouseButton::Left
                    && this.search_is_open()
                {
                    this.return_search_focus_to_input(cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if !this.sidebar_overlay_blocked(window, cx) && !this.search_is_open() {
                        this.open_search_ui(window, cx);
                    }
                }),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if !this.sidebar_overlay_blocked(window, cx) && !this.search_is_open() {
                    this.open_search_ui(window, cx);
                }
            }));
        capture_edit_actions!(
            field, cx =>
            MoveLeft, MoveRight, MoveHome, MoveEnd,
            MoveToStart, MoveToEnd, MoveToStartOfLine, MoveToEndOfLine,
            MoveToPreviousWord, MoveToNextWord,
            SelectLeft, SelectRight, SelectUp, SelectDown,
            SelectPageUp, SelectPageDown, SelectAll,
            SelectToStart, SelectToEnd, SelectToStartOfLine, SelectToEndOfLine,
            SelectToPreviousWordStart, SelectToNextWordEnd,
            Backspace, Delete, DeleteToBeginningOfLine, DeleteToEndOfLine,
            DeleteToPreviousWordStart, DeleteToNextWordEnd,
            Cut, Paste, Undo, Redo,
        )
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
        if self.sidebar_overlay_blocked(window, cx) || !self.search_input_focused_closed(window, cx)
        {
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

    /// `Down` in an empty focused closed search field opens search and selects
    /// row 0 immediately if rows are already loaded, or waits on the in-flight
    /// recents/top-chats `RequestId`s so row 0 is chosen when they arrive.
    pub(in crate::ui) fn handle_closed_search_nav(
        &mut self,
        key: NavKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key != NavKey::Down
            || self.sidebar_overlay_blocked(window, cx)
            || !self.search_input_focused_closed(window, cx)
            || !self.search_ui.input.read(cx).value().trim().is_empty()
        {
            return false;
        }
        self.open_search_ui(window, cx);
        if let Some(row) = self
            .session()
            .and_then(super::search_results::first_empty_search_row)
        {
            self.chat_list.keys.set_search_keyboard(Some(row));
        } else if let Some(session) = self.session() {
            let mut requests = Vec::new();
            if let Some(id) = session.search.search.chats_request() {
                requests.push(id);
            }
            if let Some(id) = session.search.search.top_chats.request() {
                requests.push(id);
            }
            self.chat_list.keys.wait_search_initial_first_row(requests);
        }
        self.notify_sidebar(cx);
        true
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

    /// Attach passcode/screen-scope/overlay-guarded AccessKit `Click`, `Focus`,
    /// and `ScrollIntoView` handlers for one navigable `SearchRow` element.
    fn attach_search_a11y_actions<E: StatefulInteractiveElement>(
        &self,
        element: E,
        key: SearchRow,
        cx: &mut Context<Self>,
    ) -> E {
        let epoch = self.screen_epoch();
        let click_app = cx.weak_entity();
        let focus_app = cx.weak_entity();
        let scroll_app = cx.weak_entity();
        element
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
        let row = row
            .role(gpui_kit::Role::ListBoxOption)
            .aria_position_in_set(pos_in_set)
            .when(active_descendant, |row| {
                row.aria_active_descendant_for(&search_input_focus)
            });
        self.attach_search_a11y_actions(row, key, cx)
    }

    /// Build an inline list-continuation / section action `Button` (`Show more`
    /// / `Show less`, `Try again`, `Retry`, `Search public stories for #tag`)
    /// that keeps `Role::Button` outside any `ListBox` and is reachable via
    /// `SearchRow` arrow navigation (and mouse/AT click) without adding a
    /// `Tab` stop.
    pub(in crate::ui) fn chat_search_nav_button(
        &self,
        spec: SearchNavButton,
        on_click: impl Fn(&mut QuillApp, &ClickEvent, &mut Window, &mut Context<QuillApp>) + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::base::Button {
        let SearchNavButton {
            id,
            label,
            a11y_label,
            key,
            size,
        } = spec;
        let a11y_label: SharedString = a11y_label
            .map(SharedString::from)
            .unwrap_or_else(|| label.clone());
        let search_input_focus = self.search_ui.input.read(cx).focus_handle(cx);
        let search_input_focused = search_input_focus.is_focused(window);
        let row_selected = self.chat_list.keys.register_search_row(key);
        let highlighted = row_selected && (search_input_focused || self.context_menu_open());
        let active_descendant = highlighted
            && search_input_focused
            && self.chat_list.keys.claim_search_active_descendant();
        let pill = self.search_pill_colors(cx);
        let control_size = size.unwrap_or_else(|| self.control_size());
        let theme = cx.theme();
        let transparent = theme.transparent;
        let button = super::tab_strip::apply_search_button_size(
            gpui_kit::base::Button::new(id).focusable(false),
            control_size,
            theme,
        )
        .rounded(pill.rounding)
        .text_color(pill.fg)
        .bg(transparent)
        .hover(move |style| style.bg(pill.hover_bg).text_color(pill.hover_fg))
        .active(move |style| style.bg(pill.active_bg).text_color(pill.fg))
        .styles(move |styles| {
            styles.selected(move |style| style.bg(pill.selected_bg).text_color(pill.fg))
        })
        .selected(highlighted)
        .accessibility_label(a11y_label)
        .when(active_descendant, |button| {
            button.aria_active_descendant_for(&search_input_focus)
        })
        .on_click(cx.listener(move |this, event, window, cx| {
            if this.sidebar_overlay_blocked(window, cx) {
                return;
            }
            on_click(this, event, window, cx);
        }))
        .child(label);
        self.attach_search_a11y_actions(button, key, cx)
    }

    /// Reveal `row` in `#search-results-body` vertically and, for collapsed
    /// `SearchRow::Top`, horizontally in `top_scroll`, or for
    /// `SearchRow::Story`, vertically in the inner `found_scroll` viewport.
    pub(in crate::ui) fn reveal_search_row_full(&self, row: SearchRow) {
        if matches!(row, SearchRow::Story(_, _)) {
            let Some(entry) = self.chat_list.keys.search_bounds_of(&row) else {
                return;
            };
            let dy = scroll_handle_to_reveal(&self.stories.found_scroll, entry.row);
            let mut shifted_row = entry.row;
            shifted_row.origin.y += dy;
            let outer_target = entry
                .heading
                .map_or(shifted_row, |heading| heading.union(&shifted_row));
            scroll_handle_to_reveal(&self.search_ui.results_scroll, outer_target);
            return;
        }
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
                if self.session().is_some_and(|s| {
                    s.search.search.is_recents()
                        && SearchTab::of(&s.search.search.filters) == SearchTab::Chats
                }) =>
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
                let min_x = viewport.left() + px(8.);
                let max_x = (viewport.right() - px(8.)).max(min_x);
                raw_x.clamp(min_x, max_x)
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

    fn remove_search_item_with_neighbor_focus(
        &mut self,
        kind: SearchRemovableKind,
        chat_id: ChatId,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let make_row = match kind {
            SearchRemovableKind::Recent => SearchRow::Chat,
            SearchRemovableKind::Top => SearchRow::Top,
        };
        let move_keyboard =
            keyboard || self.chat_list.keys.search_keyboard() == Some(make_row(chat_id));
        let neighbor = if move_keyboard {
            let items: Vec<ChatId> = match kind {
                SearchRemovableKind::Recent => self
                    .session()
                    .filter(|s| {
                        s.search.search.is_recents()
                            && SearchTab::of(&s.search.search.filters) == SearchTab::Chats
                    })
                    .map(|s| s.search.search.merged_chat_ids())
                    .unwrap_or_default(),
                SearchRemovableKind::Top => self
                    .session()
                    .map(|s| {
                        quill::top_people::top_people(s)
                            .into_iter()
                            .map(|person| person.chat_id)
                            .collect()
                    })
                    .unwrap_or_default(),
            };
            let old_ix = items.iter().position(|id| *id == chat_id);
            let remaining: Vec<ChatId> = items.into_iter().filter(|id| *id != chat_id).collect();
            old_ix.and_then(|ix| {
                remaining
                    .get(ix.min(remaining.len().saturating_sub(1)))
                    .copied()
            })
        } else {
            None
        };
        self.message_ui.menu.close_menu();
        match kind {
            SearchRemovableKind::Recent => self.remove_recent_search(chat_id, cx),
            SearchRemovableKind::Top => self.remove_top_chat(chat_id, cx),
        }
        if move_keyboard {
            let next_row = neighbor.map(make_row);
            self.chat_list.keys.set_search_keyboard(next_row);
            if let Some(row) = next_row {
                match kind {
                    SearchRemovableKind::Recent => self.reveal_search_row(row),
                    SearchRemovableKind::Top => self.reveal_search_row_full(row),
                }
            }
            self.search_ui
                .input
                .update(cx, |input, cx| input.focus(window, cx));
            self.notify_sidebar(cx);
        }
    }

    /// Remove `chat_id` from Recent searches via context menu; when invoked
    /// from the keyboard (or while that recent row holds keyboard highlight),
    /// move highlight onto the neighboring recent row and return focus to the
    /// search input.
    pub(in crate::ui) fn remove_recent_search_with_neighbor_focus(
        &mut self,
        chat_id: ChatId,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remove_search_item_with_neighbor_focus(
            SearchRemovableKind::Recent,
            chat_id,
            keyboard,
            window,
            cx,
        );
    }

    /// Remove `chat_id` from Frequent contacts via context menu; when invoked
    /// from the keyboard (or while that tile holds keyboard highlight), move
    /// highlight onto the neighboring tile and return focus to the search input.
    pub(in crate::ui) fn remove_top_chat_with_neighbor_focus(
        &mut self,
        chat_id: ChatId,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remove_search_item_with_neighbor_focus(
            SearchRemovableKind::Top,
            chat_id,
            keyboard,
            window,
            cx,
        );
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
        let kind_prefix = if session
            .is_some_and(|s| SearchTab::of(&s.search.search.filters) == SearchTab::Channels)
        {
            SearchChatKindPrefix::OmitChannel
        } else {
            SearchChatKindPrefix::Include
        };
        let draft = chat.and_then(|chat| match chat.sidebar_line() {
            quill::state::SidebarLine::Draft(draft) => Some(draft),
            quill::state::SidebarLine::Text(_) => None,
        });
        format_search_chat_label(&SearchChatA11yInput {
            kind: chat.map(|chat| &chat.kind),
            kind_prefix,
            is_forum: chat.is_some_and(|chat| chat.is_forum_chat()),
            title,
            self_chat: saved,
            is_bot,
            title_badge,
            draft: draft.as_ref(),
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
    /// including the media kind (except links) and localized readable audio date/time.
    pub(super) fn search_media_a11y_label(
        &self,
        chat_id: ChatId,
        kind: quill::state::SearchMediaRowKind,
        label: &str,
        chat_title: &str,
        date: i32,
    ) -> String {
        let saved = self.session().is_some_and(|s| s.is_saved_messages(chat_id));
        let date_audio = quill::local_time::list_audio_stamp(date);
        format_search_media_label(kind, label, chat_title, saved, date_audio.as_deref())
    }
}
