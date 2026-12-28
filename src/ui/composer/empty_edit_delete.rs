//! Saving an edit with no text left: Telegram Desktop's delete box for that
//! message, with the edit still open behind it
//! (`HistoryWidget::saveEditMessage`).

use crate::ui::app::QuillApp;
use crate::ui::chat_ui_state::EditId;
use crate::ui::status_note::StatusNote;
use crate::ui::vanish::Deletion;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, Window};
use quill::composer::{ComposerEdit, DeleteConfirm};
use quill::lang::{keys, tr};

impl QuillApp {
    /// Open the delete box for the message `edit` left empty.
    pub(in crate::ui) fn ask_delete_emptied(
        &mut self,
        edit: ComposerEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A second Save while the box is up opens no second one.
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(edit_id) = self.chat_ui.edit_id() else {
            return;
        };
        let Some(session) = self.session() else {
            return;
        };
        // Scheduled, or out of the loaded part of the history (the window
        // moved far off): it is yours, as the edit of it was.
        let loaded = session
            .loaded_message(edit.chat_id, edit.message_id)
            .filter(|_| !edit.scheduled);
        let (outgoing, suggestion_waits) = if let Some(message) = loaded {
            // tdesktop `computeSuggestionActions`: a suggested post waiting
            // for an answer is left alone.
            let waits = message
                .extras
                .suggested_post
                .is_some_and(|post| post.can_be_approved || post.can_be_declined);
            (message.is_outgoing, waits)
        } else {
            (true, false)
        };
        if suggestion_waits {
            return;
        }
        let actions = session
            .messages
            .menu_actions
            .get(edit.chat_id, edit.message_id);
        if actions.is_some_and(|actions| !actions.can_be_deleted()) {
            self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_DELETE_MESSAGE)));
            cx.notify();
            return;
        }
        let saved = session.is_saved_messages(edit.chat_id);
        let can_revoke = !edit.scheduled
            && !saved
            && actions.map_or(outgoing, |actions| actions.can_be_deleted_for_all_users);
        let confirm = DeleteConfirm {
            chat_id: edit.chat_id,
            message_id: edit.message_id,
            revoke: can_revoke,
            can_revoke,
        };
        self.open_delete_dialog_for_edit(confirm, edit_id, window, cx);
    }

    /// The box was confirmed: delete the message. The edit stays until
    /// TDLib answers, so a refused delete loses nothing.
    pub(in crate::ui) fn delete_edited(
        &mut self,
        confirm: DeleteConfirm,
        asked_by: EditId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scheduled) = self
            .chat_ui
            .pending_edit()
            .filter(|_| self.chat_ui.edit_id() == Some(asked_by))
            .map(|edit| edit.scheduled)
        else {
            // The chat was switched under the box: nothing is deleted.
            self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_DELETE_MESSAGE)));
            cx.notify();
            return;
        };
        let Some(live) = self.live.as_mut() else {
            self.confirm_delete(confirm, cx);
            self.finish_edit_restore_draft(window, cx);
            return;
        };
        let sent = if scheduled {
            live.driver
                .delete_scheduled_message(confirm.chat_id, confirm.message_id)
        } else {
            live.driver.delete_edited_message(&confirm)
        };
        let note = match sent {
            Ok(request) => {
                live.driver.session.acks.expect(request);
                self.chat_ui.mark_edit_deleting(request);
                // The answer is the edit's: the dissolve waits only for
                // the message to leave.
                if !scheduled {
                    self.begin_vanish(confirm.chat_id, &[confirm.message_id], Deletion::Local);
                }
                StatusNote::silent(tr(keys::Q_CHAT_DELETING))
            }
            Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_DELETE_MESSAGE)),
        };
        self.set_note(note);
        cx.notify();
    }

    /// Frame upkeep: TDLib answered the delete an emptied edit asked for.
    pub(in crate::ui) fn settle_edit_delete(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.chat_ui.edit_deleting() else {
            return;
        };
        let scheduled = self
            .chat_ui
            .pending_edit()
            .filter(|edit| edit.scheduled)
            .map(|edit| (edit.chat_id, edit.message_id));
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let Some(answer) = live.driver.session.acks.take(request) else {
            return;
        };
        match answer {
            quill::state::Answer::Done => {
                if let Some((chat_id, message_id)) = scheduled {
                    live.driver
                        .session
                        .messages
                        .scheduled_messages
                        .rows
                        .retain(|m| m.chat_id != chat_id || m.id != message_id);
                }
                self.finish_edit_restore_draft(window, cx);
            }
            quill::state::Answer::Failed(reason) => {
                self.chat_ui.back_to_editing();
                // The edit goes on: typing belongs to it again.
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
                self.set_note(StatusNote::error(format!(
                    "{}: {reason}",
                    tr(keys::Q_CHAT_COULD_NOT_DELETE_MESSAGE)
                )));
            }
        }
        cx.notify();
    }

    /// The edit's delete is out: nothing else takes the composer until
    /// TDLib answers, so its failure is always said.
    pub(in crate::ui) fn refused_while_deleting(&mut self, cx: &mut Context<Self>) -> bool {
        let deleting = self.chat_ui.edit_deleting().is_some();
        if deleting {
            self.set_note(StatusNote::silent(tr(keys::Q_CHAT_DELETING)));
            cx.notify();
        }
        deleting
    }
}
