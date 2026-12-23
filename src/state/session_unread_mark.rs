//! A chat marked as unread while it is on screen is left, so that the mark
//! stays. TDLib clears it on the next `viewMessages` of the chat, and
//! Telegram Desktop closes such a chat (`HistoryWidget::unreadCountUpdated`
//! → `closeCurrent`), whether it was marked here or on another device.
//! Opening a marked chat is different: that removes the mark
//! (`ConnectDriver::clear_unread_mark_on_open`).
use super::*;

impl Session {
    /// `chat.is_marked_as_unread` changed, by an update or by our own toggle.
    /// Every view showing the chat's own history owes leaving it.
    pub fn set_chat_marked_as_unread(&mut self, chat_id: ChatId, marked: bool) {
        let Some(chat) = self.chats.get_mut(&chat_id.0) else {
            return;
        };
        let was_marked = std::mem::replace(&mut chat.is_marked_as_unread, marked);
        // A forum's row never shows the chat's own mark, only its topics'.
        let forum = chat.is_forum_chat();
        if !marked {
            self.forget_marked_chat(chat_id);
            return;
        }
        if was_marked || forum {
            return;
        }
        // A comment thread or Saved Messages view over the chat is not the
        // chat's history, and stays (tdesktop `ChatWidget::unreadCountUpdated`
        // closes the history only). Nothing of the chat is viewed under it,
        // so the mark stays everywhere; back on the history it goes
        // (`take_uncovered_mark`).
        let covered: Vec<Option<ChatId>> = self
            .views_shown()
            .filter(|view| {
                view.open_chat == Some(chat_id)
                    && (view.thread.is_some()
                        || view.saved_sublist.is_some()
                        || view.saved_tag_search.is_some())
            })
            .map(|view| view.window)
            .collect();
        self.chat_list
            .marked_under_view
            .extend(covered.into_iter().map(|window| (window, chat_id)));
        let shown: Vec<Option<ChatId>> = self
            .views_shown()
            .filter(|view| {
                view.open_chat == Some(chat_id)
                    && view.open_topic.is_none()
                    && view.thread.is_none()
                    && view.saved_sublist.is_none()
                    && view.saved_tag_search.is_none()
            })
            .map(|view| view.window)
            .collect();
        self.chat_list
            .marked_while_shown
            .extend(shown.into_iter().map(|window| (window, chat_id)));
    }

    /// A view holds a marked `chat_id` under a thread or Saved Messages
    /// view: nothing of it is viewed meanwhile.
    pub(crate) fn mark_under_view(&self, chat_id: ChatId) -> bool {
        self.chat_list
            .marked_under_view
            .iter()
            .any(|(_, chat)| *chat == chat_id)
    }

    /// The chat whose history the view in place is back on, when it was
    /// marked while something covered it: the mark is now due to be removed
    /// (tdesktop drops it as it shows the history, "Must be done before
    /// unreadCountUpdated()"). A view that moved to another chat owes
    /// nothing and the mark stays.
    pub fn take_uncovered_mark(&mut self) -> Option<ChatId> {
        let window = self.view_in_place();
        let open = self.open_chat_id();
        let covered = self.threads.thread.is_some()
            || self.threads.saved.sublist.is_some()
            || self.threads.saved.tag_search.is_some();
        let entries = &mut self.chat_list.marked_under_view;
        entries.retain(|(view, chat)| *view != window || Some(*chat) == open);
        if covered {
            return None;
        }
        let at = entries.iter().position(|(view, _)| *view == window)?;
        let (_, chat_id) = entries.remove(at);
        // Nothing reported under the cover counts as seen.
        if let Some(history) = self.histories.get_mut(&chat_id.0) {
            history.views.await_reports();
        }
        Some(chat_id)
    }

    /// A view still has to leave `chat_id`: nothing of it is viewed meanwhile.
    pub(crate) fn leaving_marked_chat(&self, chat_id: ChatId) -> bool {
        self.chat_list
            .marked_while_shown
            .iter()
            .any(|(_, chat)| *chat == chat_id)
    }

    /// Whether the view in place now leaves the chat it shows because that
    /// was marked as unread. While it is `holding` something the person made
    /// there, it stays, and nothing of the chat is viewed; it leaves once it
    /// no longer is.
    ///
    /// The main window is told once: it leaves in the same step. A chat
    /// window closes in a later one, so its chat stays unviewed until the
    /// window is gone (`close_window_chat`).
    pub fn leave_marked_chat(&mut self, holding: bool) -> bool {
        let window = self.view_in_place();
        let open = self.open_chat_id();
        let entries = &mut self.chat_list.marked_while_shown;
        // Entries for a chat this view has moved off are over.
        entries.retain(|(view, chat)| *view != window || Some(*chat) == open);
        let leave = !holding && entries.iter().any(|(view, _)| *view == window);
        if leave && window.is_none() {
            entries.retain(|(view, _)| view.is_some());
        }
        leave
    }

    /// The chat window showing `chat_id` is gone.
    pub(crate) fn forget_marked_window(&mut self, chat_id: ChatId) {
        self.chat_list
            .marked_while_shown
            .retain(|(view, _)| *view != Some(chat_id));
        self.chat_list
            .marked_under_view
            .retain(|(view, _)| *view != Some(chat_id));
    }

    /// A mark of ours that did not happen: no view leaves for it.
    pub(crate) fn forget_marked_chat(&mut self, chat_id: ChatId) {
        self.chat_list
            .marked_while_shown
            .retain(|(_, chat)| *chat != chat_id);
        self.chat_list
            .marked_under_view
            .retain(|(_, chat)| *chat != chat_id);
    }
}
