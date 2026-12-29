//! The keyboard shortcut pack, after Telegram Desktop: reply navigation
//! (`HistoryWidget::replyToPreviousMessage` / `replyToNextMessage`), attach
//! (`chooseAttach`), history scrolling and Delete on a selection
//! (`HistoryInner::keyPressEvent`), and the chat-list commands of
//! `core/shortcuts.cpp` (pinned chats, Saved Messages, Archive, Contacts,
//! first/last chat, folders, mark read, chat menu, chat preview).
//!
//! Every handler returns whether it used the key; the action listener
//! propagates the keystroke when it did not, so the composer (or any other
//! input) keeps keys the history has no claim on.
#![deny(clippy::indexing_slicing)]

use super::app::{ChatListFilter, PaneMode, QuillApp};
use super::chat_row::ChatListItem;
use super::chat_ui_state::A11yFocus;
use super::folder_tabs::{FOLDER_RAIL_CONTEXT, FOLDER_TABS_CONTEXT};
use super::history_a11y::A11yKey;
use super::menu_states::ChatMenuState;
use super::search_ui::SEARCH_TABS_CONTEXT;
use super::stories_strip_ui::STORY_TRAY_CONTEXT;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};

/// What a Cmd/Ctrl+Up / Down press does to the reply target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReplyNav {
    /// Reply to this message and show it.
    Reply(i64),
    /// Cmd/Ctrl+Down past the newest message: cancel the reply.
    Clear,
    /// Nothing to do; the key goes on to the focused input.
    Ignore,
}

/// `replyToPreviousMessage` / `replyToNextMessage` over the replyable
/// message ids of the open chat, oldest first. With no reply yet, Up starts
/// at the newest message (only when the window ends at the live edge) and
/// Down does nothing.
pub(super) fn reply_nav(
    ids: &[i64],
    current: Option<i64>,
    forward: bool,
    at_latest: bool,
) -> ReplyNav {
    let Some(current) = current else {
        return match (forward, ids.last()) {
            (false, Some(&last)) if at_latest => ReplyNav::Reply(last),
            _ => ReplyNav::Ignore,
        };
    };
    let Some(pos) = ids.iter().position(|&id| id == current) else {
        return ReplyNav::Ignore;
    };
    if forward {
        match ids.get(pos + 1) {
            Some(&next) => ReplyNav::Reply(next),
            None => ReplyNav::Clear,
        }
    } else if let Some(&previous) = pos.checked_sub(1).and_then(|before| ids.get(before)) {
        ReplyNav::Reply(previous)
    } else {
        ReplyNav::Ignore
    }
}

/// Where a page key scrolls the history, as a row index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PageTarget {
    /// Put this row at the top of the view.
    Row(usize),
    /// Already on the last page: go to the end.
    End,
}

/// PageUp: the row one page above, the rows on screen being
/// `first..=last` (one row of overlap is kept, like a page of text).
pub(super) fn page_up_target(first: usize, last: usize) -> PageTarget {
    PageTarget::Row(first.saturating_sub(last.saturating_sub(first).max(1)))
}

/// PageDown: the last visible row becomes the top one.
pub(super) fn page_down_target(first: usize, last: usize, count: usize) -> PageTarget {
    if last + 1 >= count {
        PageTarget::End
    } else {
        PageTarget::Row(last.max(first + 1))
    }
}

/// `CheckAndJumpToNearChatsFilter`: the neighbouring folder tab (the first
/// slot is "All chats"); no wrap-around at the ends.
pub(super) fn near_folder(
    tabs: &[Option<i32>],
    current: Option<i32>,
    forward: bool,
) -> Option<Option<i32>> {
    let pos = tabs.iter().position(|tab| *tab == current)?;
    let next = if forward {
        pos.checked_add(1)?
    } else {
        pos.checked_sub(1)?
    };
    tabs.get(next).copied()
}

/// The pinned chats of the list on screen, in on-screen order. A folder
/// shows a subset of the pinned chats, which keep their order.
pub(super) fn visible_pinned(visible: &[ChatId], pinned: &[i64]) -> Vec<ChatId> {
    visible
        .iter()
        .copied()
        .filter(|id| pinned.contains(&id.0))
        .collect()
}

/// Whether a focused message composer consumes PageUp (`up == true`) or
/// PageDown (`up == false`), matching Telegram Desktop's
/// `InputField::keyPressEvent`: keep the key while the caret can move or a
/// selection can collapse, and bubble to history scrolling only once empty or
/// when a single collapsed caret already rests at the corresponding edge.
pub(super) fn composer_consumes_page_key(
    up: bool,
    text_len: usize,
    cursor: usize,
    has_selection: bool,
    multi_cursor: bool,
) -> bool {
    if has_selection || multi_cursor {
        return true;
    }
    if up { cursor > 0 } else { cursor < text_len }
}

/// The history-scrolling keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum HistoryKey {
    PageUp,
    PageDown,
    Top,
    Bottom,
}

impl QuillApp {
    /// Shortcuts are off while a dialog, viewer, active menu bar, or the lock screen
    /// owns the window, and before the account is signed in.
    pub(super) fn shortcut_blocked(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.pane_mode() != PaneMode::Ready
            // The SIM card page covers the chats.
            || self.sim_restricted()
            || self.account.passcode.is_locked()
            || self.main_menu_bar_active(cx)
            || self.viewer.state.is_open()
            // The story viewer is the main window's: a chat window's
            // keys are its own.
            || (self.windows.scope.is_none() && self.stories.viewer.is_open())
            || window.has_active_dialog(cx)
    }

    fn composer_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.composer.read(cx).focus_handle(cx).is_focused(window)
    }

    fn any_input_has_focus(window: &Window) -> bool {
        window
            .context_stack()
            .iter()
            .any(|ctx| ctx.contains("Input"))
    }

    /// Whether the focused element sits under one of these key contexts.
    pub(super) fn focus_is_within(window: &Window, names: &[&str]) -> bool {
        window
            .context_stack()
            .iter()
            .any(|ctx| names.iter().any(|name| ctx.contains(name)))
    }

    fn composer_text_is_empty(&self, cx: &App) -> bool {
        self.composer.read(cx).value().is_empty()
    }

    /// The listed chats, top to bottom.
    fn listed_chat_ids(&self) -> Vec<ChatId> {
        self.chat_list
            .items
            .iter()
            .filter_map(|item| match item {
                ChatListItem::Chat { id, .. } => Some(*id),
                _ => None,
            })
            .collect()
    }

    /// Cmd/Ctrl+Up (`forward == false`) and Down: reply to the previous /
    /// next message and scroll to it. On macOS Cmd+Up / Down move the caret
    /// to the start / end of a draft, so tdesktop only replies there with
    /// an empty field.
    pub(super) fn reply_by_key(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) || self.chat_ui.is_editing() {
            return false;
        }
        if cfg!(target_os = "macos")
            && self.composer_has_focus(window, cx)
            && !self.composer_text_is_empty(cx)
        {
            return false;
        }
        let Some(session) = self.session() else {
            return false;
        };
        let Some(chat_id) = session.open_chat_id() else {
            return false;
        };
        // tdesktop skips forums; a topic or comment thread is the same
        // kind of sub-view here.
        if session.open_forum_topic().is_some() || self.thread_active() {
            return false;
        }
        if !self.open_chat_takes_messages() {
            return false;
        }
        if self
            .chat_ui
            .reply()
            .is_some_and(|reply| reply.chat_id != chat_id)
        {
            return false;
        }
        let Some(history) = session.histories.get(&chat_id.0) else {
            return false;
        };
        let ids: Vec<i64> = history
            .messages
            .values()
            .filter(|m| {
                m.id.0 > 0
                    && !m.pending()
                    && !m.failed()
                    && !super::service_row::is_service_row(&m.content)
            })
            .map(|m| m.id.0)
            .collect();
        let current = self.chat_ui.reply().map(|reply| reply.message_id.0);
        match reply_nav(&ids, current, forward, !session.history_has_newer(chat_id)) {
            ReplyNav::Reply(id) => {
                self.jump_to_replied_message(MessageId(id), cx);
                self.begin_reply_from_message(chat_id, MessageId(id), window, cx);
                true
            }
            ReplyNav::Clear => {
                self.clear_reply(cx);
                true
            }
            ReplyNav::Ignore => false,
        }
    }

    /// Cmd/Ctrl+O: the attach picker (`chooseAttach`).
    pub(super) fn attach_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.shortcut_blocked(window, cx) || self.chat_ui.is_editing() {
            return false;
        }
        if !self.open_chat_takes_messages() {
            return false;
        }
        self.pick_attachments(false, cx);
        true
    }

    /// PageUp / PageDown / Home / End. Focused text inputs keep Home / End
    /// unconditionally, and other focused inputs never scroll the chat history
    /// on PageUp / PageDown. Inside the composer, PageUp / PageDown move within
    /// the draft first and bubble to history only once the draft is empty or a
    /// single collapsed caret already rests at the edge (matching Telegram
    /// Desktop's `InputField::keyPressEvent` + `_customUpDown`).
    pub(super) fn scroll_history_by_key(
        &mut self,
        key: HistoryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx)
            || self.session().and_then(|s| s.open_chat_id()).is_none()
        {
            return false;
        }
        if matches!(key, HistoryKey::Top | HistoryKey::Bottom)
            && Self::focus_is_within(
                window,
                &[
                    FOLDER_TABS_CONTEXT,
                    FOLDER_RAIL_CONTEXT,
                    STORY_TRAY_CONTEXT,
                    SEARCH_TABS_CONTEXT,
                ],
            )
        {
            return false;
        }
        if Self::any_input_has_focus(window) {
            match key {
                HistoryKey::Top | HistoryKey::Bottom => return false,
                HistoryKey::PageUp | HistoryKey::PageDown => {
                    if !self.composer_has_focus(window, cx) {
                        return false;
                    }
                    let composer = self.composer.read(cx);
                    let consumes = composer_consumes_page_key(
                        key == HistoryKey::PageUp,
                        composer.value().len(),
                        composer.cursor(),
                        !composer.selected_range().is_empty(),
                        composer.selections().len() > 1,
                    );
                    if consumes {
                        return false;
                    }
                }
            }
        }
        self.end_landing();
        self.cancel_unread_seek();
        // A screen reader on the focused history: the keys move its focus.
        let page = self
            .history
            .scroll_view_probe
            .get()
            .map_or(1, |(first, last)| last.saturating_sub(first));
        let a11y_key = match key {
            HistoryKey::PageUp => A11yKey::PageUp(page),
            HistoryKey::PageDown => A11yKey::PageDown(page),
            HistoryKey::Top => A11yKey::Home,
            HistoryKey::Bottom => A11yKey::End,
        };
        if let Some(handled) = self.history_a11y_key(a11y_key, false, window, cx) {
            return handled;
        }
        match key {
            HistoryKey::Top => {
                self.history
                    .scroller
                    .update(cx, |state, cx| state.scroll_to_item(0, cx));
                self.maybe_auto_load_older(cx);
            }
            HistoryKey::Bottom => self.jump_to_latest_messages(cx),
            HistoryKey::PageUp | HistoryKey::PageDown => {
                let Some((first, last)) = self.history.scroll_view_probe.get() else {
                    return false;
                };
                let count = self.history.scroller.read(cx).item_count();
                if key == HistoryKey::PageDown {
                    // A page past a channel's end adds its next ad first.
                    let page = self
                        .history
                        .viewport
                        .get()
                        .map_or(px(0.), |v| v.readable.size.height);
                    self.sponsored_bottom_request(page, cx);
                }
                let target = if key == HistoryKey::PageUp {
                    page_up_target(first, last)
                } else {
                    page_down_target(first, last, count)
                };
                match target {
                    PageTarget::Row(row) => self.scroll_row_to_view_top(row, cx),
                    PageTarget::End => self
                        .history
                        .scroller
                        .update(cx, |state, cx| state.scroll_to_end(cx)),
                }
                if key == HistoryKey::PageUp && first == 0 {
                    self.maybe_auto_load_older(cx);
                }
            }
        }
        cx.notify();
        true
    }

    /// Delete / Backspace with messages selected: the delete box
    /// (`confirmDeleteSelected`). A focused composer with text keeps its
    /// own Backspace.
    pub(super) fn delete_selection_by_key(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        let Some(chat_id) = self.session().and_then(|s| s.open_chat_id()) else {
            return false;
        };
        if !self.selecting_in(chat_id) {
            return false;
        }
        if Self::any_input_has_focus(window) && !self.composer_has_focus(window, cx) {
            return false;
        }
        if self.composer_has_focus(window, cx) && !self.composer_text_is_empty(cx) {
            return false;
        }
        self.confirm_delete_selection(window, cx);
        true
    }

    /// Ctrl+Space (or Cmd/Ctrl+Shift+A): toggle the focused message in the
    /// selection, which starts selection mode
    /// (`HistoryInner::keyPressEvent`). With no focused message it acts on
    /// the newest loaded one.
    pub(super) fn toggle_focused_selection_by_key(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        let Some(chat_id) = self.session().and_then(|s| s.open_chat_id()) else {
            return false;
        };
        let ids = self.loaded_selectable_ids(chat_id);
        let focus = self
            .chat_ui
            .focus
            .row()
            .filter(|id| ids.contains(id))
            .or(ids.last().copied());
        let Some(focus) = focus else {
            return false;
        };
        self.chat_ui.focus.set_focus(A11yFocus::Row(focus));
        // An album's row toggles the album as one (`changeSelectionAsGroup`).
        self.toggle_select_group(chat_id, self.album_of(chat_id, focus), cx);
        self.set_selection_anchor(focus);
        if self.selecting_in(chat_id) {
            // The keyboard stays on the rows: Space keeps toggling, Up and
            // Down move the focus (tdesktop focuses `HistoryInner`).
            window.focus(&self.message_ui.history_focus, cx);
        }
        true
    }

    /// Keys while the history rows have focus (a row press, a drag or
    /// Ctrl+Space put it there; `HistoryInner::keyPressEvent`): Space
    /// toggles the focused message while selecting, Enter/Space on a focused
    /// day separator opens the jump-to-date calendar, and typing goes to
    /// the composer (`tryProcessKeyInput`), so a selection never swallows
    /// what the user types.
    pub(in crate::ui) fn history_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.message_ui.history_focus.is_focused(window) {
            return;
        }
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt || modifiers.function {
            return;
        }
        let selecting = self
            .session()
            .and_then(|s| s.open_chat_id())
            .is_some_and(|chat| self.selecting_in(chat));
        if (keystroke.key == "enter" || keystroke.key == "space")
            && !modifiers.shift
            && !selecting
            && self.chat_ui.focus.day().is_some()
        {
            self.open_jump_date_ui(cx);
            cx.stop_propagation();
            return;
        }
        if keystroke.key == "space" && !modifiers.shift {
            // Space toggles the selection when there is one, else plays the
            // focused media (`playPauseFocusedMedia`).
            let handled = if selecting {
                self.toggle_focused_selection_by_key(window, cx)
            } else {
                self.history_a11y_play_pause(window, cx)
            };
            if handled {
                cx.stop_propagation();
            }
            return;
        }
        if let Some(text) = keystroke.key_char.clone()
            && !text.is_empty()
            && !text.chars().any(char::is_control)
        {
            self.composer.update(cx, |input, cx| {
                input.focus(window, cx);
                input.insert(text, window, cx);
            });
            cx.stop_propagation();
        }
    }

    /// Bring the focused row on screen, only when it is off screen
    /// (`keyPressEvent` scrolls to `accessibilityChildRect` just then).
    fn scroll_selection_focus_into_view(&mut self, focus: MessageId, cx: &mut Context<Self>) {
        let Some(index) = self.history.rows.iter().position(|row| row.contains(focus)) else {
            return;
        };
        let on_screen = self
            .history
            .scroll_view_probe
            .get()
            .is_some_and(|(first, last)| first < index && index < last);
        if !on_screen {
            self.scroll_row_to_view_top(index, cx);
        }
    }

    /// Up / Down while selecting move the focused row; with Shift they
    /// grow or shrink the range from the row the move started on. A
    /// composer with text keeps its arrow keys.
    pub(super) fn move_selection_focus_by_key(
        &mut self,
        older: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        let key = if older { A11yKey::Up } else { A11yKey::Down };
        if let Some(handled) = self.history_a11y_key(key, extend, window, cx) {
            return handled;
        }
        self.step_selection_focus(older, extend, window, cx)
    }

    /// The selection-mode move behind Up / Down (and the screen reader's
    /// Shift+Up / Down, `history_a11y`).
    pub(super) fn step_selection_focus(
        &mut self,
        older: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The vertical folder rail moves with Up and Down itself.
        if Self::focus_is_within(window, &[FOLDER_RAIL_CONTEXT]) {
            return false;
        }
        let Some(chat_id) = self.session().and_then(|s| s.open_chat_id()) else {
            return false;
        };
        if !self.selecting_in(chat_id) {
            return false;
        }
        if self.composer_has_focus(window, cx) && !self.composer_text_is_empty(cx) {
            return false;
        }
        let ids = self.loaded_selectable_ids(chat_id);
        let old = self.chat_ui.focus.row().filter(|id| ids.contains(id));
        let Some(new) = quill::selection_pin::step_focus(&ids, old, older) else {
            return false;
        };
        if extend {
            let anchor = self
                .selection_anchor()
                .filter(|id| ids.contains(id))
                .or(old)
                .unwrap_or(new);
            let (select, deselect) =
                quill::selection_pin::range_delta(&ids, anchor, old.unwrap_or(anchor), new);
            let mut keep = vec![anchor];
            keep.extend(select);
            self.add_to_selection(chat_id, keep);
            let topic = self.open_topic_id(chat_id);
            if let Some(draft) = self.share.forward.selection_mut() {
                let leaving: Vec<_> = deselect
                    .into_iter()
                    .filter(|id| draft.contains(*id))
                    .collect();
                for id in leaving {
                    draft.toggle(chat_id, topic, id, false);
                }
            }
            self.set_selection_anchor(anchor);
        } else {
            self.set_selection_anchor(new);
        }
        self.chat_ui.focus.set_focus(A11yFocus::Row(new));
        self.scroll_selection_focus_into_view(new, cx);
        self.notify_conversation(cx);
        true
    }

    /// Cmd/Ctrl+1..8: the Nth pinned chat of the list on screen.
    pub(super) fn open_pinned_by_key(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        let Some(session) = self.session() else {
            return false;
        };
        let pinned =
            session.pinned_chat_ids(self.chat_list.view.filter() == ChatListFilter::Archived);
        let chats = visible_pinned(&self.listed_chat_ids(), &pinned);
        let Some(&chat_id) = chats.get(index) else {
            return false;
        };
        self.select_listed_chat(chat_id, window, cx);
        true
    }

    /// Cmd/Ctrl+0.
    pub(super) fn open_saved_by_key(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        self.open_saved_messages(window, cx);
        true
    }

    /// Cmd/Ctrl+9, only with something archived (tdesktop checks the
    /// folder is not empty).
    pub(super) fn open_archive_by_key(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        if !self
            .session()
            .is_some_and(|session| session.chats.values().any(|chat| chat.in_archive()))
        {
            return false;
        }
        self.open_archive_folder(cx);
        true
    }

    /// Cmd/Ctrl+J.
    pub(super) fn open_contacts_by_key(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        self.open_contacts_tab(cx);
        true
    }

    /// Cmd/Ctrl+Alt+Home / End: the first / last listed chat.
    pub(super) fn open_edge_chat_by_key(
        &mut self,
        last: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        let ids = self.listed_chat_ids();
        let Some(&id) = (if last { ids.last() } else { ids.first() }) else {
            return false;
        };
        self.select_listed_chat(id, window, cx);
        true
    }

    /// Ctrl+Shift+Up / Down: the previous / next folder tab.
    pub(super) fn step_folder_by_key(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        let Some(session) = self.session() else {
            return false;
        };
        let tabs: Vec<Option<i32>> = session
            .chat_list
            .folder_order()
            .tabs()
            .into_iter()
            .map(quill::folder_order::FolderTab::folder_id)
            .collect();
        let Some(target) = near_folder(&tabs, self.chat_list.view.folder(), forward) else {
            return false;
        };
        self.open_folder_tab(target, cx);
        true
    }

    /// Cmd/Ctrl+R: mark the open chat as read (only when it has unread
    /// messages or the manual mark, as `IsUnreadThread`).
    pub(super) fn mark_read_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        let Some(chat_id) = self.session().and_then(|s| s.open_chat_id()) else {
            return false;
        };
        let unread = self
            .session()
            .and_then(|s| s.chats.get(&chat_id.0))
            .is_some_and(|chat| chat.unread_count > 0 || chat.is_marked_as_unread);
        if unread {
            self.toggle_chat_marked_as_unread(chat_id, cx);
        }
        true
    }

    /// Cmd/Ctrl+\: the open chat's context menu, at the top right where
    /// tdesktop's top bar menu opens.
    pub(super) fn chat_menu_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        let Some(chat_id) = self.session().and_then(|s| s.open_chat_id()) else {
            return false;
        };
        let size = window.viewport_size();
        // The menu replaces a peek that was open: one thing floats.
        self.message_ui.menu.open_row(ChatMenuState::at(
            chat_id,
            point(size.width - px(220.), px(64.)),
        ));
        cx.notify();
        true
    }

    /// Cmd/Ctrl+]: the peek preview of the open chat.
    pub(super) fn chat_preview_by_key(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shortcut_blocked(window, cx) {
            return false;
        }
        let Some(chat_id) = self.session().and_then(|s| s.open_chat_id()) else {
            return false;
        };
        let size = window.viewport_size();
        self.open_chat_preview(chat_id, point(size.width * 0.5, px(96.)), cx);
        true
    }
}

#[cfg(test)]
mod tests {
    // Explicit imports, not `use super::*`: see keybindings.rs.
    use super::{
        PageTarget, ReplyNav, composer_consumes_page_key, near_folder, page_down_target,
        page_up_target, reply_nav, visible_pinned,
    };
    use quill::ids::ChatId;

    #[test]
    fn up_without_a_reply_starts_at_the_newest_message() {
        assert_eq!(reply_nav(&[1, 2, 3], None, false, true), ReplyNav::Reply(3));
        // A window that stops short of the live edge has no "newest".
        assert_eq!(reply_nav(&[1, 2, 3], None, false, false), ReplyNav::Ignore);
        assert_eq!(reply_nav(&[], None, false, true), ReplyNav::Ignore);
    }

    #[test]
    fn down_without_a_reply_does_nothing() {
        assert_eq!(reply_nav(&[1, 2, 3], None, true, true), ReplyNav::Ignore);
    }

    #[test]
    fn up_and_down_walk_the_replied_message() {
        assert_eq!(
            reply_nav(&[1, 2, 3], Some(3), false, true),
            ReplyNav::Reply(2)
        );
        assert_eq!(
            reply_nav(&[1, 2, 3], Some(1), true, true),
            ReplyNav::Reply(2)
        );
        // Before the oldest loaded message there is nothing to reply to.
        assert_eq!(
            reply_nav(&[1, 2, 3], Some(1), false, true),
            ReplyNav::Ignore
        );
        // Past the newest, Down cancels the reply.
        assert_eq!(reply_nav(&[1, 2, 3], Some(3), true, true), ReplyNav::Clear);
        // A reply target that left the window is left alone.
        assert_eq!(reply_nav(&[1, 2, 3], Some(9), true, true), ReplyNav::Ignore);
    }

    #[test]
    fn pages_move_by_the_rows_on_screen() {
        assert_eq!(page_up_target(10, 15), PageTarget::Row(5));
        assert_eq!(page_up_target(3, 8), PageTarget::Row(0));
        assert_eq!(page_up_target(4, 4), PageTarget::Row(3));
        assert_eq!(page_down_target(10, 15, 40), PageTarget::Row(15));
        assert_eq!(page_down_target(10, 10, 40), PageTarget::Row(11));
        assert_eq!(page_down_target(30, 39, 40), PageTarget::End);
    }

    #[test]
    fn folders_do_not_wrap() {
        let tabs = [None, Some(2), Some(7)];
        assert_eq!(near_folder(&tabs, None, true), Some(Some(2)));
        assert_eq!(near_folder(&tabs, Some(7), false), Some(Some(2)));
        assert_eq!(near_folder(&tabs, Some(2), false), Some(None));
        assert_eq!(near_folder(&tabs, None, false), None);
        assert_eq!(near_folder(&tabs, Some(7), true), None);
        assert_eq!(near_folder(&tabs, Some(99), true), None);
    }

    #[test]
    fn pinned_chats_keep_the_order_on_screen() {
        let visible = [ChatId(5), ChatId(9), ChatId(1), ChatId(7)];
        assert_eq!(
            visible_pinned(&visible, &[1, 5, 77]),
            vec![ChatId(5), ChatId(1)]
        );
        assert!(visible_pinned(&visible, &[]).is_empty());
    }

    #[test]
    fn composer_page_keys_consume_until_collapsed_caret_reaches_edge() {
        // Empty draft bubbles immediately.
        assert!(!composer_consumes_page_key(true, 0, 0, false, false));
        assert!(!composer_consumes_page_key(false, 0, 0, false, false));

        // Single-line draft with caret mid-text consumes both directions.
        assert!(composer_consumes_page_key(true, 10, 4, false, false));
        assert!(composer_consumes_page_key(false, 10, 4, false, false));

        // At top edge (0): PageUp bubbles, PageDown stays to move to end.
        assert!(!composer_consumes_page_key(true, 10, 0, false, false));
        assert!(composer_consumes_page_key(false, 10, 0, false, false));

        // At bottom edge (len): PageUp stays to move to 0, PageDown bubbles.
        assert!(composer_consumes_page_key(true, 10, 10, false, false));
        assert!(!composer_consumes_page_key(false, 10, 10, false, false));

        // Active selection or multi-cursor at an edge still stays in editor.
        assert!(composer_consumes_page_key(true, 10, 0, true, false));
        assert!(composer_consumes_page_key(false, 10, 10, true, false));
        assert!(composer_consumes_page_key(true, 10, 0, false, true));
        assert!(composer_consumes_page_key(false, 10, 10, false, true));
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "editor_navigation_keys_tests.rs"]
mod editor_navigation_keys_tests;
