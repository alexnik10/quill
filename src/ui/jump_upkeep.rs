//! The window's own step of a jump (`session_jump`): bring the view to the
//! topic, thread or history that shows the message, and say so when a jump
//! finds nothing.
use super::search_ui::chat_search_jump_note;
use super::*;
use crate::ui::recording_leave::MoveTo;
use crate::ui::status_note::StatusNote;
use gpui_kit::Context;
use quill::ids::MessageId;
use quill::lang::{keys, tr};

impl QuillApp {
    /// Run by every window's frame with that window's state in place.
    pub(in crate::ui) fn jump_upkeep(&mut self, cx: &mut Context<Self>) {
        self.advance_unread_seek(cx);
        let missed = match self.live.as_mut() {
            Some(live) => live.driver.settle_missed_jump(),
            None => self
                .demo_session
                .as_mut()
                .is_some_and(|session| session.take_missing_jump()),
        };
        if missed {
            self.set_note(StatusNote::error(tr(
                keys::Q_CHAT_THIS_MESSAGE_IS_UNAVAILABLE,
            )));
            cx.notify();
        }
        let Some((from, to)) = self.session().and_then(|s| s.jump_move()) else {
            return;
        };
        let moves = from != to;
        // The jump waits while a recording is asked about; "Keep" drops it.
        if moves
            && self.hold_queued_move(MoveTo::Elsewhere, cx, |this, cx| {
                if let Some(session) = this.session_mut() {
                    session.cancel_jump();
                }
                cx.notify();
            })
        {
            return;
        }
        if moves {
            // The composer's text belongs to the view being left, and the
            // pinned messages view would cover the one being opened.
            self.flush_leaving_draft(cx);
            self.leave_pinned_view();
        }
        if let Some(live) = self.live.as_mut() {
            if live.driver.advance_jump().is_err() {
                self.set_note(StatusNote::error(tr(
                    keys::Q_CHAT_COULD_NOT_JUMP_TO_MESSAGE,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.move_to_jump();
        }
        if moves {
            self.request_draft_restore();
        }
        cx.notify();
    }

    /// Jump from outside the open view: shared media, the media viewer,
    /// links, the player, another window.
    pub(in crate::ui) fn jump_to_message_from_outside(
        &mut self,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        self.leave_pinned_view();
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.jump_to_message_from_outside(message_id) {
                    Ok(_) => chat_search_jump_note(&live.driver.session),
                    Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_JUMP_TO_MESSAGE)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            session.begin_jump_from(message_id, quill::state::JumpOrigin::Outside);
            self.screen
                .connection
                .set_note_for(&self.screen.windows, chat_search_jump_note(session));
        }
        cx.notify();
    }
}
