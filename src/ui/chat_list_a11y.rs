//! Chat-list accessibility, focus-in guarantee, reconciliation, AccessKit
//! row actions, and anchored row context menus.
#![deny(clippy::indexing_slicing)]

use super::app::{PaneMode, QuillApp};
use super::chat_list_keys::{ListRow, ListViewFocus, Scope, list_rows};
use super::chat_list_state::SidebarTab;
use super::communities::RowMenu;
use super::menu_states::ChatMenuState;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

/// Install focus-in / focus-out listeners on `#chat-rows`'s `FocusHandle`.
///
/// Both listeners defer via [`QuillApp::defer_screen_in`] because GPUI fires
/// focus listeners inside `Window::draw()`, where a direct `notify` does not
/// schedule a follow-up frame. Notifying the cached sidebar slice on both
/// focus-in and focus-out prevents `A11y::replay` from replaying a stale
/// `ActiveDescendant` claim or focus ring after focus leaves `#chat-rows`.
pub(super) fn install_chat_list_focus(
    handle: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<QuillApp>,
) -> [Subscription; 2] {
    let on_in = cx.on_focus_in(handle, window, |this, window, cx| {
        this.defer_screen_in(window, cx, |this, window, cx| {
            this.in_window_scope(None, cx, |this, cx| {
                this.chat_list_focus_in(window, cx);
            });
        });
    });
    let on_out = cx.on_focus_out(handle, window, |this, _, window, cx| {
        this.defer_screen_in(window, cx, |this, window, cx| {
            this.in_window_scope(None, cx, |this, cx| {
                if !this.chat_list.focus_chat_list.is_focused(window) {
                    this.chat_list.keys.clear_reenter_view();
                    let _ = this.chat_list.keys.take_preserve_scroll_on_focus();
                }
                this.notify_sidebar(cx);
            });
        });
    });
    [on_in, on_out]
}

/// Apply the normal vs. multi-select AccessKit role contract to auxiliary
/// chat-list rows (`ArchiveRow`, `ArchiveBar`, `Community`):
/// - Normal mode: `Role::ListBoxOption` with `aria_selected(false)`.
/// - Multi-select mode: `Role::Button` with neither `aria_selected` nor `aria_toggled`.
pub(in crate::ui) fn chat_list_aux_row_role(row: Stateful<Div>, selecting: bool) -> Stateful<Div> {
    if selecting {
        row.role(Role::Button)
    } else {
        row.role(Role::ListBoxOption).aria_selected(false)
    }
}

/// Block roving tab navigation and keyboard activation while a hand-drawn
/// overlay, viewer, menu, or Settings covers the sidebar. GPUI dispatches
/// keybinding actions (`Escape` / `CancelSearch`, viewer `Left`/`Right`/`Space`,
/// `Shift+F10`) before `dispatch_key_down_up_event`, so stopping propagation in
/// Capture leaves overlay/viewer actions intact while blocking both
/// `gpui_base::Tabs`'s Bubble `on_key_down` and `Div`'s `Enter`/`Space`
/// keyboard click activation.
pub(in crate::ui) fn block_tabs_key_under_overlay(
    this: &mut QuillApp,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<QuillApp>,
) {
    if !event.keystroke.modifiers.modified()
        && matches!(
            event.keystroke.key.as_str(),
            "left" | "right" | "up" | "down" | "home" | "end" | "enter" | "space"
        )
        && this.sidebar_overlay_blocked(window, cx)
    {
        window.prevent_default();
        cx.stop_propagation();
    }
}

impl QuillApp {
    /// Focus `#chat-rows` when the chat list is active, `search_ui.input` when
    /// global search is open, falling back to the outer sidebar root
    /// (`focus_sidebar`) on Contacts / Calls / Newsfeed / Auth.
    pub(in crate::ui) fn focus_chat_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pane_mode() == PaneMode::Ready
            && self.chat_list.tab == SidebarTab::Chats
            && !self.newsfeed.is_open()
        {
            if self.search_is_open() {
                self.search_ui
                    .input
                    .update(cx, |input, cx| input.focus(window, cx));
            } else {
                window.focus(&self.chat_list.focus_chat_list, cx);
            }
        } else {
            window.focus(&self.focus_sidebar, cx);
        }
        self.notify_sidebar(cx);
    }

    /// Whether `#chat-rows` currently holds focus in keyboard or screen-reader
    /// modality without an open context menu, and therefore wants a keyboard
    /// highlight whenever selectable rows exist.
    fn chat_list_wants_keyboard_focus(&self, window: &Window) -> bool {
        self.chat_list.focus_chat_list.is_focused(window)
            && !self.context_menu_open()
            && (window.last_input_was_keyboard() || self.screen_reader_on(window))
    }

    /// Focus-in guarantee for `#chat-rows`: when focus arrives via keyboard or
    /// screen reader (never on plain mouse clicks or utility hit-tests), ensure
    /// a valid row is highlighted and scrolled into view without changing the
    /// open chat.
    fn chat_list_focus_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preserve_scroll = self.chat_list.keys.take_preserve_scroll_on_focus();
        self.notify_sidebar(cx);
        if !self.chat_list_wants_keyboard_focus(window) {
            return;
        }
        let rows = list_rows(&self.chat_list.items);
        if rows.is_empty() {
            if self.chat_list.keys.list_keyboard().is_none() {
                self.chat_list.keys.request_reenter_view();
            }
            return;
        }
        if preserve_scroll {
            self.select_visible_list_row_preserving_scroll();
            return;
        }
        // Priority 1: keep a valid existing keyboard highlight and scroll it back
        // into view if the user wheel-scrolled it outside the virtual range.
        if let Some(current) = self.chat_list.keys.list_keyboard()
            && let Some((sel_ix, &(item_ix, _))) = rows
                .iter()
                .enumerate()
                .find(|(_, (_, candidate))| *candidate == current)
        {
            self.chat_list.keys.set_list_index(Some(sel_ix));
            self.chat_list
                .scroll
                .scroll_to_item(item_ix, ScrollStrategy::Nearest);
            return;
        }
        // Priority 2 & 3: highlight the open chat if present, else the first selectable row.
        self.select_default_list_row(&rows);
    }

    /// Highlight a row already visible at the current chat-list scroll offset
    /// without scrolling, used when scroll-collapsing `#story-tray` hands focus
    /// passively to `#chat-rows`.
    fn select_visible_list_row_preserving_scroll(&mut self) {
        let scroll_top = self.chat_list_scroll_top();
        let viewport_h = f32::from(self.chat_list.scroll.bounds().size.height);
        let viewport_bottom = if viewport_h > 0. {
            scroll_top + viewport_h
        } else {
            f32::INFINITY
        };
        let current = self.chat_list.keys.list_keyboard();
        let mut y = 0.0_f32;
        let mut sel_ix = 0_usize;
        let mut first_row: Option<(usize, ListRow)> = None;
        let mut first_overlapping: Option<(usize, ListRow)> = None;
        let mut first_midpoint: Option<(usize, ListRow)> = None;

        for item in &self.chat_list.items {
            let top = y;
            let bottom = y + f32::from(item.height());
            y = bottom;
            let Some(row) = item.list_row() else {
                continue;
            };
            let idx = sel_ix;
            sel_ix += 1;

            if current == Some(row) && bottom > scroll_top && top < viewport_bottom {
                self.chat_list.keys.set_list_index(Some(idx));
                return;
            }
            if first_row.is_none() {
                first_row = Some((idx, row));
            }
            if first_overlapping.is_none() && bottom > scroll_top && top < viewport_bottom {
                first_overlapping = Some((idx, row));
            }
            if first_midpoint.is_none()
                && (top + bottom) * 0.5 >= scroll_top
                && top < viewport_bottom
            {
                first_midpoint = Some((idx, row));
            }
        }

        if let Some((idx, row)) = first_midpoint.or(first_overlapping).or(first_row) {
            self.chat_list.keys.select_list_keyboard(row, Some(idx));
        }
    }

    /// Select the default keyboard row for `rows` (the open chat if present,
    /// else the first selectable row, skipping `StoryStrip`) and scroll it
    /// into view using `self.chat_list.items` indexing.
    fn select_default_list_row(&mut self, rows: &[(usize, ListRow)]) {
        if let Some(open_id) = self.session().and_then(|s| s.open_chat_id())
            && let Some((sel_ix, &(item_ix, row))) = rows
                .iter()
                .enumerate()
                .find(|(_, (_, candidate))| *candidate == ListRow::Chat(open_id))
        {
            self.chat_list.keys.select_list_keyboard(row, Some(sel_ix));
            self.chat_list
                .scroll
                .scroll_to_item(item_ix, ScrollStrategy::Nearest);
            return;
        }
        if let Some(&(item_ix, first)) = rows.first() {
            self.chat_list.keys.select_list_keyboard(first, Some(0));
            self.chat_list
                .scroll
                .scroll_to_item(item_ix, ScrollStrategy::Nearest);
        }
    }

    /// Reconcile keyboard highlight after `self.chat_list.items` is rebuilt and
    /// before `v_virtual_list` computes its visible range, returning the total
    /// count of selectable rows (excluding `StoryStrip`):
    /// - updates the tracked selectable index when the highlighted row moved;
    /// - clamps to `min(old_ix, new_len - 1)` when the highlighted row disappeared;
    /// - applies any deferred `ListViewFocus` (`RevealSelected` for Archive/Community
    ///   `Escape` restore, or `ReenterView` when `#chat-rows` stays focused
    ///   across a view/folder switch).
    pub(in crate::ui) fn reconcile_list_highlight(&mut self, window: &Window) -> usize {
        if self.chat_list.keys.list_keyboard().is_none() && !self.chat_list.keys.has_view_focus() {
            self.chat_list.keys.set_list_index(None);
            return self
                .chat_list
                .items
                .iter()
                .filter(|item| item.list_row().is_some())
                .count();
        }
        let rows = list_rows(&self.chat_list.items);
        let total = rows.len();
        let view_focus = self.chat_list.keys.take_view_focus();
        let mut reenter = matches!(view_focus, ListViewFocus::ReenterView);
        match self.chat_list.keys.list_keyboard() {
            None => self.chat_list.keys.set_list_index(None),
            Some(current) => {
                if let Some((sel_ix, _)) = rows
                    .iter()
                    .enumerate()
                    .find(|(_, (_, candidate))| *candidate == current)
                {
                    self.chat_list.keys.set_list_index(Some(sel_ix));
                } else if rows.is_empty() {
                    self.chat_list.keys.drop_list_keyboard();
                    reenter = true;
                } else {
                    let clamped = self
                        .chat_list
                        .keys
                        .list_index()
                        .unwrap_or(0)
                        .min(rows.len().saturating_sub(1));
                    if let Some(&(item_ix, neighbor)) = rows.get(clamped) {
                        self.chat_list
                            .keys
                            .select_list_keyboard(neighbor, Some(clamped));
                        self.chat_list
                            .scroll
                            .scroll_to_item(item_ix, ScrollStrategy::Nearest);
                    }
                }
            }
        }
        if matches!(view_focus, ListViewFocus::RevealSelected)
            && let Some(target) = self.chat_list.keys.list_keyboard()
            && let Some(&(item_ix, _)) = rows.iter().find(|(_, candidate)| *candidate == target)
        {
            self.chat_list
                .scroll
                .scroll_to_item(item_ix, ScrollStrategy::Nearest);
        }
        if reenter
            && self.chat_list_wants_keyboard_focus(window)
            && self.chat_list.keys.list_keyboard().is_none()
        {
            if rows.is_empty() {
                self.chat_list.keys.request_reenter_view();
            } else {
                self.select_default_list_row(&rows);
            }
        }
        total
    }

    /// Activate one selectable chat-list row (shared by keyboard `Enter` and
    /// AccessKit `Action::Click`, bypassing pointer-center click synthesis).
    pub(super) fn activate_list_row(
        &mut self,
        row: ListRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            ListRow::Archive => self.open_archive_folder(cx),
            ListRow::Community(community_id) => {
                self.enter_community_chat_list_mode(community_id, cx);
            }
            ListRow::Chat(id) if self.selecting_chats() => {
                self.toggle_chat_selected(id, cx);
            }
            ListRow::Chat(id) => {
                self.select_listed_chat(id, window, cx);
                self.focus_clicked_chat(id, window, cx);
            }
        }
        self.notify_sidebar(cx);
    }

    /// Whether a lock screen, kit dialog, menu bar, context menu, modal/popup
    /// overlay covering the sidebar (`sidebar_blocking_layer_open`), Settings,
    /// onboarding, call overlay, disk screen, reaction selector, or main menu
    /// grid is open and must block sidebar chat-list, folder-tab, and
    /// stories-strip actions.
    pub(super) fn sidebar_overlay_blocked(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.shortcut_blocked(window, cx)
            || self.sidebar_blocking_layer_open()
            || self.settings.open()
            || self.first_run_active()
            || self.call_overlay_open()
            || self.shows_disk_screen()
            || self.pickers.media_panel.selector_anchor().is_some()
            || self.main_menu_grid_open()
    }

    /// Whether `#chat-rows` is currently active, unobscured by a modal/viewer/
    /// menu/Settings overlay, and still contains `row`. Direct AccessKit row
    /// actions bypass pointer hit-testing, so every handler checks this inside
    /// `in_screen_scope` before mutating state or moving focus.
    fn can_handle_chat_list_row_a11y(
        &self,
        row: ListRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        !self.sidebar_overlay_blocked(window, cx)
            && self.chat_list.tab == SidebarTab::Chats
            && !self.newsfeed.is_open()
            && !self.search_is_open()
            && self
                .chat_list
                .items
                .iter()
                .any(|item| item.list_row() == Some(row))
    }

    /// AccessKit `Action::Focus` on a chat-list row: focus `#chat-rows`,
    /// highlight `row`, and scroll it into view.
    fn a11y_focus_list_row(&mut self, row: ListRow, window: &mut Window, cx: &mut Context<Self>) {
        self.select_list_row(row);
        self.focus_chat_list(window, cx);
    }

    /// AccessKit `Action::ScrollIntoView` on a chat-list row: scroll without
    /// changing focus or keyboard highlight.
    fn a11y_scroll_list_row_into_view(&mut self, row: ListRow, cx: &mut Context<Self>) {
        if let Some((item_ix, _)) = self
            .chat_list
            .items
            .iter()
            .enumerate()
            .find(|(_, item)| item.list_row() == Some(row))
        {
            self.chat_list
                .scroll
                .scroll_to_item(item_ix, ScrollStrategy::Nearest);
            self.notify_sidebar(cx);
        }
    }

    /// Attach 1-based `aria_position_in_set`, `aria_active_descendant()` (when
    /// keyboard-highlighted), and explicit AccessKit `Click` / `Focus` /
    /// `ScrollIntoView` handlers to a rendered chat-list row.
    pub(super) fn attach_chat_list_row_a11y<E>(
        &self,
        row: E,
        key: ListRow,
        pos_in_set: usize,
        highlighted: bool,
        cx: &mut Context<Self>,
    ) -> E
    where
        E: IntoElement + Styled + StatefulInteractiveElement,
    {
        let epoch = self.screen_epoch();
        let click_app = cx.weak_entity();
        let focus_app = cx.weak_entity();
        let scroll_app = cx.weak_entity();
        row.aria_position_in_set(pos_in_set)
            .when(highlighted, |row| row.aria_active_descendant())
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                let _ = click_app.update(cx, |this, cx| {
                    if this.account.passcode.is_locked() {
                        return;
                    }
                    this.in_screen_scope(epoch, cx, |this, cx| {
                        if !this.can_handle_chat_list_row_a11y(key, window, cx) {
                            return;
                        }
                        this.activate_list_row(key, window, cx);
                    });
                });
            })
            .on_a11y_action(AccessibleAction::Focus, move |_, window, cx| {
                let _ = focus_app.update(cx, |this, cx| {
                    if this.account.passcode.is_locked() {
                        return;
                    }
                    this.in_screen_scope(epoch, cx, |this, cx| {
                        if !this.can_handle_chat_list_row_a11y(key, window, cx) {
                            return;
                        }
                        this.a11y_focus_list_row(key, window, cx);
                    });
                });
            })
            .on_a11y_action(AccessibleAction::ScrollIntoView, move |_, window, cx| {
                let _ = scroll_app.update(cx, |this, cx| {
                    if this.account.passcode.is_locked() {
                        return;
                    }
                    this.in_screen_scope(epoch, cx, |this, cx| {
                        if !this.can_handle_chat_list_row_a11y(key, window, cx) {
                            return;
                        }
                        this.a11y_scroll_list_row_into_view(key, cx);
                    });
                });
            })
    }

    /// Open the context menu of the highlighted `#chat-rows` entry anchored
    /// beside that row (`Shift+F10`). Inactive in multi-select mode.
    pub(in crate::ui) fn open_highlighted_row_context_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.chat_list_key_scope(window, cx) != Some(Scope::List) {
            return false;
        }
        if self.selecting_chats() {
            return true;
        }
        let rows = list_rows(&self.chat_list.items);
        let Some((item_ix, row)) = self
            .list_current(&rows)
            .and_then(|current| rows.iter().copied().find(|(_, cand)| *cand == current))
        else {
            return true;
        };
        if !self.chat_list.keys.rendered_item_range().contains(&item_ix) {
            self.chat_list
                .scroll
                .scroll_to_item(item_ix, ScrollStrategy::Nearest);
        }
        let anchor = self.chat_list_row_menu_anchor(item_ix, cx);
        match row {
            ListRow::Chat(id) => {
                self.admin.community.flow.row_menu = None;
                self.message_ui.menu.open_row(ChatMenuState::at(id, anchor));
            }
            ListRow::Archive => {
                self.admin.community.flow.row_menu = None;
                self.message_ui.menu.open_archive(anchor);
            }
            ListRow::Community(community_id) => {
                self.message_ui.menu.close_menu();
                self.admin.community.flow.row_menu = Some(RowMenu::at(community_id, anchor));
            }
        }
        cx.notify();
        true
    }

    /// Window-coordinate anchor beside item `item_ix` inside `#chat-rows`,
    /// clamped inside the list viewport and respecting RTL layout direction.
    fn chat_list_row_menu_anchor(&self, item_ix: usize, cx: &App) -> Point<Pixels> {
        let viewport = self.chat_list.scroll.bounds();
        if viewport.size.height <= px(0.) || viewport.size.width <= px(0.) {
            return point(px(24.), px(96.));
        }
        let row_top = self
            .chat_list
            .items
            .iter()
            .take(item_ix)
            .map(|item| item.height())
            .fold(px(0.), |acc, h| acc + h);
        let row_h = self
            .chat_list
            .items
            .get(item_ix)
            .map_or(px(0.), |item| item.height());
        let raw_y = viewport.origin.y + self.chat_list.scroll.offset().y + row_top + row_h * 0.5;
        let min_y = viewport.top() + px(8.);
        let max_y = (viewport.bottom() - px(8.)).max(min_y);
        let y = raw_y.clamp(min_y, max_y);
        let x = if gpui_kit::base::LayoutDirection::global(cx).is_rtl() {
            (viewport.right() - px(24.)).max(viewport.left())
        } else {
            (viewport.left() + px(24.)).min(viewport.right())
        };
        point(x, y)
    }
}
