//! An edit whose chat the view left. It waits for that chat, typed text,
//! formatting and set-aside draft included, and comes back when the chat
//! shows again (tdesktop `History::setLocalEditDraft`). It belongs to its
//! account, so a log-out drops it.
//!
//! A Save waiting for its file is not kept here: it finishes on its own
//! (`ParkedSave`). A Save already sent is kept with its request, and the
//! answer settles it once the chat shows.
#![deny(clippy::indexing_slicing)]

use gpui_kit::{Context, Window};
use quill::composer::ComposerReplyTo;
use quill::composer::{EditRender, ReplacementProbe};
use quill::composer_doc::ComposerDoc;
use quill::ids::RequestId;
use quill::lang::{keys, tr};
use quill::state::Answer;

use crate::ui::app::QuillApp;
use crate::ui::chat_ui_state::{CoverPick, EditMode, EditStage, ImageDecode};
use crate::ui::composer_field::{doc_content, field_doc};
use crate::ui::status_note::StatusNote;

impl KeptEdit {
    /// The request of a Save that is still out.
    pub(in crate::ui) fn sending(&self) -> Option<RequestId> {
        match self.mode.stage {
            EditStage::Sending { request, .. } | EditStage::Deleting { request } => Some(request),
            EditStage::Editing | EditStage::ConfirmingCancel | EditStage::Waiting { .. } => None,
        }
    }
}

pub(in crate::ui) struct KeptEdit {
    mode: EditMode,
    /// The field as it was left.
    field: ComposerDoc,
}

impl QuillApp {
    /// Frame upkeep: a Save that was sent before its chat was left gets its
    /// answer here, whichever account asked. Saved with nothing changed
    /// since, the edit is over; refused, it says so and waits to be fixed.
    pub(in crate::ui) fn settle_kept_edits(&mut self, cx: &mut Context<Self>) {
        for (slot, request) in self.composer_sends.kept_edits_sending() {
            let Some(answer) = self
                .client_of(&slot.account)
                .and_then(|live| live.driver.session.acks.take(request))
            else {
                continue;
            };
            let Some(mut kept) = self.composer_sends.take_kept_edit(&slot) else {
                continue;
            };
            let deleting = matches!(kept.mode.stage, EditStage::Deleting { .. });
            let keep = match answer {
                // Deleted: nothing is left to edit.
                Answer::Done if deleting => false,
                Answer::Done => {
                    let changed = kept.mode.changed_since_sent(&kept.field.to_markup());
                    if changed {
                        kept.mode.go_on_after_save();
                    }
                    changed
                }
                Answer::Failed(reason) => {
                    kept.mode.stage = EditStage::Editing;
                    let what = if deleting {
                        keys::Q_CHAT_COULD_NOT_DELETE_MESSAGE
                    } else {
                        keys::Q_CHAT_COULD_NOT_EDIT_MESSAGE
                    };
                    let line = format!("{}: {reason}", tr(what));
                    // A background account's refusal waits in its own
                    // notes until that account is shown, as a parked Save's.
                    let on_screen = self
                        .live
                        .as_ref()
                        .is_none_or(|live| live.driver.session.account == slot.account);
                    if on_screen {
                        self.set_note(StatusNote::error(line));
                    } else if let Some(live) = self.client_of(&slot.account) {
                        live.driver.session.messages.save_failed_note.push(line);
                    }
                    true
                }
            };
            if keep {
                self.composer_sends.keep_edit(slot, kept);
            }
            cx.notify();
        }
    }

    /// Set `mode` aside for its slot. The field still holds what was typed.
    pub(in crate::ui) fn keep_edit(&mut self, mut mode: EditMode, cx: &mut Context<Self>) {
        let Some(slot) = mode.slot.clone() else {
            return;
        };
        if mode.stage == EditStage::ConfirmingCancel {
            mode.stage = EditStage::Editing;
        }
        // Work under way for the edit answers to the view in place, which
        // is another chat's now: it ends here. A file still being read is
        // read again on return.
        mode.cover_pick = CoverPick::Idle;
        mode.image_decode = ImageDecode::Idle;
        mode.edit.media_edit.render = EditRender::Idle;
        if let Some(replacement) = mode.edit.media_edit.replacement.as_mut()
            && matches!(replacement.probe, ReplacementProbe::Probing { .. })
        {
            replacement.probe = ReplacementProbe::Staged;
        }
        let field = field_doc(self.composer.read(cx));
        self.composer_sends
            .keep_edit(slot, KeptEdit { mode, field });
    }

    /// Bring back the edit kept for the open slot. `false` when there is
    /// none, or its message is gone.
    pub(in crate::ui) fn resume_kept_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.chat_ui_is_current() {
            return false;
        }
        let Some(slot) = self.send_slot() else {
            return false;
        };
        let Some(KeptEdit { mut mode, field }) = self.composer_sends.take_kept_edit(&slot) else {
            return false;
        };
        let gone = self
            .session()
            .is_some_and(|session| session.edit_target_gone(&mode.edit));
        if gone {
            if let EditStage::Sending { request, .. } | EditStage::Deleting { request } = mode.stage
                && let Some(session) = self.session_mut()
            {
                session.acks.forget(request);
            }
            return false;
        }
        // The slot's draft may have moved on meanwhile (another device), or
        // been cleared there. Leaving saved the stash as the draft, so what
        // the session holds now is the draft under the edit.
        let chat_id = mode.edit.chat_id;
        let topic = slot.draft.topic;
        let moved_on = self.session().filter(|session| {
            self.live.is_some()
                && session.accepts_composer_draft(chat_id, topic)
                && !session.draft_is_dirty(chat_id, topic)
        });
        if let Some(session) = moved_on {
            let draft = session.draft_for(chat_id, topic);
            mode.stashed_draft = draft
                .map(|draft| draft.text().to_string())
                .unwrap_or_default();
            mode.stashed_reply =
                draft.and_then(|draft| ComposerReplyTo::from_draft(chat_id, draft));
        }
        self.chat_ui.resume_edit(mode);
        self.refresh_edit_from_message();
        let content = doc_content(&field);
        self.composer_ui.echo.drop_revert();
        self.composer.update(cx, |input, cx| {
            input.set_value(content, window, cx);
            let end = input.value().len();
            input.set_selected_range(end..end, cx);
        });
        self.probe_edit_replacement(cx);
        cx.notify();
        true
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "kept_edit_tests.rs"]
mod tests;
