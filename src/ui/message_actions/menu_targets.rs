//! A context menu points at a message or a chat by id and draws nothing
//! once that target is gone from the session. The open value must go with
//! it, or the menu is invisible yet open: the arrow keys are swallowed, the
//! sidebar stays peeked and only Escape clears it.

use super::*;

impl QuillApp {
    /// Frame upkeep, every window: a menu whose message or chat the session
    /// no longer holds is closed. The message menu is each window's own
    /// (the slot in place); the chat-row and top-person menus are the main
    /// window's.
    pub(in crate::ui) fn close_menus_of_gone_targets(&mut self) {
        let Some(session) = self.session() else {
            return;
        };
        let message_gone = self.message_ui.menu.at().is_some_and(|menu| {
            session
                .pinned_message(menu.chat_id, menu.message_id)
                .is_none()
        });
        let chat_menu_gone = !self.windows.in_window()
            && self.message_ui.menu.row().is_some_and(|menu| {
                !session.chats.contains_key(&menu.chat_id.0)
                    && !(menu.kind == crate::ui::menu_states::ChatMenuKind::RecentSearch
                        && session.is_saved_messages(menu.chat_id))
            });
        let pinned_view_gone = self.chat_ui.pinned_view.as_ref().is_some_and(|view| {
            let loading = session
                .pinned_fetch(view.chat_id)
                .is_some_and(|fetch| fetch.is_loading());
            Some(view.chat_id) != session.open_chat_id()
                || (!loading && session.pinned_list(view.chat_id).is_empty())
        });
        if pinned_view_gone {
            self.leave_pinned_view();
        }
        if message_gone {
            self.close_message_menu();
        }
        if chat_menu_gone {
            self.message_ui.menu.close_menu();
        }
    }
}
