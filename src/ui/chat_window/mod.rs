//! A chat in a window of its own (`parity:platform-new-window`).
//!
//! Telegram Desktop (`Core::App().ensureSeparateWindowFor(id)`,
//! core/application.cpp) opens a `Window::Controller` per
//! `SeparateId`: the same account, its own active chat, header, history and
//! compose field, no chat list; a forum opens with its topic list. Opening
//! the chat that is active in the main window moves it there
//! (`SessionController::showInNewWindow` clears the main window's section
//! stack first); asking again for a chat that has a window activates that
//! window; picking the chat in the main window's list or clicking its
//! notification also activates the window
//! (`MainWidget::showHistoryInDifferentWindow`,
//! `Application::windowForShowingHistory`); a chat opened from inside a
//! chat window shows in the main window. Closing the window closes it,
//! nothing else.
//!
//! Quill keeps one `QuillApp` (one `Session`, one TDLib client, the
//! notifications, playback, dialogs and preferences). Each chat window is a
//! [`view::ChatWindowView`] whose [`slot::WindowSlot`] owns what is per
//! window: the history view state, the compose field and its state, the
//! message menu and selection, the pickers, the media viewer, the slices
//! and animation layers that draw them, its pictures, and the session's
//! view of the chat. `QuillApp::set_window_scope` swaps a slot
//! in while its window is drawn or handles input, so the app's own
//! conversation, composer and overlay code serves every window; work that
//! finishes later runs in the window it started in (`scoped`); kit
//! dialogs open in the window that asked for them (`dialog_hosts`). On the session side the chat is
//! one of `Session::window_chats`.
#![deny(clippy::indexing_slicing)]

use crate::ui::recording_leave::MoveTo;
use crate::ui::status_note::StatusNote;
use crate::ui::user_error::user_error_for;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod asker_tests;
mod body;
#[cfg(test)]
mod box_send_tests;
mod cover;
#[cfg(test)]
mod dialog_host_tests;
#[cfg(test)]
mod dialog_host_window_tests;
mod dialog_hosts;
pub(in crate::ui) use dialog_hosts::AskWaits;
#[cfg(test)]
mod lock_tests;
#[cfg(test)]
mod player_box_tests;
mod recording;
mod routing;
mod saved;
mod scoped;
#[cfg(test)]
mod section_swipe_window_tests;
#[cfg(test)]
mod send_box_window_tests;
mod shown_dialogs;
mod slot;
#[cfg(test)]
mod sweep_s4_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod unread_mark_tests;
#[cfg(test)]
mod upkeep_tests;
mod view;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod window_input_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod window_menu_tests;
#[cfg(test)]
mod window_owner_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod window_pick_tests;
#[cfg(test)]
mod window_state_tests;

use super::app::QuillApp;
use super::on_screen::ScreenEpoch;
use cover::WindowPlace;
use gpui_kit::component::input::TextareaState;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::state::ChatSummary;
pub(in crate::ui) use routing::{ChatOpen, ChatOpenCarry};
pub(in crate::ui) use scoped::ScopedApp;
pub(in crate::ui) use shown_dialogs::{Shown, ShownDialog, ShownDialogs};
pub(in crate::ui) use slot::scope_probe;
pub(in crate::ui) use view::ChatWindowView;
pub(in crate::ui) use view::WindowScope;

/// The open chat windows and the scope bookkeeping of the account on
/// screen (a field of `OnScreen`, `windows`). The main window itself is
/// the app's ([`MainWindow`]).
pub(crate) struct ChatWindows {
    open: Vec<ChatWindowEntry>,
    /// The chat whose window's state is in place (`None`: the main
    /// window's). See `slot`.
    pub(super) scope: Option<ChatId>,
    /// The window of the last press or key (`None`: the main window): a
    /// session-wide box no open named a window for shows there
    /// (`dialog_hosts`). Pointer moves and scrolls do not count.
    pub(super) last_press: Option<ChatId>,
    /// Who asks for what the code running now opens (`dialog_hosts`):
    /// the window in place, a window a flow carried, or nobody.
    pub(super) asker: dialog_hosts::Asker,
    /// Which window shows each kit dialog (`dialog_hosts`).
    dialogs: dialog_hosts::DialogHosts,
    /// A write of the open windows is scheduled (`saved`).
    save: saved::SaveTimer,
    /// Windows the user closed, newest last, for "Reopen closed window"
    /// (`SavedWindows::_closed`, at most `kMaxClosedWindows`).
    closed: Vec<(ChatId, Bounds<Pixels>)>,
    /// The windows from last time (`saved`).
    restore: saved::Restore,
}

/// The outgoing account's windows close, their places saved under that
/// account and their drafts flushed through its client
/// (`close_chat_windows_for_switch`); the new screen's `restore` starts
/// `Pending`, so the incoming account's saved windows come back.
impl crate::ui::on_screen::Farewell for ChatWindows {
    fn farewell(app: &mut QuillApp, _: &mut Window, cx: &mut Context<QuillApp>) {
        app.close_chat_windows_for_switch(cx);
    }
}

/// The main window as the chat windows see it: its handle and place, the
/// cascade of windows opened from it, and the switch's dialog close. The
/// process's: a `QuillApp` field (`main_window`).
pub(crate) struct MainWindow {
    /// The main window, as last rendered.
    pub(super) handle: Option<AnyWindowHandle>,
    /// Where the main window stood at its last render (`cover`).
    place: Option<WindowPlace>,
    /// New windows cascade from the main window; this counts them.
    cascade: u32,
    /// The kit dialog each window's shell shows. A shell registers its
    /// own cell at its first sync, so an account switch or an action's
    /// `close_kit_dialog_if_done` moves the same value the shell reads and
    /// never closes a dialog twice, which would close an unrelated one now
    /// on top.
    pub(super) shown_dialogs: ShownDialogs,
    /// The exit a Quit left waiting behind the "Stop and quit" alert. The
    /// alert is the window's and the Quit is the app's, so an account
    /// switch under the alert does not take the exit with it.
    pub(super) quit_gate: super::export_quit::QuitGate,
    /// Keys go to the window that received them: the interceptor runs
    /// before any handler and puts that window's state in place.
    _key_scope: Subscription,
}

impl MainWindow {
    pub(super) fn new(cx: &mut Context<QuillApp>) -> Self {
        let app = cx.weak_entity();
        let key_scope = cx.intercept_keystrokes(move |_, window, cx| {
            let id = window.window_handle().window_id();
            let _ = app.update(cx, |app, _| {
                let chat = app.windows.chat_for_window(id);
                app.note_window_press(chat);
            });
        });
        Self {
            handle: None,
            place: None,
            cascade: 0,
            shown_dialogs: Default::default(),
            quit_gate: Default::default(),
            _key_scope: key_scope,
        }
    }

    /// Where the next window opens: a 3/4-sized window stepping down and
    /// right from the main window, as Telegram Desktop's child windows
    /// do (`MainWindow::countInitialGeometry`, 3/4 of the default size,
    /// each new child offset from the last).
    fn next_bounds(&mut self, main: Bounds<Pixels>) -> Bounds<Pixels> {
        self.cascade = self.cascade % 6 + 1;
        let step = px(36.) * self.cascade as f32;
        let size = size(
            (main.size.width * 0.75).max(px(480.)),
            (main.size.height * 0.75).max(px(420.)),
        );
        Bounds {
            origin: main.origin + point(step, step),
            size,
        }
    }
}

/// A chat window entry: either opening asynchronously (`window` attached as
/// soon as the builder runs, `_open` cancels if dropped) or open and ready.
enum ChatWindowEntry {
    Opening {
        chat_id: ChatId,
        window: Option<OpenChatWindow>,
        _open: Task<()>,
    },
    Open(OpenChatWindow),
}

impl ChatWindowEntry {
    fn chat_id(&self) -> ChatId {
        match self {
            Self::Opening { chat_id, .. } => *chat_id,
            Self::Open(open) => open.chat_id,
        }
    }

    fn as_open(&self) -> Option<&OpenChatWindow> {
        match self {
            Self::Opening { window, .. } => window.as_ref(),
            Self::Open(open) => Some(open),
        }
    }
}

struct OpenChatWindow {
    chat_id: ChatId,
    handle: AnyWindowHandle,
    view: WeakEntity<ChatWindowView>,
    slot: slot::SharedSlot,
    /// Its slices and layer painters, wherever the swap has them.
    views: Vec<EntityId>,
}

impl ChatWindows {
    pub(super) fn new() -> Self {
        Self {
            open: Vec::new(),
            scope: None,
            last_press: None,
            asker: dialog_hosts::Asker::InPlace,
            dialogs: dialog_hosts::DialogHosts::default(),
            save: saved::SaveTimer::Idle,
            closed: Vec::new(),
            restore: saved::Restore::default(),
        }
    }

    fn iter_open(&self) -> impl Iterator<Item = &OpenChatWindow> + '_ {
        self.open.iter().filter_map(ChatWindowEntry::as_open)
    }

    fn window_entry_for(&self, chat_id: ChatId) -> Option<&ChatWindowEntry> {
        self.open.iter().find(|entry| entry.chat_id() == chat_id)
    }

    pub(in crate::ui::chat_window) fn attach_opening_window(
        &mut self,
        chat_id: ChatId,
        handle: AnyWindowHandle,
        view: WeakEntity<ChatWindowView>,
        slot: slot::SharedSlot,
    ) -> bool {
        let Some(entry) = self.open.iter_mut().find(
            |entry| matches!(entry, ChatWindowEntry::Opening { chat_id: id, .. } if *id == chat_id),
        ) else {
            return false;
        };
        let views = slot
            .try_borrow()
            .map(|slot| slot.slices.view_ids().collect())
            .unwrap_or_default();
        if let ChatWindowEntry::Opening { window, .. } = entry {
            *window = Some(OpenChatWindow {
                chat_id,
                handle,
                view,
                slot,
                views,
            });
            return true;
        }
        false
    }

    fn finish_opening(&mut self, chat_id: ChatId) -> Option<AnyWindowHandle> {
        let pos = self.open.iter().position(
            |entry| matches!(entry, ChatWindowEntry::Opening { chat_id: id, .. } if *id == chat_id),
        )?;
        let open = match self.open.get_mut(pos)? {
            ChatWindowEntry::Opening { window, .. } => window.take()?,
            ChatWindowEntry::Open(_) => return None,
        };
        let handle = open.handle;
        if let Some(entry) = self.open.get_mut(pos) {
            *entry = ChatWindowEntry::Open(open);
        }
        Some(handle)
    }

    /// `kMaxClosedWindows` in `window_saved_windows.cpp`.
    const MAX_CLOSED: usize = 16;

    /// Remember a window the user closed.
    fn note_closed(&mut self, chat_id: ChatId, bounds: Bounds<Pixels>) {
        while self.closed.len() >= Self::MAX_CLOSED {
            self.closed.remove(0);
        }
        self.closed.push((chat_id, bounds));
    }

    /// Every chat window (open or still opening), with its handle once open.
    pub(super) fn window_handles(&self) -> Vec<(ChatId, Option<AnyWindowHandle>)> {
        self.open
            .iter()
            .map(|entry| (entry.chat_id(), entry.as_open().map(|open| open.handle)))
            .collect()
    }

    /// Every open chat window, as its chat and window.
    pub(super) fn open_windows(&self) -> impl Iterator<Item = (ChatId, AnyWindowHandle)> + '_ {
        self.iter_open().map(|open| (open.chat_id, open.handle))
    }

    /// Each open window's chat and its geometry as of its last render or
    /// move (windows that never drew have none), read from the slot so a
    /// window the caller is inside of counts too.
    pub(super) fn open_places(&self) -> impl Iterator<Item = (ChatId, Bounds<Pixels>)> + '_ {
        self.iter_open().filter_map(|open| {
            let bounds = open.slot.try_borrow().ok()?.stand.bounds?;
            Some((open.chat_id, bounds))
        })
    }

    /// Every open chat window's slot.
    fn slots(&self) -> impl Iterator<Item = slot::SharedSlot> + '_ {
        self.iter_open().map(|open| open.slot.clone())
    }

    /// Whether `chat_id` shows in a window of its own.
    pub(in crate::ui) fn has_window(&self, chat_id: ChatId) -> bool {
        self.window_for(chat_id).is_some()
    }

    fn window_for(&self, chat_id: ChatId) -> Option<&OpenChatWindow> {
        self.iter_open().find(|open| open.chat_id == chat_id)
    }

    /// The chat shown by the window with this id, if it is a chat window.
    fn chat_for_window(&self, id: WindowId) -> Option<ChatId> {
        self.iter_open()
            .find(|open| open.handle.window_id() == id)
            .map(|open| open.chat_id)
    }

    /// Each open chat window's image cache, and whether the window is
    /// active (for the idle trim).
    pub(super) fn image_caches(
        &self,
    ) -> Vec<(Entity<super::image_budget::BoundedImageCache>, bool)> {
        self.iter_open()
            .filter_map(|open| {
                let slot = open.slot.try_borrow().ok()?;
                Some((slot.images.clone(), slot.stand.active))
            })
            .collect()
    }

    /// The image cache of the chat window with this id.
    pub(super) fn image_cache_for(
        &self,
        id: WindowId,
    ) -> Option<Entity<super::image_budget::BoundedImageCache>> {
        let open = self
            .iter_open()
            .find(|open| open.handle.window_id() == id)?;
        Some(open.slot.try_borrow().ok()?.images.clone())
    }

    /// The image cache of the chat window whose state is in place.
    pub(super) fn image_cache_in_place(
        &self,
    ) -> Option<Entity<super::image_budget::BoundedImageCache>> {
        let slot = self.slot_for(self.scope?)?;
        Some(slot.try_borrow().ok()?.images.clone())
    }

    fn slot_for(&self, chat_id: ChatId) -> Option<slot::SharedSlot> {
        self.window_for(chat_id).map(|open| open.slot.clone())
    }

    /// Whether `chat_id` has a window of its own.
    /// Whether the window view `view` is listed: its bookkeeping did not
    /// run yet.
    pub(in crate::ui) fn lists_view(&self, view: EntityId) -> bool {
        self.iter_open().any(|open| open.view.entity_id() == view)
    }

    pub(in crate::ui) fn has(&self, chat_id: ChatId) -> bool {
        self.window_for(chat_id).is_some()
    }

    /// The view of the window showing `chat_id`.
    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn view_for(&self, chat_id: ChatId) -> Option<Entity<ChatWindowView>> {
        self.window_for(chat_id)
            .and_then(|open| open.view.upgrade())
    }

    pub(super) fn view_id_for(&self, chat_id: ChatId) -> Option<EntityId> {
        self.window_for(chat_id).map(|open| open.view.entity_id())
    }

    /// The view of the chat window whose state is in place.
    pub(super) fn view_in_place(&self) -> Option<EntityId> {
        self.view_id_for(self.scope?)
    }

    /// The conversation slices the slots hold: every chat window's but the
    /// one in place, and the main window's while one is.
    pub(super) fn slice_ids(&self) -> Vec<EntityId> {
        self.iter_open()
            .filter_map(|open| open.slot.try_borrow().ok())
            .flat_map(|slot| slot.slices.slice_ids().collect::<Vec<_>>())
            .collect()
    }

    /// Whether a slot's viewer covers `view` (`WindowSlices::under_viewer`).
    pub(super) fn under_viewer(&self, view: EntityId, now: quill::clock::Instant) -> bool {
        self.iter_open()
            .filter_map(|open| open.slot.try_borrow().ok())
            .any(|slot| slot.slices.under_viewer(view, now))
    }

    /// Whether every window the slots hold showed its conversation at its
    /// last render.
    pub(super) fn all_conversations_shown(&self) -> bool {
        self.iter_open().all(|open| {
            open.slot
                .try_borrow()
                .is_ok_and(|slot| slot.slices.conversation_shown())
        })
    }

    /// Whether a chat window's state is in place.
    pub(super) fn in_window(&self) -> bool {
        self.scope.is_some()
    }

    /// A chat window is the active one (the frame clock runs for it).
    pub(super) fn any_active(&self) -> bool {
        self.iter_open()
            .any(|open| open.slot.try_borrow().is_ok_and(|slot| slot.stand.active))
    }

    pub(super) fn any_open(&self) -> bool {
        self.iter_open().next().is_some()
    }

    /// Bring the window showing `chat_id` to the front, with its compose
    /// field focused (Telegram Desktop `Window::Controller::activate`).
    /// Returns whether there was one (or one is currently opening).
    ///
    /// `in_place` is the compose field the app holds: while that window's
    /// state is in place, its slot holds the main window's field instead.
    fn activate(&self, chat_id: ChatId, in_place: &Entity<TextareaState>, cx: &mut App) -> bool {
        let Some(entry) = self.window_entry_for(chat_id) else {
            return false;
        };
        let Some(open) = entry.as_open() else {
            return true;
        };
        cx.activate(true);
        let composer = if self.scope == Some(chat_id) {
            Some(in_place.clone())
        } else {
            // A slot in use is not read: the window still comes forward.
            open.slot
                .try_borrow()
                .ok()
                .map(|slot| slot.composer.clone())
        };
        let _ = open.handle.update(cx, |_, window, cx| {
            window.activate_window();
            if let Some(composer) = composer {
                composer.update(cx, |input, cx| input.focus(window, cx));
            }
        });
        true
    }
}

impl QuillApp {
    /// The chat the content being built now shows: the chat window's
    /// while a chat window is built, laid out or painted, else the main
    /// window's open chat.
    pub(super) fn viewed_chat(&self) -> Option<ChatId> {
        self.windows.scope.or_else(|| self.open_chat_id())
    }

    /// The chat whose window `window` is (`None`: the main window), for
    /// work a window's own callback defers.
    pub(in crate::ui) fn window_scope_of(&self, window: &Window) -> Option<ChatId> {
        self.windows
            .chat_for_window(window.window_handle().window_id())
    }

    /// The image cache of the window whose state is in place.
    pub(super) fn image_cache_in_place(
        &self,
    ) -> Option<Entity<super::image_budget::BoundedImageCache>> {
        match self.windows.scope {
            Some(_) => self.windows.image_cache_in_place(),
            None => self.slices.image_cache(),
        }
    }

    /// The open forum topic of the content being built now.
    pub(super) fn viewed_topic(&self) -> Option<i32> {
        self.session()
            .and_then(|session| session.open_forum_topic())
    }

    /// Whether the menus offer "Open in new window" for `chat`. Telegram
    /// Desktop shows it for every peer (`Filler::addNewWindow`); Quill
    /// offers it for every supported chat while unlocked
    /// (`SeparateWindowLocked`).
    pub(super) fn can_open_chat_window(&self, chat: &ChatSummary) -> bool {
        chat.supported() && !self.account.passcode.is_locked()
    }

    /// "Open in new window" (Telegram Desktop `showInNewWindow`): activate
    /// the chat's window when it has one, else open one. The chat active in
    /// the main window moves there (the main window shows no chat then).
    pub(super) fn open_chat_in_new_window(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_chat_window_at(chat_id, None, window, cx);
    }

    /// [`Self::open_chat_in_new_window`] at `bounds` (a window brought
    /// back from last time), else cascaded from the main window.
    pub(super) fn open_chat_window_at(
        &mut self,
        chat_id: ChatId,
        bounds: Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.try_open_chat_window_at(chat_id, bounds, window, cx);
    }

    /// [`Self::open_chat_window_at`], saying whether the chat has a window
    /// now or one is opening (`false`: the request was refused and nothing
    /// changed: an unknown chat, the lock, the session's refusal).
    pub(super) fn try_open_chat_window_at(
        &mut self,
        chat_id: ChatId,
        bounds: Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.windows.activate(chat_id, &self.composer, cx) {
            return true;
        }
        let Some(chat) = self
            .session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .cloned()
        else {
            return false;
        };
        if !self.can_open_chat_window(&chat) {
            self.set_note(StatusNote::error(tr(keys::Q_MISC_THIS_CHAT_CANT_OPEN_IN)));
            cx.notify();
            return false;
        }
        // Asked from inside a chat window: the main window's view is the
        // one that lets go of the chat.
        let outer = self.windows.scope;
        self.set_window_scope(None);
        if self.open_chat_id() == Some(chat_id)
            && self.hold_move(MoveTo::Elsewhere, cx, move |this, window, cx| {
                this.try_open_chat_window_at(chat_id, bounds, window, cx);
            })
        {
            self.set_window_scope(outer);
            return false;
        }
        // The session side first: the chat is a window chat before the main
        // window lets go of it, so TDLib keeps it open.
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.open_chat_window(chat_id) {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_CHAT_WINDOW,
                    &err,
                )));
                self.set_window_scope(outer);
                cx.notify();
                return false;
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.open_window_chat(chat_id);
        }
        let from_main = self.open_chat_id() == Some(chat_id);
        if from_main {
            self.leave_open_chat(window, cx);
        }
        self.set_window_scope(outer);
        // Cascade from the main window, wherever the request came from.
        let bounds = bounds.unwrap_or_else(|| {
            let main = self
                .main_window
                .handle
                .and_then(|main| main.update(cx, |_, window, _| window.bounds()).ok())
                .unwrap_or_else(|| window.bounds());
            self.main_window.next_bounds(main)
        });
        let owner = cx.entity();
        let screen = self.screen_epoch();
        // window-scope: window bookkeeping by chat id; the draft goes in with
        // the new window's state in place (`in_window_scope` below).
        let open = self.spawn_screen(cx, async move |this, cx| {
            let opened = cx
                .update(|cx| view::open_chat_window(owner.clone(), screen, chat_id, bounds, cx))
                .await;
            let orphan_handle = opened.as_ref().ok().copied();
            let registered = this.update(cx, |app, cx| match opened {
                Err(_) => {
                    app.set_note(StatusNote::error(tr(
                        keys::Q_MISC_COULDNT_OPEN_THE_CHAT_WINDOW,
                    )));
                    app.chat_window_closed(chat_id, None, cx);
                    // The main window let go of the chat for this
                    // window: it shows it again.
                    if from_main {
                        app.reselect_in_main(chat_id, screen, cx);
                    }
                    None
                }
                Ok(handle) => {
                    let Some(registered_handle) = app.windows.finish_opening(chat_id) else {
                        return Some(Err(handle));
                    };
                    app.schedule_chat_windows_save(cx);
                    cx.notify();
                    Some(Ok(registered_handle))
                }
            });
            match registered {
                Ok(Some(Ok(handle))) => {
                    // The chat's draft goes into the window's compose field, which
                    // takes the keyboard.
                    let _ = handle.update(cx, |_, window, cx| {
                        owner.update(cx, |app, cx| {
                            app.in_screen_scope(screen, cx, |app, cx| {
                                app.in_window_scope(Some(chat_id), cx, |app, cx| {
                                    app.restore_open_draft(window, cx);
                                    app.composer.update(cx, |input, cx| input.focus(window, cx));
                                });
                            });
                        });
                    });
                }
                Ok(Some(Err(handle))) => {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                Err(_) => {
                    if let Some(handle) = orphan_handle {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
                Ok(None) => {}
            }
        });
        self.windows.open.push(ChatWindowEntry::Opening {
            chat_id,
            window: None,
            _open: open,
        });
        cx.notify();
        true
    }

    /// The main window selects `chat_id` again (a chat window that could
    /// not open for the chat the main window had left).
    fn reselect_in_main(&mut self, chat_id: ChatId, screen: ScreenEpoch, cx: &mut Context<Self>) {
        let Some(main) = self.main_window.handle else {
            return;
        };
        let owner = cx.entity();
        // window-scope: `in_screen_scope` puts the main window's state in place.
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                owner.update(cx, |app, cx| {
                    app.in_screen_scope(screen, cx, |app, cx| {
                        app.select_chat_request(ChatOpen::new(chat_id), window, cx);
                    });
                });
            });
        });
    }

    /// Picking a chat that has its own window shows that window instead
    /// of the main window switching to it (Telegram Desktop
    /// `MainWidget::showHistoryInDifferentWindow`). Returns whether the
    /// request was taken over.
    pub(super) fn routed_to_chat_window(&self, chat_id: ChatId, cx: &mut App) -> bool {
        self.windows.activate(chat_id, &self.composer, cx)
    }

    /// "Reopen closed window" (`SavedWindows::reopenLastClosed`): the chat
    /// window closed last opens again where it stood. `false` when none was
    /// closed.
    pub(in crate::ui) fn reopen_last_closed_chat_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        while let Some(&(chat_id, bounds)) = self.windows.closed.last() {
            let known = self
                .session()
                .is_some_and(|session| session.chats.contains_key(&chat_id.0));
            if !known {
                // The chat is gone: there is nothing to bring back.
                self.windows.closed.pop();
                continue;
            }
            // The entry stays until the window opens (or is opening): a
            // refusal (the lock, the session) leaves it to reopen later.
            if !self.try_open_chat_window_at(chat_id, Some(bounds), window, cx) {
                return false;
            }
            self.windows.closed.pop();
            return true;
        }
        false
    }

    /// The window showing `chat_id` is gone (closed by the user, or by the
    /// app because the chat or the session went away).
    ///
    /// `reopen_at` is where a window the user closed stood: it can come
    /// back with "Reopen closed window".
    pub(super) fn chat_window_closed(
        &mut self,
        chat_id: ChatId,
        reopen_at: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(bounds) = reopen_at {
            self.windows.note_closed(chat_id, bounds);
        }
        self.forget_chat_window(chat_id, cx);
        self.schedule_chat_windows_save(cx);
        cx.notify();
    }

    /// Drop the window's bookkeeping, end what it was recording and close
    /// its chat in TDLib.
    fn forget_chat_window(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        // What its state says as it goes (its Picture-in-Picture), with
        // that state in place.
        self.in_window_scope(Some(chat_id), cx, |app, cx| {
            // Its open message menu forgets the reaction options it asked for.
            app.close_message_menu();
            // A reaction selector open in it ends the same way.
            app.close_media_panel(cx);
            app.hover_reaction_drop(cx);
            app.farewell_window(cx);
        });
        // Its state must not stay in the app's place.
        if self.windows.scope == Some(chat_id) {
            self.set_window_scope(None);
        }
        self.end_recording_of_window(chat_id, cx);
        self.close_location_picker_of_window(chat_id, cx);
        // Its shown-dialog cell goes with the window.
        if let Some(open) = self.windows.window_for(chat_id) {
            self.main_window
                .shown_dialogs
                .forget(open.handle.window_id());
            // Nor does it keep its paint record of the delete animations.
            super::vanish::window_closed(open.handle.window_id());
        }
        self.windows.open.retain(|entry| entry.chat_id() != chat_id);
        // Its media panel goes: the GIF downloads follow the panels left.
        self.sync_gif_downloads();
        // Its activation goes with it: GPUI drops the window before the
        // platform reports it inactive, so its observer never runs, and a
        // main window that draws nothing would leave the gate on. Only the
        // active chat window covers the main one.
        let covered = self.frame.main_covered.get() && self.windows.any_active();
        self.frame.main_covered.set(covered);
        self.follow_windows(cx);
        self.drop_play_intent_in_window(chat_id);
        self.stop_gif_of_window(chat_id);
        self.widgets_left_window(Some(chat_id));
        // One scale per window ever shown would outlive each closed window.
        self.widgets.scales.remove(&Some(chat_id));
        super::send_fly::window_closed(chat_id);
        super::agent_driver_surface::window_closed(chat_id);
        if self.windows.last_press == Some(chat_id) {
            self.windows.last_press = None;
        }
        self.mini_app_window_closed(chat_id);
        self.connection
            .toasts
            .window_closed(chat_id, quill::clock::Instant::now());
        // Its toast's fade goes too: one entry per window ever shown would
        // keep each last note's text for the rest of the run.
        if let Ok(mut toasts) = self.frame.surfaces.toasts.try_borrow_mut() {
            toasts.remove(&Some(chat_id.0));
        }
        // Its boxes close with it, not move (`dialog_hosts`).
        self.windows.dialogs_window_closed(chat_id);
        self.set_window_chat_active(chat_id, false);
        self.players.userpic_videos.forget_window(chat_id);
        self.players.inline_videos.forget_window(chat_id, cx);
        self.players.stickers.window_closed(chat_id);
        self.leave_sticker_chat(
            Some(chat_id),
            Some(chat_id),
            super::sticker_player::Leaving::Window,
            cx,
        );
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.close_chat_window(chat_id);
        } else if let Some(session) = self.demo_session.as_mut() {
            session.close_window_chat(chat_id);
        }
    }

    /// Whether a window other than `window` (`None`: the main window)
    /// shows `chat`. A chat can show in two: the main window opens a
    /// comment thread in its discussion group while the group has a window
    /// of its own (`select_chat_with` with `thread_switch`).
    pub(in crate::ui) fn chat_shown_elsewhere(
        &mut self,
        chat: ChatId,
        window: Option<ChatId>,
        cx: &mut Context<Self>,
    ) -> bool {
        let in_chat_window = window != Some(chat) && self.windows.window_for(chat).is_some();
        let in_main = window.is_some()
            && self.in_window_scope(None, cx, |app, _| app.open_chat_id()) == Some(Some(chat));
        in_chat_window || in_main
    }

    /// Whether `chat_id`'s window is the active one, for the session's
    /// notification decision (a message shown in an active window is read
    /// on arrival, so it does not notify; Telegram Desktop reads it when
    /// the active window shows it).
    pub(super) fn set_window_chat_active(&mut self, chat_id: ChatId, active: bool) {
        let Some(session) = self
            .live
            .as_mut()
            .map(|live| &mut live.driver.session)
            .or(self.demo_session.as_deref_mut())
        else {
            return;
        };
        if active && session.window_chats.contains(&chat_id) {
            session.active_window_chats.insert(chat_id);
        } else {
            session.active_window_chats.remove(&chat_id);
        }
    }

    /// The main window shows no chat any more (Telegram Desktop
    /// `clearSectionStack` when the active chat moves to its own window):
    /// the composer's text becomes the chat's draft, the per-chat composer
    /// and message state goes, and the pane shows "Select a chat".
    pub(super) fn leave_open_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_leaving_draft(cx);
        self.close_ttl_picker_of_left_chat(None);
        self.leave_chat_ui(cx);
        self.cancel_recording_here(cx);
        self.leave_gifs_here(self.open_chat_id());
        self.leave_sticker_chat(
            None,
            self.open_chat_id(),
            super::sticker_player::Leaving::Chat,
            cx,
        );
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.deselect_chat();
        } else if let Some(session) = self.demo_session.as_mut() {
            session.leave_open_chat();
        }
        self.set_composer_markup("", window, cx);
        self.composer_ui.echo.set(SharedString::default());
        self.history.invalidate_rows();
        if self
            .session()
            .is_some_and(|session| session.users_state.open_info_panel.is_some())
        {
            self.close_info_panel(cx);
        }
        cx.notify();
    }

    /// The native title of `chat_id`'s window: the main window's title
    /// (`window_title_in_place`) with the window's own view in place, so
    /// Saved Messages and an open topic read as they do there (Telegram
    /// Desktop `MainWindow::updateTitle` runs the same way for every window).
    pub(super) fn chat_window_title(&mut self, chat_id: ChatId, cx: &mut Context<Self>) -> String {
        self.in_window_scope(Some(chat_id), cx, |app, _| app.window_title_in_place())
            .unwrap_or_else(|| quill::window_title::window_title(None, 0, None))
    }
}
