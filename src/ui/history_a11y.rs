//! Keyboard and screen-reader focus in the message history, after Telegram
//! Desktop's `HistoryInner` (`history/history_inner_widget.cpp`):
//!
//! - The history viewport is a strict `Role::List` whose `Role::ListItem`
//!   children are the day separators, the "Unread messages" bar, and the
//!   message rows (an album is one row), with 1-based `aria_position_in_set`
//!   and container `aria_size_of_set`.
//! - One item holds logical focus (`ChatUi::focus`); while `history_focus`
//!   holds direct keyboard focus, GPUI reports that item as the active
//!   descendant and draws a keyboard-only inset focus ring.
//! - Focus entering the history via keyboard or screen reader keeps the item
//!   focused before (reconciled on deletion/rebuild and scrolled back into view
//!   if offscreen), or picks the first message after the unread bar, else the
//!   newest. Plain mouse clicks on empty space leave focus unanchored until an
//!   arrow key or row click picks an item.
//! - Inner tab stops inside message rows are enabled only for the currently
//!   focused row while focus is inside the history (`skip_tab_stops` in
//!   vendored GPUI), so `Tab` / `Shift+Tab` never leak into neighbouring rows.
//! - New messages are announced only when the history held focus while the
//!   chat had no messages yet (`HistoryFocus::ArmedForFirst`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::history_a11y_render::HistoryA11yPositions;
use super::history_row::HistoryRow;
use super::menu_states::MessageMenuState;
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};
use quill::state::ScrollKey;
use quill::telegram::envelope::MessageContent;
use std::cell::Cell;
use std::rc::Rc;

/// Where the keyboard and the screen reader rest in the open chat's history.
/// Stored inside [`HistoryA11yCursor`] on `ChatUi` so changing chats starts clean.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum A11yFocus {
    #[default]
    None,
    /// A day separator, keyed by `civil.day_number()`.
    Day(i64),
    /// The "Unread messages" bar.
    Bar,
    Row(MessageId),
}

impl A11yFocus {
    /// The focused message row, if a row has it.
    pub(crate) fn row(self) -> Option<MessageId> {
        match self {
            Self::Row(id) => Some(id),
            _ => None,
        }
    }

    /// The focused day separator's civil day number, if a day has it.
    pub(crate) fn day(self) -> Option<i64> {
        match self {
            Self::Day(day) => Some(day),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn is_bar(self) -> bool {
        self == Self::Bar
    }
}

/// The history's focused item together with its last known index in `a11y_items`,
/// stored as one per-chat value so deletion/rebuild reconciliation can fall back
/// to a neighbour and chat switches reset both together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HistoryA11yCursor {
    pub(crate) focus: A11yFocus,
    pub(crate) last_index: Option<usize>,
}

impl HistoryA11yCursor {
    pub(crate) fn focus(self) -> A11yFocus {
        self.focus
    }

    pub(crate) fn row(self) -> Option<MessageId> {
        self.focus.row()
    }

    pub(crate) fn day(self) -> Option<i64> {
        self.focus.day()
    }

    #[cfg(test)]
    pub(crate) fn is_bar(self) -> bool {
        self.focus.is_bar()
    }

    pub(crate) fn set(&mut self, focus: A11yFocus, index: usize) {
        self.focus = focus;
        self.last_index = Some(index);
    }

    pub(crate) fn set_focus(&mut self, focus: A11yFocus) {
        if self.focus != focus || focus == A11yFocus::None {
            self.last_index = None;
        }
        self.focus = focus;
    }

    pub(crate) fn clear_row(&mut self) {
        if matches!(self.focus, A11yFocus::Row(_)) {
            self.focus = A11yFocus::None;
            self.last_index = None;
        }
    }
}

/// Whether the history has keyboard focus, and whether it waits for its
/// first messages. Focus leaving drops the wait with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum HistoryFocus {
    /// Neither the history nor anything inside it has keyboard focus.
    #[default]
    Away,
    /// The history (or something inside it) has keyboard focus.
    Focused,
    /// The history took focus while this chat had no messages: its first
    /// messages take focus when they arrive (`_announceFirstMessages`).
    ArmedForFirst(ChatId),
}

impl HistoryFocus {
    #[cfg(test)]
    pub(crate) fn is_focused(self) -> bool {
        self != Self::Away
    }

    pub(crate) fn armed(self) -> Option<ChatId> {
        match self {
            Self::ArmedForFirst(chat) => Some(chat),
            _ => None,
        }
    }

    /// A focus move spent the wait.
    fn disarm(&mut self) {
        if matches!(self, Self::ArmedForFirst(_)) {
            *self = Self::Focused;
        }
    }
}

/// Accessibility focus bookkeeping of the history.
pub(crate) struct HistoryA11y {
    pub(super) focus: HistoryFocus,
    pub(super) positions: HistoryA11yPositions,
    /// Per-frame guard so at most one `Role::ListItem` claims
    /// `aria_active_descendant` in a given draw pass.
    pub(super) active_descendant_claimed: Cell<bool>,
    /// Focus subscriptions owned by `MessageUi` (`on_focus_in`, `on_focus_out`,
    /// `on_focus`, `on_blur`).
    _subscriptions: Vec<Subscription>,
    /// Tests: act as if a screen reader read the window (the test platform
    /// has no accessibility client).
    #[cfg(test)]
    pub(super) force_screen_reader: bool,
}

impl HistoryA11y {
    pub(crate) fn new(
        handle: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<QuillApp>,
    ) -> Self {
        let subscriptions = install(handle, window, cx);
        Self {
            focus: HistoryFocus::Away,
            positions: HistoryA11yPositions::default(),
            active_descendant_claimed: Cell::new(false),
            _subscriptions: subscriptions,
            #[cfg(test)]
            force_screen_reader: false,
        }
    }
}

/// One accessibility child of the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum A11yItem {
    /// The day separator above the row at this index.
    Day(usize),
    /// The "Unread messages" bar above the row at this index.
    Bar(usize),
    /// The message row at this index.
    Row(usize),
}

impl A11yItem {
    pub(crate) fn row_ix(self) -> usize {
        match self {
            Self::Day(ix) | Self::Bar(ix) | Self::Row(ix) => ix,
        }
    }
}

/// A key that moves accessibility focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum A11yKey {
    Up,
    Down,
    /// Page Up / Page Down move by this many children (a screen of rows).
    PageUp(usize),
    PageDown(usize),
    Home,
    End,
}

/// The history's accessibility children in visual order: any day separator sits
/// before the unread bar, which sits before the message row itself.
pub(crate) fn a11y_items(rows: &[HistoryRow]) -> Vec<A11yItem> {
    let mut items = Vec::with_capacity(rows.len().saturating_add(4));
    for (ix, row) in rows.iter().enumerate() {
        if row.day_label().is_some() && row.day_number().is_some() {
            items.push(A11yItem::Day(ix));
        }
        if row.unread_divider() {
            items.push(A11yItem::Bar(ix));
        }
        items.push(A11yItem::Row(ix));
    }
    items
}

/// The child focus goes to when nothing is focused: the one after the
/// unread bar, else the last.
pub(crate) fn default_focus(items: &[A11yItem]) -> Option<usize> {
    let last = items.len().checked_sub(1)?;
    let bar = items
        .iter()
        .position(|item| matches!(item, A11yItem::Bar(_)));
    Some(match bar {
        Some(bar) if bar < last => bar.saturating_add(1),
        _ => last,
    })
}

/// Where `key` takes focus among `count` children, `None` when it stays.
pub(crate) fn step(count: usize, current: Option<usize>, key: A11yKey) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let next = match (key, current) {
        (A11yKey::Up | A11yKey::Down, None) => last,
        (A11yKey::Up, Some(at)) => at.saturating_sub(1),
        (A11yKey::Down, Some(at)) => at.saturating_add(1).min(last),
        // tdesktop pages from the focused child only.
        (A11yKey::PageUp(_) | A11yKey::PageDown(_), None) => return None,
        (A11yKey::PageUp(page), Some(at)) => at.saturating_sub(page.max(1)),
        (A11yKey::PageDown(page), Some(at)) => at.saturating_add(page.max(1)).min(last),
        (A11yKey::Home, _) => 0,
        (A11yKey::End, _) => last,
    };
    (Some(next) != current).then_some(next)
}

/// The exact index of `focus` in `items` for `rows`, without fallback.
pub(crate) fn find_focus(
    rows: &[HistoryRow],
    items: &[A11yItem],
    focus: A11yFocus,
) -> Option<usize> {
    match focus {
        A11yFocus::None => None,
        A11yFocus::Day(day) => items.iter().position(|item| match item {
            A11yItem::Day(ix) => rows.get(*ix).and_then(HistoryRow::day_number) == Some(day),
            _ => false,
        }),
        A11yFocus::Bar => items
            .iter()
            .position(|item| matches!(item, A11yItem::Bar(_))),
        A11yFocus::Row(id) => items.iter().position(|item| match item {
            A11yItem::Row(ix) => rows.get(*ix).is_some_and(|row| row.contains(id)),
            _ => false,
        }),
    }
}

/// Resolve `cursor` against `rows`/`items`: exact match first, else fall back
/// to the neighbour at `last_index` if the previously focused item disappeared
/// (e.g. deleted message or shifted day header).
pub(crate) fn reconcile_focus(
    rows: &[HistoryRow],
    items: &[A11yItem],
    cursor: HistoryA11yCursor,
) -> Option<usize> {
    if cursor.focus == A11yFocus::None || items.is_empty() {
        return None;
    }
    find_focus(rows, items, cursor.focus)
        .or_else(|| cursor.last_index.map(|last| last.min(items.len() - 1)))
}

/// The `A11yFocus` key for `item` in `rows`.
pub(crate) fn focus_for_item(rows: &[HistoryRow], item: A11yItem) -> Option<A11yFocus> {
    match item {
        A11yItem::Day(ix) => rows
            .get(ix)
            .and_then(HistoryRow::day_number)
            .map(A11yFocus::Day),
        A11yItem::Bar(_) => Some(A11yFocus::Bar),
        A11yItem::Row(ix) => rows
            .get(ix)
            .and_then(HistoryRow::first_id)
            .map(A11yFocus::Row),
    }
}

/// Starting item for `Up`/`Down` when no item is anchored yet (`current == None`):
/// starts from the visible viewport range (`scroll_view_probe`) rather than
/// jumping to the end of the loaded list.
fn visible_start_item(
    items: &[A11yItem],
    visible: Option<(usize, usize)>,
    key: A11yKey,
) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    if let Some((first, last)) = visible {
        return match key {
            A11yKey::Up => items
                .iter()
                .rposition(|item| matches!(item, A11yItem::Row(ix) if *ix <= last))
                .or_else(|| items.len().checked_sub(1)),
            A11yKey::Down => items
                .iter()
                .position(|item| matches!(item, A11yItem::Row(ix) if *ix >= first))
                .or(Some(0)),
            _ => step(items.len(), None, key),
        };
    }
    step(items.len(), None, key)
}

impl QuillApp {
    /// A screen reader is on and reads the window. Neither the agent UI
    /// driver, which only forces the tree to be built, nor another
    /// accessibility client (macOS `AXVisualSupportAgent`, a window manager)
    /// counts: the user's keys keep their ordinary meaning.
    pub(super) fn screen_reader_on(&self, window: &Window) -> bool {
        #[cfg(test)]
        if self.message_ui.a11y.force_screen_reader {
            return true;
        }
        window.is_a11y_system_active() && quill::screen_reader::running()
    }

    /// Something reads the accessibility tree this frame: a screen reader,
    /// another accessibility client, or the agent UI driver.
    pub(super) fn a11y_tree_wanted(&self, window: &Window) -> bool {
        #[cfg(test)]
        if self.message_ui.a11y.force_screen_reader {
            return true;
        }
        window.is_a11y_active()
    }

    /// Whether the history viewport has direct keyboard focus and the last
    /// input was from the keyboard: the focused `ListItem` then draws its
    /// inset focus ring (hidden on mouse clicks and when `Tab` moves into an
    /// inner control).
    pub(super) fn history_focus_visible(&self, window: &Window) -> bool {
        self.message_ui.history_focus.is_focused(window) && window.last_input_was_keyboard()
    }

    /// Whether a lock screen, kit dialog, menu bar, context menu, media panel,
    /// or modal/overlay covering the active window's message history is open
    /// and must block direct history AccessKit actions or context menus.
    pub(super) fn history_overlay_blocked(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let in_window = self.windows.in_window();
        Self::focus_is_within(window, &["PopupMenu"])
            || self.shortcut_blocked(window, cx)
            || self.context_menu_open()
            || self.history_blocking_layer_open()
            || self.pickers.media_panel.is_open()
            || (!in_window
                && (self.settings.open()
                    || self.first_run_active()
                    || self.call_overlay_open()
                    || self.shows_disk_screen()
                    || self.main_menu_grid_open()))
    }

    /// The scroll key identifying the currently displayed history view.
    pub(super) fn current_scroll_key(&self) -> Option<ScrollKey> {
        let session = self.session()?;
        let viewed_chat = self.viewed_chat()?;
        let viewed_topic = self.viewed_topic();
        let thread_id = session.thread_for_chat(viewed_chat).map(|t| t.thread_id);
        let saved_scope = self.saved_view_scope();
        Some((
            viewed_chat.0,
            viewed_topic,
            thread_id.or(saved_scope).unwrap_or(0),
        ))
    }

    /// The rows currently displayed by the active chat/topic/thread/saved view,
    /// or `&[]` when the view is empty/loading/failed or `history.rows` still
    /// belongs to a previous chat.
    pub(super) fn current_history_rows(&self) -> &[HistoryRow] {
        let Some(key) = self.current_scroll_key() else {
            return &[];
        };
        if self.history.rows.is_empty() || self.history.anchor.key() != Some(key) {
            return &[];
        }
        if self.open_pinned_view_chat().is_some()
            || self.saved_mode() == Some(super::saved_sublists::SavedMode::Sublists)
        {
            return &[];
        }
        let Some(session) = self.session() else {
            return &[];
        };
        if session.thread_unavailable() {
            return &[];
        }
        let chat = ChatId(key.0);
        // Check emptiness/loading for the active view kind.
        if key.2 == 0 {
            if let Some(topic) = key.1 {
                let empty = session
                    .threads
                    .topic_histories
                    .get(&(chat.0, topic))
                    .is_none_or(|h| h.messages.is_empty());
                if empty {
                    return &[];
                }
            } else {
                let main_empty = (session
                    .histories
                    .get(&chat.0)
                    .is_none_or(|h| h.messages.is_empty())
                    || session.history_loading(chat))
                    && !self.vanishing_in_emptied(chat);
                if main_empty {
                    return &[];
                }
            }
        }
        &self.history.rows
    }

    /// `Shift+F10` / Menu key on the focused history list: open the focused
    /// message's context menu anchored to its painted bounds (clamped to
    /// `viewport.readable` with RTL support). On day separators and the unread
    /// bar this is a clean no-op without propagation.
    pub(super) fn history_show_context_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.history_overlay_blocked(window, cx)
            || !self.message_ui.history_focus.is_focused(window)
        {
            return;
        }
        let Some(focus_id) = self.chat_ui.focus.row() else {
            return;
        };
        let target = {
            let rows = self.current_history_rows();
            rows.iter().enumerate().find_map(|(ix, row)| {
                if !row.contains(focus_id) {
                    return None;
                }
                let message = row.message(focus_id).or_else(|| row.first_message())?;
                Some((ix, message.chat_id, message.id))
            })
        };
        let Some((ix, chat_id, message_id)) = target else {
            return;
        };
        let position = self.history_row_menu_anchor(ix, window, cx);
        self.open_message_menu(
            MessageMenuState {
                chat_id,
                message_id,
                position,
            },
            window,
            cx,
        );
        cx.notify();
    }

    fn history_row_menu_anchor(&self, row_ix: usize, window: &Window, cx: &App) -> Point<Pixels> {
        let readable = self.history.viewport.get().map(|v| v.readable);
        let hit = self.history.hit_rows.try_borrow().ok().and_then(|hits| {
            hits.iter()
                .find(|(ix, _)| *ix == row_ix)
                .map(|(_, bounds)| *bounds)
        });
        let is_rtl = gpui_kit::base::LayoutDirection::global(cx).is_rtl();
        match (hit, readable) {
            (Some(row), Some(vp)) if vp.size.width > px(0.) && vp.size.height > px(0.) => {
                let min_y = vp.top() + px(8.);
                let max_y = (vp.bottom() - px(8.)).max(min_y);
                let y = row.center().y.clamp(min_y, max_y);
                let min_x = vp.left() + px(16.);
                let max_x = (vp.right() - px(16.)).max(min_x);
                let raw_x = if is_rtl {
                    row.right() - px(24.)
                } else {
                    row.left() + px(24.)
                };
                point(raw_x.clamp(min_x, max_x), y)
            }
            (_, Some(vp)) if vp.size.width > px(0.) && vp.size.height > px(0.) => vp.center(),
            (Some(row), _) => row.center(),
            (None, _) => {
                let size = window.viewport_size();
                point(size.width * 0.5, size.height * 0.5)
            }
        }
    }

    /// The accessibility child focused now, if it is still in the list.
    #[cfg(test)]
    pub(super) fn history_a11y_current(&self, items: &[A11yItem]) -> Option<usize> {
        find_focus(
            self.current_history_rows(),
            items,
            self.chat_ui.focus.focus(),
        )
    }

    fn item_on_screen(&self, item: A11yItem, row_count: usize) -> bool {
        let ix = item.row_ix();
        if let Some(readable) = self
            .history
            .viewport
            .get()
            .map(|v| v.readable)
            .filter(|vp| vp.size.width > px(0.) && vp.size.height > px(0.))
            && let Ok(hits) = self.history.hit_rows.try_borrow()
            && !hits.is_empty()
        {
            return hits
                .iter()
                .find(|(row_ix, _)| *row_ix == ix)
                .is_some_and(|(_, row_bounds)| {
                    let (top, bottom) = match (
                        self.current_history_rows()
                            .get(ix)
                            .is_some_and(HistoryRow::unread_divider),
                        self.history.hit_bar.get(),
                    ) {
                        (true, Some(bar))
                            if bar.top() >= row_bounds.top() - px(1.)
                                && bar.bottom() <= row_bounds.bottom() + px(1.) =>
                        {
                            match item {
                                A11yItem::Bar(_) => (bar.top(), bar.bottom()),
                                A11yItem::Row(_) => (bar.bottom(), row_bounds.bottom()),
                                A11yItem::Day(_) => (row_bounds.top(), bar.top()),
                            }
                        }
                        _ => (row_bounds.top(), row_bounds.bottom()),
                    };
                    let fits_inside =
                        top >= readable.top() - px(1.) && bottom <= readable.bottom() + px(1.);
                    let spans_viewport =
                        top <= readable.top() + px(1.) && bottom >= readable.bottom() - px(1.);
                    fits_inside || spans_viewport
                });
        }
        self.history
            .scroll_view_probe
            .get()
            .is_some_and(|(first, last)| {
                let above_ok = ix > first || (ix == first && first == 0);
                let below_ok = ix < last || (ix == last && last.saturating_add(1) >= row_count);
                above_ok && below_ok
            })
    }

    /// Anchor `chat_ui.focus` and selection anchor onto `item` at `item_index`
    /// without scrolling. Returns whether `item` resolved to a focus target.
    pub(super) fn anchor_history_a11y_cursor(&mut self, item: A11yItem, item_index: usize) -> bool {
        let Some(next_focus) = focus_for_item(self.current_history_rows(), item) else {
            return false;
        };
        if let A11yFocus::Row(id) = next_focus {
            self.set_selection_anchor(id);
        }
        self.chat_ui.focus.set(next_focus, item_index);
        self.message_ui.a11y.focus.disarm();
        true
    }

    /// Focus `item` at `item_index` in `a11y_items`: day separator, unread bar,
    /// or message row.
    fn set_history_a11y_focus(
        &mut self,
        item: A11yItem,
        item_index: usize,
        cx: &mut Context<Self>,
    ) {
        let (row_count, next_focus) = {
            let rows = self.current_history_rows();
            (rows.len(), focus_for_item(rows, item))
        };
        let Some(next_focus) = next_focus else {
            return;
        };
        if let A11yFocus::Row(id) = next_focus {
            self.set_selection_anchor(id);
        }
        self.chat_ui.focus.set(next_focus, item_index);
        self.message_ui.a11y.focus.disarm();
        if !self.item_on_screen(item, row_count) {
            self.scroll_row_to_view_top(item.row_ix(), cx);
        }
        self.notify_conversation(cx);
    }

    /// Coalesced focus lifecycle handler invoked after draw completes.
    fn history_a11y_focus_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.message_ui.history_focus.is_focused(window) {
            self.history_a11y_focus_in(window, cx);
        } else if self.message_ui.history_focus.contains_focused(window, cx) {
            self.message_ui.a11y.focus = HistoryFocus::Focused;
            self.notify_conversation(cx);
        } else {
            self.message_ui.a11y.focus = HistoryFocus::Away;
            self.notify_conversation(cx);
        }
    }

    /// Focus entered `history_focus` directly (`focusInEvent`).
    pub(super) fn history_a11y_focus_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The call runs a frame after the focus event: focus that already
        // left again must not leave the history armed or focused.
        if !self.message_ui.history_focus.is_focused(window) {
            return;
        }
        let (items, row_count, kept_target) = {
            let rows = self.current_history_rows();
            let items = a11y_items(rows);
            let kept = reconcile_focus(rows, &items, self.chat_ui.focus).and_then(|pos| {
                let &item = items.get(pos)?;
                let target = focus_for_item(rows, item)?;
                Some((pos, item, target))
            });
            (items, rows.len(), kept)
        };
        if items.is_empty() {
            self.message_ui.a11y.focus = match self.viewed_chat() {
                Some(chat) => HistoryFocus::ArmedForFirst(chat),
                None => HistoryFocus::Focused,
            };
            self.notify_conversation(cx);
            return;
        }
        self.message_ui.a11y.focus = HistoryFocus::Focused;
        if !(window.last_input_was_keyboard() || self.screen_reader_on(window)) {
            self.notify_conversation(cx);
            return;
        }
        if let Some((kept, item, target_focus)) = kept_target {
            self.chat_ui.focus.set(target_focus, kept);
            if !self.item_on_screen(item, row_count) {
                self.scroll_row_to_view_top(item.row_ix(), cx);
            }
            self.notify_conversation(cx);
            return;
        }
        if let Some(at) = default_focus(&items)
            && let Some(&item) = items.get(at)
        {
            self.set_history_a11y_focus(item, at, cx);
        } else {
            self.notify_conversation(cx);
        }
    }

    /// The history rows were rebuilt: the first messages of a chat whose
    /// empty history holds focus take accessibility focus.
    pub(super) fn history_a11y_rows_changed(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.message_ui.a11y.focus.armed() else {
            return;
        };
        if self.viewed_chat() != Some(chat) {
            self.message_ui.a11y.focus = HistoryFocus::Focused;
            return;
        }
        let target = {
            let rows = self.current_history_rows();
            if rows.is_empty() {
                return;
            }
            let items = a11y_items(rows);
            default_focus(&items).and_then(|at| items.get(at).copied().map(|item| (item, at)))
        };
        if let Some((item, at)) = target {
            self.set_history_a11y_focus(item, at, cx);
        }
    }

    /// A navigation key while the history (or an inner control inside a row)
    /// has focus. `Some(handled)` when the key belongs to history item
    /// navigation; `None` leaves it to ordinary scrolling/selection handling.
    pub(super) fn history_a11y_key(
        &mut self,
        key: A11yKey,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let in_history = self.message_ui.history_focus.contains_focused(window, cx);
        if !in_history {
            return None;
        }
        // A row's own menu or text field keeps its keys: `Some(false)`
        // propagates them, `None` would scroll the history under it.
        if Self::focus_is_within(window, &["PopupMenu", "Input"]) {
            return Some(false);
        }
        if self.history_overlay_blocked(window, cx) {
            return None;
        }
        let (items, current) = {
            let rows = self.current_history_rows();
            let items = a11y_items(rows);
            if items.is_empty() {
                return None;
            }
            let current = reconcile_focus(rows, &items, self.chat_ui.focus);
            (items, current)
        };
        let direct = self.message_ui.history_focus.is_focused(window);
        if extend {
            // Shift+Up / Down: grow the selection from the focused message.
            let chat = self.session().and_then(|s| s.open_chat_id())?;
            if !direct {
                window.focus(&self.message_ui.history_focus, cx);
            }
            if !matches!(self.chat_ui.focus.focus(), A11yFocus::Row(_)) {
                self.chat_ui.focus.set_focus(A11yFocus::None);
            }
            if !self.selecting_in(chat) {
                self.toggle_focused_selection_by_key(window, cx);
            }
            let older = key == A11yKey::Up;
            let _ = self.step_selection_focus(older, true, window, cx);
            return Some(true);
        }
        if matches!(key, A11yKey::Up | A11yKey::Down)
            && self
                .session()
                .and_then(|s| s.open_chat_id())
                .is_some_and(|chat| self.selecting_in(chat))
        {
            // Plain Up / Down while multi-selecting stay on selectable rows
            // instead of stepping onto day separators or the unread bar.
            if !direct {
                window.focus(&self.message_ui.history_focus, cx);
            }
            let _ = self.step_selection_focus(key == A11yKey::Up, false, window, cx);
            return Some(true);
        }
        // After a mouse click on empty space (`current == None`), PageUp and
        // PageDown keep ordinary viewport scrolling.
        if current.is_none() && matches!(key, A11yKey::PageUp(_) | A11yKey::PageDown(_)) {
            return None;
        }
        self.end_landing();
        self.cancel_unread_seek();
        if !direct {
            window.focus(&self.message_ui.history_focus, cx);
        }
        match key {
            A11yKey::End => {
                if let Some(last) = items.len().checked_sub(1)
                    && let Some(&item) = items.get(last)
                {
                    let _ = self.anchor_history_a11y_cursor(item, last);
                }
                if self.history.had_newer {
                    self.jump_to_latest_messages(cx);
                } else {
                    self.history
                        .scroller
                        .update(cx, |state, cx| state.scroll_to_end(cx));
                }
                self.notify_conversation(cx);
                return Some(true);
            }
            A11yKey::Home => {
                if let Some(&item) = items.first() {
                    let _ = self.anchor_history_a11y_cursor(item, 0);
                }
                self.scroll_row_to_view_top(0, cx);
                self.maybe_auto_load_older(cx);
                self.notify_conversation(cx);
                return Some(true);
            }
            _ => {}
        }
        let next = match current {
            None => visible_start_item(&items, self.history.scroll_view_probe.get(), key),
            Some(at) => step(items.len(), Some(at), key),
        };
        if let Some(next_ix) = next
            && let Some(&item) = items.get(next_ix)
        {
            self.set_history_a11y_focus(item, next_ix, cx);
            if next_ix == 0 {
                self.maybe_auto_load_older(cx);
            } else if self.history.had_newer && next_ix.saturating_add(1) >= items.len() {
                self.maybe_auto_load_newer(cx);
            }
            return Some(true);
        }
        // Already at boundary: keep focus on `history_focus` and trigger edge paging.
        if matches!(key, A11yKey::Up | A11yKey::PageUp(_)) {
            self.maybe_auto_load_older(cx);
        } else if self.history.had_newer && matches!(key, A11yKey::Down | A11yKey::PageDown(_)) {
            self.maybe_auto_load_newer(cx);
        }
        if !direct {
            self.notify_conversation(cx);
        }
        Some(true)
    }

    /// Space with nothing selected: play or pause the focused message's
    /// voice message, audio file or video message (`playPauseFocusedMedia`).
    pub(super) fn history_a11y_play_pause(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !(window.last_input_was_keyboard() || self.screen_reader_on(window))
            || !self.message_ui.history_focus.is_focused(window)
        {
            return false;
        }
        let Some(focus) = self.chat_ui.focus.row() else {
            return false;
        };
        let Some(message) = self
            .current_history_rows()
            .iter()
            .find_map(|row| match row {
                HistoryRow::Single(inputs) if inputs.message.id == focus => {
                    Some(inputs.message.clone())
                }
                _ => None,
            })
        else {
            return false;
        };
        let chat = message.chat_id;
        match &message.content {
            MessageContent::VoiceNote(note) => {
                let (file, listened, duration) =
                    (note.file_id, note.is_listened, f64::from(note.duration));
                self.press_media(file, cx, |this, cx| {
                    this.toggle_voice_playback(chat, message.id, file, listened, duration, cx);
                });
            }
            MessageContent::Audio(audio) => {
                let (file, duration) = (audio.file_id, f64::from(audio.duration));
                self.press_media(file, cx, |this, cx| {
                    this.toggle_audio_playback(chat, message.id, file, duration, cx);
                });
            }
            MessageContent::VideoNote(note) => {
                if note.is_secret {
                    return false;
                }
                // The same as a click on the circle.
                self.play_video_note(chat, message.id, note, cx);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn a11y_focus_history_item(
        &mut self,
        target: A11yFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.history_overlay_blocked(window, cx) {
            return;
        }
        let found = {
            let rows = self.current_history_rows();
            let items = a11y_items(rows);
            find_focus(rows, &items, target)
                .and_then(|pos| items.get(pos).copied().map(|item| (item, pos)))
        };
        let Some((item, pos)) = found else {
            return;
        };
        self.set_history_a11y_focus(item, pos, cx);
        window.focus(&self.message_ui.history_focus, cx);
    }

    pub(super) fn a11y_scroll_history_item(
        &mut self,
        target: A11yFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.history_overlay_blocked(window, cx) {
            return;
        }
        let row_ix = {
            let rows = self.current_history_rows();
            let items = a11y_items(rows);
            find_focus(rows, &items, target)
                .and_then(|pos| items.get(pos).copied())
                .map(A11yItem::row_ix)
        };
        let Some(row_ix) = row_ix else {
            return;
        };
        self.scroll_row_to_view_top(row_ix, cx);
        self.notify_conversation(cx);
    }
}

/// Schedule one coalesced `history_a11y_focus_sync` per frame so simultaneous
/// `on_focus_in`+`on_focus` or `on_focus_out`+`on_blur` never queue duplicate
/// deferred redraws.
fn schedule_focus_sync(
    queued_frame: &Rc<Cell<Option<u64>>>,
    this: &mut QuillApp,
    window: &mut Window,
    cx: &mut Context<QuillApp>,
) {
    let frame = window.frame_number();
    if queued_frame.get() == Some(frame) {
        return;
    }
    queued_frame.set(Some(frame));
    let scope = this.window_scope_of(window);
    let queued = queued_frame.clone();
    this.defer_screen_in(window, cx, move |this, window, cx| {
        if queued.get() == Some(frame) {
            queued.set(None);
        }
        this.in_window_scope(scope, cx, |this, cx| {
            this.history_a11y_focus_sync(window, cx)
        });
    });
}

/// Track keyboard focus entering, leaving, focusing directly, and blurring the
/// history. Returned subscriptions live in `HistoryA11y` (owned by `MessageUi`).
pub(crate) fn install(
    handle: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<QuillApp>,
) -> Vec<Subscription> {
    let queued_frame = Rc::new(Cell::new(None));
    let q_in = queued_frame.clone();
    let on_in = cx.on_focus_in(handle, window, move |this, window, cx| {
        schedule_focus_sync(&q_in, this, window, cx);
    });
    let q_focus = queued_frame.clone();
    let on_focus = cx.on_focus(handle, window, move |this, window, cx| {
        schedule_focus_sync(&q_focus, this, window, cx);
    });
    let q_blur = queued_frame.clone();
    let on_blur = cx.on_blur(handle, window, move |this, window, cx| {
        schedule_focus_sync(&q_blur, this, window, cx);
    });
    let q_out = queued_frame;
    let on_out = cx.on_focus_out(handle, window, move |this, _, window, cx| {
        let scope = this.window_scope_of(window);
        this.in_window_scope(scope, cx, |this, _| {
            this.message_ui.a11y.focus = HistoryFocus::Away;
        });
        schedule_focus_sync(&q_out, this, window, cx);
    });
    vec![on_in, on_focus, on_blur, on_out]
}

#[cfg(test)]
mod unit_tests {
    use super::{
        A11yFocus, A11yItem, A11yKey, HistoryA11yCursor, a11y_items, default_focus, focus_for_item,
        reconcile_focus, step, visible_start_item,
    };
    use crate::ui::history_a11y_render::{HistoryA11yPositions, RowA11yPositions};
    use crate::ui::history_row::{ChromeSpot, HistoryRow, HistoryRowInputs, RowChrome};
    use quill::ids::{ChatId, MessageId};
    use quill::state::{HistoryMessage, OutboxReceiptView, SendState};
    use quill::telegram::envelope::{MessageContent, TextContent};

    #[test]
    fn keys_step_like_telegram_desktop() {
        assert_eq!(step(5, None, A11yKey::Up), Some(4));
        assert_eq!(step(5, None, A11yKey::Down), Some(4));
        assert_eq!(step(5, Some(2), A11yKey::Up), Some(1));
        assert_eq!(step(5, Some(0), A11yKey::Up), None);
        assert_eq!(step(5, Some(4), A11yKey::Down), None);
        assert_eq!(step(5, Some(4), A11yKey::PageUp(3)), Some(1));
        assert_eq!(step(5, Some(1), A11yKey::PageDown(10)), Some(4));
        assert_eq!(step(5, None, A11yKey::PageUp(3)), None);
        assert_eq!(step(5, Some(3), A11yKey::Home), Some(0));
        assert_eq!(step(5, Some(3), A11yKey::End), Some(4));
        assert_eq!(step(0, None, A11yKey::End), None);
    }

    #[test]
    fn default_focus_is_after_the_unread_bar_else_the_last() {
        let plain = [A11yItem::Row(0), A11yItem::Row(1), A11yItem::Row(2)];
        assert_eq!(default_focus(&plain), Some(2));
        let with_bar = [
            A11yItem::Row(0),
            A11yItem::Bar(1),
            A11yItem::Row(1),
            A11yItem::Row(2),
        ];
        assert_eq!(default_focus(&with_bar), Some(2));
        // A bar that is the last child is focused itself.
        assert_eq!(
            default_focus(&[A11yItem::Row(0), A11yItem::Bar(1)]),
            Some(1)
        );
        assert_eq!(default_focus(&[]), None);
    }

    #[test]
    fn cursor_set_focus_clears_stale_last_index_on_change() {
        let mut cursor = HistoryA11yCursor::default();
        cursor.set(A11yFocus::Row(MessageId(10)), 4);
        assert_eq!(cursor.last_index, Some(4));
        // Same focus keeps last_index.
        cursor.set_focus(A11yFocus::Row(MessageId(10)));
        assert_eq!(cursor.last_index, Some(4));
        // Switching to a different target without an index clears stale last_index.
        cursor.set_focus(A11yFocus::Row(MessageId(20)));
        assert_eq!(cursor.last_index, None);
    }

    fn make_row(id: i64, day: Option<(i64, &str)>, unread_divider: bool) -> HistoryRow {
        let message = HistoryMessage {
            id: MessageId(id),
            chat_id: ChatId(1),
            sender: None,
            is_outgoing: false,
            date: 1_700_000_000 + (id as i32),
            content: MessageContent::Text(TextContent {
                text: format!("msg {id}"),
                entities: Vec::new(),
                link_preview: None,
                link_preview_options: None,
                animated: None,
            }),
            send: SendState::Delivered,
            reply_to: None,
            forward_info: None,
            extras: Default::default(),
            interaction_info: None,
            is_pinned: false,
            media_album_id: 0,
            reply_markup: None,
            self_destruct: None,
            auto_delete: None,
            author_signature: None,
            ephemeral: None,
        };
        let chrome = RowChrome {
            sender: None,
            outgoing: false,
            receipt: OutboxReceiptView::None,
            sender_avatar: None,
            reply_header: None,
            forward_header: None,
            via_bot: None,
        };
        HistoryRow::Single(Box::new(HistoryRowInputs {
            message,
            chrome,
            chrome_stamp: 0,
            spot: ChromeSpot {
                sender_changed: false,
                next_same_sender: false,
                with_headers: false,
            },
            highlighted: false,
            run_start: false,
            joined_above: false,
            day_label: day.map(|(_, label)| label.to_string()),
            day_number: day.map(|(num, _)| num),
            unread_divider,
            fact_check_expanded: false,
            is_secret: false,
            vanishing: false,
        }))
    }

    #[test]
    fn a11y_items_and_positions_order_day_before_bar_before_row() {
        let rows = vec![
            make_row(10, Some((100, "Yesterday")), false),
            make_row(20, Some((101, "Today")), true),
            make_row(30, None, false),
        ];
        assert_eq!(
            a11y_items(&rows),
            vec![
                A11yItem::Day(0),
                A11yItem::Row(0),
                A11yItem::Day(1),
                A11yItem::Bar(1),
                A11yItem::Row(1),
                A11yItem::Row(2),
            ]
        );
        let positions = HistoryA11yPositions::compute(&rows);
        assert_eq!(positions.total, 6);
        assert_eq!(
            positions.by_row,
            vec![
                RowA11yPositions {
                    day: Some(1),
                    bar: None,
                    row: 2,
                },
                RowA11yPositions {
                    day: Some(3),
                    bar: Some(4),
                    row: 5,
                },
                RowA11yPositions {
                    day: None,
                    bar: None,
                    row: 6,
                },
            ]
        );
        // Default focus still lands on the first message after the unread bar.
        let items = a11y_items(&rows);
        assert_eq!(default_focus(&items), Some(4));
        assert_eq!(
            focus_for_item(&rows, items[4]),
            Some(A11yFocus::Row(MessageId(20)))
        );
    }

    #[test]
    fn day_focus_survives_prepending_older_messages_of_same_day() {
        let initial = vec![
            make_row(20, Some((101, "Today")), false),
            make_row(30, None, false),
        ];
        let initial_items = a11y_items(&initial);
        let mut cursor = HistoryA11yCursor::default();
        cursor.set(A11yFocus::Day(101), 0);
        assert_eq!(reconcile_focus(&initial, &initial_items, cursor), Some(0));

        // Prepending an older message from the same day shifts the day separator
        // onto the newly prepended row, keeping the same day_number (101).
        let prepended = vec![
            make_row(10, Some((101, "Today")), false),
            make_row(20, None, false),
            make_row(30, None, false),
        ];
        let prepended_items = a11y_items(&prepended);
        assert_eq!(
            reconcile_focus(&prepended, &prepended_items, cursor),
            Some(0)
        );
        assert_eq!(
            focus_for_item(&prepended, prepended_items[0]),
            Some(A11yFocus::Day(101))
        );
    }

    #[test]
    fn deleted_focused_item_falls_back_to_neighbour_via_last_index() {
        let rows = vec![
            make_row(10, Some((100, "Yesterday")), false),
            make_row(20, None, false),
            make_row(30, None, false),
        ];
        let items = a11y_items(&rows);
        let mut cursor = HistoryA11yCursor::default();
        // Focus row 30 (last item, index 3).
        cursor.set(A11yFocus::Row(MessageId(30)), 3);
        assert_eq!(reconcile_focus(&rows, &items, cursor), Some(3));

        // Delete row 30: reconciles to the new last index (2, row 20).
        let shorter = vec![
            make_row(10, Some((100, "Yesterday")), false),
            make_row(20, None, false),
        ];
        let shorter_items = a11y_items(&shorter);
        assert_eq!(reconcile_focus(&shorter, &shorter_items, cursor), Some(2));
        assert_eq!(
            focus_for_item(&shorter, shorter_items[2]),
            Some(A11yFocus::Row(MessageId(20)))
        );
    }

    #[test]
    fn visible_start_item_uses_viewport_range_instead_of_list_end() {
        let rows: Vec<_> = (0..10).map(|i| make_row(i + 1, None, false)).collect();
        let items = a11y_items(&rows);
        assert_eq!(
            visible_start_item(&items, Some((2, 5)), A11yKey::Up),
            Some(5)
        );
        assert_eq!(
            visible_start_item(&items, Some((2, 5)), A11yKey::Down),
            Some(2)
        );
        assert_eq!(step(items.len(), None, A11yKey::PageUp(3)), None);
        assert_eq!(step(items.len(), None, A11yKey::PageDown(3)), None);
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "history_a11y_tests.rs"]
mod tests;
