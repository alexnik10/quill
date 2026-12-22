//! Full-pane Pinned Messages view (Telegram Desktop `HistoryView::PinnedSection`).
//!
//! Replaces the cramped 280px dropdown with a full-pane chronological timeline
//! of real message bubbles (photos, media, albums, link previews, replies,
//! date separators), a Back + localized count header, a centered Unpin-all /
//! Hide footer, and scroll-up pagination for chats with >100 pinned messages.
//!
//! State lives inside [`crate::ui::chat_ui_state::ChatUi`] so switching chats,
//! switching accounts, logging out, and popped-out chat windows each own and
//! reset it cleanly.
#![deny(clippy::indexing_slicing)]

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests;
mod view;

use super::app::QuillApp;
use super::history_row::HistoryRow;
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};

/// Per-chat state of the open Pinned Messages full-pane view.
pub(crate) struct PinnedMessagesView {
    pub(crate) chat_id: ChatId,
    pub(crate) scroller: Entity<MessageScrollerState>,
    pub(crate) rows: Vec<HistoryRow>,
    pub(crate) media_signature: (u64, usize),
    pub(crate) ends: Option<(MessageId, MessageId)>,
    pub(crate) rows_signature: u64,
    pub(crate) insets_laid: super::chrome::frame::HistoryInsets,
    pub(crate) reveal: std::cell::Cell<super::motion::RevealMotion>,
}

impl PinnedMessagesView {
    pub(crate) fn new(chat_id: ChatId, cx: &mut App) -> Self {
        let mut reveal = super::motion::RevealMotion::Settled;
        reveal.trigger(
            super::motion::BAR_ENTER_DURATION,
            super::motion::MotionCurve::EaseOutCubic,
            1.0,
            super::surface_reveal::animate(cx),
            cx.background_executor().now(),
        );
        Self {
            chat_id,
            scroller: cx.new(|cx| MessageScrollerState::new(0, cx)),
            rows: Vec::new(),
            media_signature: (0, 0),
            ends: None,
            rows_signature: 0,
            insets_laid: super::chrome::frame::HistoryInsets::ZERO,
            reveal: std::cell::Cell::new(reveal),
        }
    }
}

impl QuillApp {
    /// The chat whose full-pane Pinned Messages view is currently open in this
    /// window, if it is the open chat and still has pinned messages (or is
    /// loading them).
    pub(in crate::ui) fn open_pinned_view_chat(&self) -> Option<ChatId> {
        let view = self.chat_ui.pinned_view.as_ref()?;
        let session = self.session()?;
        if session.open_chat_id() != Some(view.chat_id) {
            return None;
        }
        let has_pins = !session.pinned_list(view.chat_id).is_empty();
        let loading = session
            .messages
            .pinned_messages
            .get(&view.chat_id.0)
            .is_some_and(|fetch| fetch.is_loading());
        (has_pins || loading).then_some(view.chat_id)
    }

    /// Whether the full-pane Pinned Messages view is open for `chat_id`.
    pub(in crate::ui) fn pinned_view_open_for(&self, chat_id: ChatId) -> bool {
        self.open_pinned_view_chat() == Some(chat_id)
    }

    /// Open the full-pane Pinned Messages view for `chat_id`.
    pub(in crate::ui) fn open_pinned_messages_view(
        &mut self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) {
        if self
            .chat_ui
            .pinned_view
            .as_ref()
            .is_some_and(|view| view.chat_id == chat_id)
        {
            return;
        }
        self.chat_ui.pinned_view = Some(PinnedMessagesView::new(chat_id, cx));
        let needs_fetch = self.session().is_some_and(|session| {
            session
                .messages
                .pinned_messages
                .get(&chat_id.0)
                .is_none_or(|fetch| !fetch.is_loading() && fetch.data().is_none())
        });
        if needs_fetch && let Some(live) = self.live.as_mut() {
            let _ = live.driver.fetch_pinned_messages(chat_id);
        }
        cx.notify();
    }

    /// Close the full-pane Pinned Messages view (Back button, Esc, or jump).
    pub(in crate::ui) fn close_pinned_messages_view(&mut self, cx: &mut Context<Self>) {
        if self.leave_pinned_view() {
            cx.notify();
        }
    }

    /// Back to the history, which Telegram Desktop shows anew
    /// (`showHistory`): a mark set meanwhile goes. Whether the view was open.
    pub(in crate::ui) fn leave_pinned_view(&mut self) -> bool {
        let Some(view) = self.chat_ui.pinned_view.take() else {
            return false;
        };
        if self.open_chat_id() == Some(view.chat_id) {
            if let Some(live) = self.live.as_mut() {
                live.driver.clear_unread_mark_on_open(view.chat_id);
            } else if let Some(session) = self.demo_session.as_mut() {
                session.set_chat_marked_as_unread(view.chat_id, false);
            }
        }
        true
    }

    /// Close the Pinned Messages view and jump straight to `message_id` in
    /// the main chat timeline.
    pub(in crate::ui) fn pinned_messages_go_to(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.session()
            && let Some(index) = session
                .pinned_list(chat_id)
                .iter()
                .position(|message| message.id == message_id)
            && let Some(key) = self.pinned_key(chat_id)
        {
            self.history.pinned_cursor.insert(key, index);
        }
        self.leave_pinned_view();
        self.jump_to_pinned_message(message_id, cx);
        cx.notify();
    }

    /// Request the next older page of pinned messages when scrolled to the top
    /// of the Pinned Messages view (only when `PinnedOlder::More`).
    pub(in crate::ui) fn maybe_load_more_pinned_messages(
        &mut self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) {
        if !self.pinned_view_open_for(chat_id) {
            return;
        }
        if let Some(live) = self.live.as_mut()
            && matches!(live.driver.fetch_more_pinned_messages(chat_id), Ok(true))
        {
            cx.notify();
        }
    }

    /// Explicitly retry a failed older-page pinned messages request (Retry
    /// button click).
    pub(in crate::ui) fn retry_more_pinned_messages(
        &mut self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) {
        if !self.pinned_view_open_for(chat_id) {
            return;
        }
        if let Some(live) = self.live.as_mut()
            && matches!(live.driver.retry_more_pinned_messages(chat_id), Ok(true))
        {
            cx.notify();
        }
    }
}
