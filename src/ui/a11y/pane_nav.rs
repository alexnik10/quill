//! Top-level shell landmark labels and `F6` / `Shift+F6` pane cycling.
//!
//! Cycling visits only visible, currently drawn panes in reading order and
//! refuses to steal focus whenever any modal dialog, popover, context menu,
//! call card, picker, viewer, Settings page, passcode lock, or full-screen
//! cover owns the active window.
#![deny(clippy::indexing_slicing)]

use super::super::app::{PaneMode, QuillApp};
use super::super::chat_list_state::SidebarTab;
use super::super::custom_emoji_card::CustomEmojiCard;
use super::super::esc_stack::{CALL_WINDOW_LAYERS, ESC_LAYERS, WINDOW_LAYERS};
use super::super::first_run_state::FirstRun;
use super::super::main_menu_grid::MenuStage;
use super::super::shell_layout::ForumPane;
use super::super::sidebar_reveal::Peek;
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};
use quill::state::InfoPanelTarget;
use quill::telegram::ChatKind;

/// Top-level keyboard-navigable panes in reading order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum PaneKind {
    Folders,
    Search,
    ChatList,
    Forum,
    History,
    Composer,
    Panels,
}

/// Direction of a pane-cycling step (`F6` = `Next`, `Shift+F6` = `Prev`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum PaneStep {
    Next,
    Prev,
}

/// Pure step over currently visible panes in reading order.
pub(in crate::ui) fn next_pane(
    visible: &[PaneKind],
    current: Option<PaneKind>,
    step: PaneStep,
) -> Option<PaneKind> {
    let len = visible.len();
    if len == 0 {
        return None;
    }
    match (
        current.and_then(|cur| visible.iter().position(|pane| *pane == cur)),
        step,
    ) {
        (Some(ix), PaneStep::Next) => visible.get((ix + 1) % len).copied(),
        (Some(ix), PaneStep::Prev) => visible.get((ix + len - 1) % len).copied(),
        (None, PaneStep::Next) => visible.first().copied(),
        (None, PaneStep::Prev) => visible.last().copied(),
    }
}

/// Whether the sidebar column (folders, search, chat list) is currently open
/// and eligible for `F6` / `Shift+F6` pane cycling.
pub(in crate::ui) fn sidebar_pane_open(
    has_list: bool,
    one_column: bool,
    drawer: bool,
    hidden: bool,
    peeking: bool,
    has_open_chat: bool,
) -> bool {
    has_list
        && if one_column {
            true
        } else if drawer {
            peeking || !has_open_chat
        } else {
            !hidden || peeking
        }
}

/// Non-modal shell states present in `esc_stack::ESC_LAYERS` that MUST NOT
/// prevent `F6` / `Shift+F6` from cycling between top-level panes.
const NON_MODAL_SHELL_LAYERS: &[&str] = &[
    "sidebar-peek",
    "shared-media",
    "chat-search-list",
    "chat-search",
    "search",
    "selection-mode",
    "pending-reply",
    "pending-edit",
    "pending-forward",
    "forward-result",
    "downloads-panel",
    "info-panel",
    "recording",
    "record-discard-confirm",
];

impl QuillApp {
    /// Localized accessible label for the conversation `Role::Main` landmark
    /// (shared by the main window's `conversation-slot` and pop-out chat
    /// windows' `chat-window-history`).
    pub(in crate::ui) fn conversation_landmark_label(&self) -> SharedString {
        let title = self
            .open_chat_id()
            .and_then(|id| self.session().and_then(|s| s.chats.get(&id.0)))
            .map(|chat| chat.title.trim())
            .filter(|title| !title.is_empty());
        match title {
            Some(chat) => tr_with(keys::Q_SR_CONVERSATION_NAMED, &[("chat", chat)]).into(),
            None => tr(keys::Q_SR_CONVERSATION).into(),
        }
    }

    /// Localized accessible label for the `Role::Complementary` side-panels
    /// landmark (`side-panels`), combining every open/drawn panel title.
    pub(in crate::ui) fn side_panels_landmark_label(&self) -> SharedString {
        let panels = self.drawn_panels();
        let mut parts: Vec<String> = Vec::with_capacity(3);
        if let Some(target) = panels.info {
            let label = match self.info_panel_target_name(target) {
                Some(chat) => tr_with(keys::Q_SR_CHAT_INFO_NAMED, &[("chat", chat.as_str())]),
                None => tr(keys::Q_SR_CHAT_INFO).to_string(),
            };
            parts.push(label);
        }
        if panels.downloads {
            parts.push(tr(keys::DOWNLOADS_SECTION).to_string());
        }
        if panels.shared_media {
            parts.push(tr(keys::PROFILE_SHARED_MEDIA).to_string());
        }
        if parts.is_empty() {
            tr(keys::Q_SR_CHAT_INFO).into()
        } else {
            parts.join(", ").into()
        }
    }

    fn info_panel_target_name(&self, target: InfoPanelTarget) -> Option<String> {
        let session = self.session()?;
        let name = match target {
            InfoPanelTarget::User(user_id) => {
                session.users.get(&user_id).map(|user| user.display_name())
            }
            InfoPanelTarget::SavedMessages => Some(tr(keys::SAVED_MESSAGES).to_string()),
            InfoPanelTarget::Supergroup(sg_id) => session
                .chats
                .values()
                .find(|chat| {
                    matches!(
                        chat.kind,
                        ChatKind::Supergroup {
                            supergroup_id,
                            ..
                        } if supergroup_id == sg_id
                    )
                })
                .map(|chat| chat.title.clone()),
            InfoPanelTarget::BasicGroup(bg_id) => session
                .chats
                .values()
                .find(|chat| {
                    matches!(
                        chat.kind,
                        ChatKind::BasicGroup { basic_group_id } if basic_group_id == bg_id
                    )
                })
                .map(|chat| chat.title.clone()),
            InfoPanelTarget::Statistics(chat_id) => {
                session.chats.get(&chat_id).map(|chat| chat.title.clone())
            }
            InfoPanelTarget::Community(community_id) => session
                .chats
                .get(&community_id)
                .map(|chat| chat.title.clone()),
            InfoPanelTarget::Earn(panel) => Some(panel.title().to_string()),
        };
        name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    /// Whether the 1:1 call rating or failure card is currently drawn in the
    /// active window scope (matches `call_ui.rs`).
    fn call_card_active_here(&self) -> bool {
        if self.call_card_window() != self.windows.scope {
            return false;
        }
        let Some(session) = self.session() else {
            return false;
        };
        let rating = session
            .calls
            .summary
            .as_ref()
            .is_some_and(|summary| summary.rating.is_open())
            && session.calls.active_call.is_none();
        let failed = session.calls.error.is_some() && session.calls.active_call.is_none();
        rating || failed
    }

    /// True whenever a modal dialog, popover, context menu, call card, picker,
    /// full-screen cover, or non-shell page owns the active window so `F6` /
    /// `Shift+F6` must not steal focus into background panes.
    pub(in crate::ui) fn has_modal_pane_blocker(&self, window: &mut Window, cx: &mut App) -> bool {
        if self.account.passcode.is_locked()
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
            || window
                .context_stack()
                .iter()
                .any(|ctx| ctx.contains("PopoverContent") || ctx.contains("PopupMenu"))
            || self.context_menu_open()
            || self.shows_disk_screen()
            || self.viewer.state.is_open()
            || self.viewer.photo_editor.is_some()
            || self.pickers.media_panel.is_open()
            || self.sticker_panel_open()
            || !matches!(self.message_ui.custom_emoji, CustomEmojiCard::Hidden)
            || self.chat_ui.link_popup.is_some()
            || self.call_card_active_here()
        {
            return true;
        }

        let in_window = self.windows.scope.is_some();
        if !in_window
            && (self.pane_mode() != PaneMode::Ready
                || self.settings.open()
                || !matches!(self.first_run, FirstRun::Done)
                || matches!(self.main_menu.stage, MenuStage::Open { .. })
                || self.menu_bar.read(cx).is_active())
        {
            return true;
        }

        ESC_LAYERS.iter().any(|layer| {
            let applies_here = if in_window {
                WINDOW_LAYERS.contains(&layer.name)
            } else {
                !CALL_WINDOW_LAYERS.contains(&layer.name)
            };
            applies_here && !NON_MODAL_SHELL_LAYERS.contains(&layer.name) && (layer.is_open)(self)
        })
    }

    /// Move keyboard focus to the next or previous visible top-level pane
    /// (`F6` / `Shift+F6`). Returns `false` when blocked by a modal/overlay or
    /// when no target pane is currently drawn.
    pub(in crate::ui) fn cycle_pane(
        &mut self,
        step: PaneStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.has_modal_pane_blocker(window, cx) {
            return false;
        }
        let search_handle = self.search_ui.input.read(cx).focus_handle(cx);
        let composer_handle = self.composer.read(cx).focus_handle(cx);
        let drawn =
            |handle: &FocusHandle| crate::ui::keyboard_home::reaches_actions(handle, window, cx);

        let mut visible: Vec<PaneKind> = Vec::with_capacity(7);
        if self.windows.scope.is_none() {
            let layout = self.shell_layout();
            let sidebar_open = sidebar_pane_open(
                layout.list.is_some(),
                layout.one_column,
                layout.drawer(),
                self.frame.sidebar.hidden(),
                self.frame.sidebar.pointer() != Peek::Off,
                self.open_chat_id().is_some(),
            );
            if sidebar_open
                && (self.folder_rail_active()
                    || (self.chat_list.tab == SidebarTab::Chats && !self.search_is_open()))
                && drawn(&self.frame.focus_folders)
            {
                visible.push(PaneKind::Folders);
            }
            if sidebar_open && self.chat_list.tab == SidebarTab::Chats && drawn(&search_handle) {
                visible.push(PaneKind::Search);
            }
            if sidebar_open && drawn(&self.focus_sidebar) {
                visible.push(PaneKind::ChatList);
            }
            if layout.forum != ForumPane::Hidden && drawn(&self.frame.focus_forum) {
                visible.push(PaneKind::Forum);
            }
            if layout.chat && self.open_chat_id().is_some() && drawn(&self.message_ui.history_focus)
            {
                visible.push(PaneKind::History);
            }
            if layout.chat && self.open_chat_id().is_some() && drawn(&composer_handle) {
                visible.push(PaneKind::Composer);
            }
            if !self.open_panels().is_empty() && drawn(&self.frame.focus_panels) {
                visible.push(PaneKind::Panels);
            }
        } else {
            if drawn(&self.frame.focus_forum) {
                visible.push(PaneKind::Forum);
            }
            if drawn(&self.message_ui.history_focus) {
                visible.push(PaneKind::History);
            }
            if drawn(&composer_handle) {
                visible.push(PaneKind::Composer);
            }
        }

        // Innermost-first priority so nested sidebar landmarks (Folders, Search)
        // resolve ahead of the enclosing ChatList focus handle.
        let current = if self.frame.focus_folders.contains_focused(window, cx) {
            Some(PaneKind::Folders)
        } else if search_handle.contains_focused(window, cx) {
            Some(PaneKind::Search)
        } else if self.focus_sidebar.contains_focused(window, cx) {
            Some(PaneKind::ChatList)
        } else if self.frame.focus_forum.contains_focused(window, cx) {
            Some(PaneKind::Forum)
        } else if self.message_ui.history_focus.contains_focused(window, cx) {
            Some(PaneKind::History)
        } else if composer_handle.contains_focused(window, cx) {
            Some(PaneKind::Composer)
        } else if self.frame.focus_panels.contains_focused(window, cx) {
            Some(PaneKind::Panels)
        } else {
            None
        };

        let Some(target) = next_pane(&visible, current, step) else {
            return false;
        };

        match target {
            PaneKind::Folders => window.focus(&self.frame.focus_folders, cx),
            PaneKind::Search => self
                .search_ui
                .input
                .update(cx, |input, cx| input.focus(window, cx)),
            PaneKind::ChatList => window.focus(&self.focus_sidebar, cx),
            PaneKind::Forum => window.focus(&self.frame.focus_forum, cx),
            PaneKind::History => window.focus(&self.message_ui.history_focus, cx),
            PaneKind::Composer => self
                .composer
                .update(cx, |input, cx| input.focus(window, cx)),
            PaneKind::Panels => window.focus(&self.frame.focus_panels, cx),
        }
        true
    }
}

#[cfg(test)]
mod unit_tests {
    use super::{PaneKind, PaneStep, next_pane, sidebar_pane_open};

    #[test]
    fn next_pane_cycles_forward_backward_wraps_and_handles_edge_cases() {
        let panes = [
            PaneKind::Folders,
            PaneKind::Search,
            PaneKind::ChatList,
            PaneKind::History,
            PaneKind::Composer,
        ];

        // Forward cycling & wrap-around.
        assert_eq!(
            next_pane(&panes, Some(PaneKind::Folders), PaneStep::Next),
            Some(PaneKind::Search)
        );
        assert_eq!(
            next_pane(&panes, Some(PaneKind::Composer), PaneStep::Next),
            Some(PaneKind::Folders)
        );

        // Backward cycling & wrap-around.
        assert_eq!(
            next_pane(&panes, Some(PaneKind::Search), PaneStep::Prev),
            Some(PaneKind::Folders)
        );
        assert_eq!(
            next_pane(&panes, Some(PaneKind::Folders), PaneStep::Prev),
            Some(PaneKind::Composer)
        );

        // No current focus: Next lands on first, Prev lands on last.
        assert_eq!(
            next_pane(&panes, None, PaneStep::Next),
            Some(PaneKind::Folders)
        );
        assert_eq!(
            next_pane(&panes, None, PaneStep::Prev),
            Some(PaneKind::Composer)
        );

        // Current pane absent from visible slice (hidden pane) falls back to edges.
        assert_eq!(
            next_pane(&panes, Some(PaneKind::Panels), PaneStep::Next),
            Some(PaneKind::Folders)
        );
        assert_eq!(
            next_pane(&panes, Some(PaneKind::Forum), PaneStep::Prev),
            Some(PaneKind::Composer)
        );

        // Single-pane and empty slices.
        assert_eq!(
            next_pane(
                &[PaneKind::Composer],
                Some(PaneKind::Composer),
                PaneStep::Next
            ),
            Some(PaneKind::Composer)
        );
        assert_eq!(
            next_pane(
                &[PaneKind::Composer],
                Some(PaneKind::Composer),
                PaneStep::Prev
            ),
            Some(PaneKind::Composer)
        );
        assert_eq!(next_pane(&[], None, PaneStep::Next), None);
        assert_eq!(
            next_pane(&[], Some(PaneKind::History), PaneStep::Prev),
            None
        );
    }

    #[test]
    fn sidebar_pane_open_matches_one_column_drawer_and_beside_layouts() {
        // Without a list column, sidebar is never open.
        assert!(!sidebar_pane_open(false, true, false, false, true, false));
        assert!(!sidebar_pane_open(false, false, true, false, true, false));
        assert!(!sidebar_pane_open(false, false, false, false, true, false));

        // One-column ignores hidden (full-screen chat list stays navigable).
        assert!(sidebar_pane_open(true, true, false, true, false, false));
        assert!(sidebar_pane_open(true, true, false, false, false, false));

        // Drawer mode: sliding-out drawer (!hidden, !peeking, open chat) is NOT open;
        // peeking or no open chat IS open.
        assert!(!sidebar_pane_open(true, false, true, false, false, true));
        assert!(!sidebar_pane_open(true, false, true, true, false, true));
        assert!(sidebar_pane_open(true, false, true, false, true, true));
        assert!(sidebar_pane_open(true, false, true, true, true, true));
        assert!(sidebar_pane_open(true, false, true, true, false, false));

        // Beside mode: open unless hidden without peek; hidden + peeking IS open.
        assert!(sidebar_pane_open(true, false, false, false, false, true));
        assert!(!sidebar_pane_open(true, false, false, true, false, true));
        assert!(sidebar_pane_open(true, false, false, true, true, true));
    }
}
