//! Chats shown in a window of their own (`parity:platform-new-window`).
//!
//! Telegram Desktop gives every separate chat window its own
//! `SessionController` with its own active chat; the data (history,
//! drafts, read state) is shared. Quill keeps one `Session`, so the main
//! window's chat stays `open_chat` and the chats shown in other windows are
//! listed here. A window chat stays open in TDLib while the main window
//! switches chats, its history pages apply whatever `open_chat` is, and its
//! rows report as viewed like the main window's.
//!
//! Each window's view (its search, gallery, thread, Saved Messages views)
//! is kept here by chat ([`WindowViews`]) and put in the session's place
//! while that window is drawn or handles input ([`Session::enter_view`]).
//! A request remembers whose view was in place when it was registered
//! (`PendingRequest::window`), and an answer that lands in a view applies
//! to that one, whichever view is in place when it arrives.
use super::*;
use std::collections::BTreeMap;

impl Session {
    /// Whether `chat_id` is on screen: a window's chat (the main window's
    /// or a chat window's, whichever view is in place), or a chat window's
    /// own chat. A comment thread's chats count only for
    /// [`Session::chat_drawn`].
    pub fn chat_is_shown(&self, chat_id: ChatId) -> bool {
        self.window_chats.contains(&chat_id)
            || self
                .views_shown()
                .any(|view| view.open_chat == Some(chat_id))
    }

    /// Every chat on screen ([`Self::chat_is_shown`]), sorted.
    pub fn chats_shown(&self) -> Vec<ChatId> {
        let mut chats: Vec<ChatId> = self
            .window_chats
            .iter()
            .copied()
            .chain(self.views_shown().filter_map(|view| view.open_chat))
            .collect();
        chats.sort_unstable_by_key(|chat| chat.0);
        chats.dedup();
        chats
    }

    /// Record that `chat_id` is shown in its own window and start a fresh
    /// view of its history (unread anchor, nothing viewed yet). Returns
    /// whether the chat was not a window chat before.
    pub fn open_window_chat(&mut self, chat_id: ChatId) -> bool {
        if self.window_chats.contains(&chat_id) {
            return false;
        }
        self.window_chats
            .insert(chat_id, SessionView::of_chat(chat_id));
        self.prepare_history_view(chat_id);
        self.prepare_history_window(chat_id);
        true
    }

    /// The window showing `chat_id` closed: its view goes. Returns whether
    /// it was a window chat.
    pub fn close_window_chat(&mut self, chat_id: ChatId) -> bool {
        if self.view_in_place() == Some(chat_id) {
            self.enter_view(None);
        }
        self.messages
            .instant_view_fallbacks
            .retain(|fallback| fallback.window != Some(chat_id));
        let was_window = self.window_chats.remove(&chat_id);
        self.forget_window_jump_lookup(chat_id);
        self.forget_marked_window(chat_id);
        if was_window {
            self.release_chat_history(chat_id);
        }
        was_window
    }

    /// The chat window whose view is in the session's place (`None`: the
    /// main window's).
    pub fn view_in_place(&self) -> Option<ChatId> {
        self.requests.view.chat()
    }

    /// Put `target`'s view in the session's place (`None`: the main
    /// window's). Returns whether it is in place: `false` for a chat with
    /// no window, which leaves the main window's view in place and
    /// records a diagnostic (the UI asks only for windows it has, so a
    /// miss means the two disagree).
    pub fn enter_view(&mut self, target: Option<ChatId>) -> bool {
        if self.requests.view.chat() == target {
            return true;
        }
        if let Some(current) = self.requests.view.chat() {
            self.swap_stored_view(current);
        }
        self.requests.view = AskingView::Main;
        match target {
            Some(chat_id) if self.window_chats.contains(&chat_id) => {
                self.swap_stored_view(chat_id);
                self.requests.view = AskingView::Window {
                    chat: chat_id,
                    opening: self.window_chats.opening_of(chat_id),
                };
                true
            }
            Some(chat_id) => {
                self.diagnostics.record(Diagnostic {
                    category: "window",
                    type_name: None,
                    extra: Some(chat_id.0.unsigned_abs()),
                    seq: None,
                    note: "no-window-view",
                });
                false
            }
            None => true,
        }
    }

    /// Run `f` with `window`'s view in place (`None`: the main window's),
    /// then put back the view that was. `None`, without running `f`, when
    /// that window is gone: its work must not land in another view.
    pub fn with_view<R>(
        &mut self,
        window: Option<ChatId>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        if window.is_some_and(|chat_id| !self.window_chats.contains(&chat_id)) {
            return None;
        }
        let outer = self.view_in_place();
        self.enter_view(window);
        let result = f(self);
        self.enter_view(outer);
        Some(result)
    }

    /// Apply an answer with the view that asked for it in place. An answer
    /// that lands in a view ([`lands_in_view`]) goes to the view that was
    /// in place when its request was registered; a window closed since
    /// gets a throwaway view, so the answer lands in no window's view
    /// while the account's data it carries (messages, files) still applies;
    /// requests registered meanwhile are stamped with the closed window
    /// too, so their answers land nowhere either.
    pub(crate) fn apply_payload_in_asking_view(
        &mut self,
        payload: EnvelopePayload,
        pending: Option<&PendingRequest>,
        extra: Option<RequestId>,
        seq: u64,
    ) {
        if let Some(pending) = pending {
            self.settle_held(pending.id);
        }
        let Some(asked_in) = pending
            .filter(|pending| lands_in_view(pending.purpose))
            .map(|pending| pending.asked_in)
        else {
            return self.apply_payload(payload, pending, extra, seq);
        };
        let outer = self.view_in_place();
        // The same chat in a new window is not the window that asked.
        let current = match asked_in {
            AskingView::Main => true,
            AskingView::Window { chat, opening } => self.window_chats.opening_of(chat) == opening,
        };
        if current {
            self.enter_view(asked_in.chat());
            self.apply_payload(payload, pending, extra, seq);
        } else {
            self.enter_view(None);
            let mut detached = SessionView::default();
            self.swap_view(&mut detached);
            self.requests.view = asked_in;
            self.apply_payload(payload, pending, extra, seq);
            self.requests.view = AskingView::Main;
            self.swap_view(&mut detached);
        }
        self.enter_view(outer);
    }

    /// Exchange the session's view with the one kept for `chat_id`'s
    /// window (symmetric).
    fn swap_stored_view(&mut self, chat_id: ChatId) {
        if let Some(mut view) = self.window_chats.views.remove(&chat_id) {
            self.swap_view(&mut view);
            self.window_chats.views.insert(chat_id, view);
        }
    }

    /// The main window shows no chat any more (Telegram Desktop
    /// `clearSectionStack` when the active chat moves to its own window):
    /// its topic, thread, Saved Messages views, search and gallery close
    /// with it; the history itself stays loaded.
    pub fn leave_open_chat(&mut self) -> Option<ChatId> {
        let prev = std::mem::take(&mut self.open).chat()?;
        self.clear_sponsored_placements(prev);
        self.chat_list.psa_about.hide();
        self.search.chat_search.close();
        self.media.shared_media.close();
        self.clear_date_jump_ui(Some(prev));
        self.threads.saved.close_views();
        if self
            .threads
            .thread
            .as_ref()
            .is_some_and(|thread| thread.chat_id == prev || thread.origin_chat_id == prev)
        {
            // The thread of a channel post lives in its discussion chat but
            // was opened from the channel: leaving either closes it.
            self.threads.thread = None;
        }
        self.view_generation.bump();
        self.release_chat_history(prev);
        Some(prev)
    }
}

/// Whether the answer to a `purpose` request lands in a window's view
/// (`SessionView`): the in-chat search and its jumps, the gallery, a
/// comment thread, a Saved Messages sublist or tag search, and the
/// sponsored rows (kept by chat, but accepted only for the open one).
fn lands_in_view(purpose: RequestPurpose) -> bool {
    matches!(
        purpose,
        RequestPurpose::SearchChatMessages
            | RequestPurpose::SearchChatMessagesMore
            | RequestPurpose::SearchFromMembers
            | RequestPurpose::GetChatMessageByDate
            | RequestPurpose::Search(SearchPurpose::GetChatMessageCalendar)
            | RequestPurpose::GetHistoryAround
            | RequestPurpose::Messages(MessagesPurpose::LocateJump)
            | RequestPurpose::Threads(ThreadsPurpose::GetViewAround)
            | RequestPurpose::Threads(ThreadsPurpose::GetThreadAround { .. })
            | RequestPurpose::GetSharedMedia { .. }
            | RequestPurpose::Media(MediaPurpose::GetSharedMediaMore { .. })
            | RequestPurpose::Media(MediaPurpose::GetProfileGifts { .. })
            | RequestPurpose::GetChatPostedToChatPageStories
            | RequestPurpose::GetMessageThread { .. }
            | RequestPurpose::GetMessageThreadHistory { .. }
            | RequestPurpose::Threads(ThreadsPurpose::GetMessageThreadHistoryNewer { .. })
            | RequestPurpose::GetSavedMessagesTopicHistory { .. }
            | RequestPurpose::SearchSavedMessages { .. }
            | RequestPurpose::GetChatSponsoredMessages
    )
}

/// The chat windows' views, by chat (`Session::window_chats`): the keys
/// are the chats shown in a window of their own. While a window's view is
/// in the session's place (`Session::enter_view`) its entry holds the main
/// window's view instead (the exchange is symmetric).
#[derive(Debug, Default)]
pub struct WindowViews {
    views: BTreeMap<ChatId, SessionView>,
    /// Which opening each window is (never 0, never repeated): requests
    /// carry it, so a window closed and opened again for the same chat
    /// does not take the old window's answers.
    openings: BTreeMap<ChatId, u64>,
    opened: u64,
}

impl WindowViews {
    fn insert(&mut self, chat_id: ChatId, view: SessionView) {
        self.opened = self.opened.saturating_add(1);
        self.openings.insert(chat_id, self.opened);
        self.views.insert(chat_id, view);
    }

    fn remove(&mut self, chat_id: &ChatId) -> bool {
        self.openings.remove(chat_id);
        self.views.remove(chat_id).is_some()
    }

    /// Which opening `chat_id`'s window is; 0 for no window.
    pub(crate) fn opening_of(&self, chat_id: ChatId) -> u64 {
        self.openings.get(&chat_id).copied().unwrap_or(0)
    }

    /// Whether `chat_id` is shown in a window of its own.
    pub fn contains(&self, chat_id: &ChatId) -> bool {
        self.views.contains_key(chat_id)
    }

    /// The chats shown in a window of their own.
    pub fn iter(&self) -> impl Iterator<Item = &ChatId> {
        self.views.keys()
    }

    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
    }

    /// The stored views by key: each chat window's, except that while a
    /// chat window's view is in place its entry holds the main window's
    /// (read through [`Session::views_shown`], which says whose is whose).
    pub(crate) fn stored(&self) -> impl Iterator<Item = (&ChatId, &SessionView)> {
        self.views.iter()
    }

    pub fn len(&self) -> usize {
        self.views.len()
    }
}

/// The part of the session that is a window's view rather than the
/// account's data: what the window looks at and the views layered on it.
/// Telegram Desktop keeps these per `SessionController`; Quill keeps the
/// main window's in `Session` and each chat window's in [`WindowViews`],
/// exchanged into place by [`Session::enter_view`].
#[derive(Debug, Default)]
pub struct SessionView {
    /// The chat (and forum topic) this window shows.
    pub open: OpenView,
    pub thread: Option<ThreadView>,
    pub saved_sublist: Option<SavedSublistView>,
    pub saved_tag_search: Option<SavedTagSearch>,
    pub chat_search: ChatSearchState,
    pub shared_media: SharedMediaState,
    /// The Instant View reader opened in this window
    /// (`MessagesState::instant_view`).
    pub instant_view: Option<InstantViewPage>,
}

impl SessionView {
    /// A fresh view of `chat_id`: its plain history, nothing layered.
    pub fn of_chat(chat_id: ChatId) -> Self {
        Self {
            open: OpenView::Chat { chat: chat_id },
            ..Self::default()
        }
    }
}

impl Session {
    /// Exchange the session's view with `view` (symmetric: calling it
    /// twice restores the original).
    pub(crate) fn swap_view(&mut self, view: &mut SessionView) {
        std::mem::swap(&mut self.open, &mut view.open);
        std::mem::swap(&mut self.threads.thread, &mut view.thread);
        std::mem::swap(&mut self.threads.saved.sublist, &mut view.saved_sublist);
        std::mem::swap(
            &mut self.threads.saved.tag_search,
            &mut view.saved_tag_search,
        );
        std::mem::swap(&mut self.search.chat_search, &mut view.chat_search);
        std::mem::swap(&mut self.media.shared_media, &mut view.shared_media);
        std::mem::swap(&mut self.messages.instant_view, &mut view.instant_view);
    }
}
