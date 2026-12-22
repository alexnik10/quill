//! Methods moved out of `composer.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::chat_ui_state::EditStage;
use crate::ui::status_note::StatusNote;
use crate::ui::vanish::Deletion;
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    /// Phase 3.2: `inlineKeyboardButtonTypeCopyText` — copy to the clipboard.
    pub(in crate::ui) fn copy_inline_text(&mut self, text: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.set_note(StatusNote::info(tr(keys::TEXT_COPIED)));
        cx.notify();
    }

    /// B5: tdesktop `EditCaptionBox` "Replace attachment": open the file
    /// dialog (all platforms) for one replacement file. `QUILL_EDIT_REPLACE`
    /// skips the dialog for live testing; the offline demo uses its fixture.
    pub(in crate::ui) fn pick_edit_replacement(&mut self, cx: &mut Context<Self>) {
        let preset = std::env::var_os("QUILL_EDIT_REPLACE")
            .map(PathBuf::from)
            .or_else(|| {
                (self.live.is_none() && self.demo_session.is_some())
                    .then(|| demo_media_allowlist().join("demo-thumb.png"))
            });
        if let Some(path) = preset {
            self.set_edit_replacement(&path, cx);
            return;
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr(keys::Q_CHAT_CHOOSE_FILE).into()),
        });
        // The file is for the edit that asked; once it is cancelled or
        // another one started, the answer is dropped.
        let asked_edit = self.chat_ui.edit_id();
        self.spawn_scoped(cx, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.first().cloned()
            {
                let _ = this.update(cx, |this, cx| {
                    if asked_edit.is_some() && this.chat_ui.edit_id() == asked_edit {
                        this.set_edit_replacement(&path, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// B5: validate a file against tdesktop's replacement rules and stage it.
    pub(in crate::ui) fn set_edit_replacement(
        &mut self,
        path: &std::path::Path,
        cx: &mut Context<Self>,
    ) {
        let as_file = self.chat_ui.edit_replace_as_file();
        self.stage_edit_replacement(path, as_file, cx);
    }

    /// Stage `path` as the edit's replacement, as a document when `as_file`.
    fn stage_edit_replacement(
        &mut self,
        path: &std::path::Path,
        as_file: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.screen.chat_ui.pending_edit_mut() else {
            return;
        };
        match edit.replacement_for(path, as_file) {
            Ok(replacement) => {
                self.screen.connection.set_note_for(
                    &self.screen.windows,
                    StatusNote::silent(tr_with(
                        keys::Q_CHAT_REPLACING_ATTACHMENT_WITH,
                        &[("file_name", &replacement.file_name.to_string())],
                    )),
                );
                // The same file (the "as a document" box) keeps what was done
                // to it; a different one starts without the video editor's
                // edits and the cover.
                let mut replacement = replacement;
                if let Some(old) = edit
                    .media_edit
                    .replacement
                    .as_ref()
                    .filter(|old| old.path == replacement.path)
                {
                    replacement.cover = old.cover.clone();
                    replacement.video_extras = old.video_extras.clone();
                    if old.kind == replacement.kind {
                        replacement.probe = old.probe.clone();
                    }
                }
                edit.media_edit.replacement = Some(replacement);
                self.probe_edit_replacement(cx);
            }
            Err(note) => self.set_note(StatusNote::error(note)),
        }
        cx.notify();
    }

    /// Probe the staged replacement video in the background when it is
    /// `Probing`. The answer is applied only to the same file still
    /// staged; a failed probe drops the replacement with the reason, so
    /// Save never waits for good.
    pub(in crate::ui) fn probe_edit_replacement(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self
            .chat_ui
            .pending_edit()
            .and_then(|edit| edit.media_edit.replacement.as_ref())
            .filter(|rep| matches!(rep.probe, quill::composer::ReplacementProbe::Staged))
            .map(|rep| rep.path.clone())
        else {
            return;
        };
        let probe = cx.background_executor().spawn({
            let path = path.clone();
            async move { quill::video::probe_local_video(&path) }
        });
        let token = quill::composer::RenderToken::new();
        let task = self.spawn_scoped(cx, {
            let token = token.clone();
            async move |this, cx| {
                let result = probe.await;
                let _ = this.update(cx, |this, cx| {
                    this.finish_edit_replacement_probe(&path, &token, result, cx)
                });
            }
        });
        if let Some(replacement) = self
            .chat_ui
            .pending_edit_mut()
            .and_then(|edit| edit.media_edit.replacement.as_mut())
        {
            replacement.probe = quill::composer::ReplacementProbe::Probing {
                job: quill::composer::RenderJob::new(token, task),
            };
        }
    }

    pub(in crate::ui) fn finish_edit_replacement_probe(
        &mut self,
        path: &std::path::Path,
        token: &quill::composer::RenderToken,
        result: Result<quill::video::VideoProbe, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.chat_ui.pending_edit_mut() else {
            return;
        };
        let Some(replacement) = edit
            .media_edit
            .replacement
            .as_mut()
            .filter(|rep| rep.path == path && rep.probe.waits_for(token))
        else {
            return;
        };
        match result {
            Ok(probe) => replacement.probe = quill::composer::ReplacementProbe::Ready(probe),
            Err(reason) => {
                edit.media_edit.replacement = None;
                self.set_note(StatusNote::error(reason));
            }
        }
        cx.notify();
    }

    /// B5: drop the staged replacement and keep the original media.
    pub(in crate::ui) fn clear_edit_replacement(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.chat_ui.pending_edit_mut() {
            edit.media_edit.replacement = None;
        }
        self.set_note(StatusNote::silent(tr(keys::Q_CHAT_REPLACEMENT_CLEARED)));
        cx.notify();
    }

    /// B5: tdesktop's "Send as a document" checkbox on the replacement.
    pub(in crate::ui) fn toggle_edit_replace_as_file(&mut self, cx: &mut Context<Self>) {
        let next = !self.chat_ui.edit_replace_as_file();
        let path = self
            .chat_ui
            .pending_edit()
            .and_then(|e| e.media_edit.replacement.as_ref())
            .map(|r| r.path.clone());
        if let Some(path) = path {
            self.stage_edit_replacement(&path, next, cx);
        }
    }

    pub(in crate::ui) fn toggle_edit_replace_spoiler(&mut self, cx: &mut Context<Self>) {
        if let Some(replacement) = self
            .chat_ui
            .pending_edit_mut()
            .and_then(|e| e.media_edit.replacement.as_mut())
        {
            replacement.spoiler.toggle();
            cx.notify();
        }
    }

    pub(in crate::ui) fn begin_reply_to(
        &mut self,
        reply: ComposerReplyTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_ui.is_editing() {
            self.clear_edit(window, cx);
        }
        self.chat_ui.set_reply(Some(reply));
        self.note_open_draft(true, cx);
        self.composer
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Up in the composer: start editing the last own message when the
    /// composer is focused and empty and nothing else uses the key.
    pub(in crate::ui) fn try_edit_last_message(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.composer.read(cx).focus_handle(cx).is_focused(window)
            || !self.composer.read(cx).value().is_empty()
            || self.chat_ui.is_editing()
            // tdesktop: `_replyTo` keeps Up for scrolling.
            || self.chat_ui.has_reply()
            || !self.pending_attachments().is_empty()
            || self.chat_ui.command_menu.is_open()
            || !self.mention_menu_items(cx).is_empty()
        {
            return false;
        }
        // tdesktop `canWriteMessage()`.
        let Some(edit) = self.session().and_then(|s| {
            let chat = s.open_chat_id()?;
            s.chats.get(&chat.0)?.can_post().then_some(())?;
            s.last_editable_message(chat)
        }) else {
            return false;
        };
        self.begin_edit(edit, window, cx);
        true
    }

    pub(in crate::ui) fn begin_edit(
        &mut self,
        edit: ComposerEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The field starts from the live message. Not loaded yet: refuse, so
        // a submit can never blank the message with an empty field, and say
        // so with tdesktop's `lng_edit_error` toast.
        let Some(original) = self
            .session()
            .and_then(|session| session.edit_target_text(&edit))
        else {
            self.set_status_note(StatusNote::error(tr(keys::EDIT_ERROR)), cx);
            return;
        };
        // A tray the user built is not thrown away: tdesktop has no tray to
        // lose (its files wait in a box of their own), so the edit waits
        // until the files are sent or removed.
        if !self.pending_attachments().is_empty() {
            self.set_status_note(
                StatusNote::info(tr(keys::Q_CHAT_SEND_OR_REMOVE_THE_ATTACHMENTS_BEFORE)),
                cx,
            );
            return;
        }
        // Switching from one edit to another: the first edit's text is not the
        // draft, so put the real draft and reply back before they are stashed.
        if self.chat_ui.is_editing() {
            self.finish_edit_restore_draft(window, cx);
        }
        let current = self.composer_markup(cx);
        // Flush while the reply is still set so a reply-only draft is not wiped.
        self.note_open_draft(false, cx);
        let reply = self.chat_ui.take_reply();
        let (edit, field, saved, stashed) =
            begin_edit_keeping_reply(current, edit, original, reply);
        self.chat_ui.enter_edit(edit, saved, stashed);
        self.set_composer_markup(&field, window, cx);
        self.composer.update(cx, |input, cx| {
            let end = input.value().len();
            input.set_selected_range(end..end, cx);
            input.focus(window, cx);
        });
        let field = self.composer.read(cx).value().to_string();
        self.sync_composer_typing(&field);
        // The `/` menu is off while a message is edited.
        self.sync_command_menu(cx);
        cx.notify();
    }

    /// Leave edit mode, returning the edit and the stashed draft and reply.
    fn leave_edit_mode(&mut self) -> (Option<ComposerEdit>, String, Option<ComposerReplyTo>) {
        match self.chat_ui.leave_edit() {
            Some(mode) => {
                if let EditStage::Sending(request) = mode.stage
                    && let Some(live) = self.live.as_mut()
                {
                    live.driver.session.acks.forget(request);
                }
                (Some(mode.edit), mode.stashed_draft, mode.stashed_reply)
            }
            None => (None, String::new(), None),
        }
    }

    pub(in crate::ui) fn clear_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // tdesktop cancelEditMessage → applyDraft(): restore normal draft.
        let (edit, saved, stashed) = self.leave_edit_mode();
        let (_, restored) = cancel_edit_draft(edit, saved);
        let (restored, reply) = cancel_edit_keeping_reply(restored, stashed);
        self.chat_ui.set_reply(reply);
        self.set_composer_markup(&restored, window, cx);
        let restored = self.composer.read(cx).value().to_string();
        self.sync_composer_typing(&restored);
        self.sync_command_menu(cx);
        self.set_note(StatusNote::silent(tr(keys::Q_CHAT_EDIT_CANCELLED)));
        cx.notify();
    }

    pub(in crate::ui) fn finish_edit_restore_draft(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (_, saved, reply) = self.leave_edit_mode();
        self.chat_ui.set_reply(reply);
        self.set_composer_markup(&saved, window, cx);
    }

    pub(in crate::ui) fn submit_edit(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.chat_ui.pending_edit().cloned() else {
            return;
        };
        // Sent already: the answer decides, a second Enter sends nothing.
        if self.chat_ui.edit_sending().is_some() {
            return;
        }
        if self
            .session()
            .is_some_and(|session| session.edit_target_gone(&edit))
        {
            self.clear_edit(window, cx);
            return;
        }
        // The replacement video is still being probed: Save goes when the
        // probe answers (or the replacement is dropped).
        if edit
            .media_edit
            .replacement
            .as_ref()
            .is_some_and(|rep| rep.probe.is_pending())
        {
            self.set_note(StatusNote::silent(tr(keys::Q_CHAT_PREPARING_THE_VIDEO)));
            cx.notify();
            return;
        }
        // A media message still being sent keeps the new caption until
        // it has its real id (tdesktop edits the local item).
        let pending = self.session().is_some_and(|s| {
            s.loaded_message(edit.chat_id, edit.message_id)
                .is_some_and(|m| m.pending())
        });
        if let Some(live) = self.live.as_mut() {
            let driver = &mut live.driver;
            let result = if pending {
                driver.edit_pending_caption(&edit, &text).map(|()| None)
            } else {
                driver.edit_snapshot(&edit, &text).map(Some)
            };
            match result {
                Ok(request) => {
                    match request {
                        // The edit stays open until TDLib answers: a later
                        // error (an old message, one deleted by the other
                        // side) must not lose the edited text.
                        Some(request) => {
                            driver.session.acks.expect(request);
                            self.chat_ui.mark_edit_sending(request);
                        }
                        None => self.finish_edit_restore_draft(window, cx),
                    }
                    self.set_note(
                        self.send_started_note(
                            ComposerScheduling::None,
                            tr(keys::Q_CHAT_SAVING_EDIT),
                        ),
                    );
                }
                Err(quill::connect::ConnectSendError::TextTooLong { limit }) => {
                    // R8: tdesktop `lng_edit_limit_reached` — the edit stays
                    // open so the text can be shortened.
                    let over = quill::text_split::units_over_limit(&text, limit);
                    self.set_note(StatusNote::info(tr_with(
                        keys::Q_CHAT_MESSAGE_TOO_LONG_MAX_CHARACTERS,
                        &[("limit", &limit.to_string()), ("over", &over.to_string())],
                    )));
                }
                Err(_) => {
                    self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_EDIT_MESSAGE)));
                }
            }
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            self.apply_demo_edit(&edit, text.trim());
            self.finish_edit_restore_draft(window, cx);
            self.set_note(StatusNote::silent(tr(
                keys::Q_CHAT_DEMO_EDIT_APPLIED_LOCALLY_NO,
            )));
            cx.notify();
        }
    }

    /// Frame upkeep: an edit that was sent leaves edit mode on TDLib's
    /// answer (the draft comes back), or returns to editing when the answer
    /// is an error (its note already shows). Runs for each window with its
    /// own `ChatUi` in place.
    pub(in crate::ui) fn settle_edit_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self.chat_ui.edit_sending() else {
            return;
        };
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if let Some(answer) = live.driver.session.acks.take(request) {
            self.apply_edit_answer(&answer, window, cx);
        }
    }

    /// TDLib answered the edit that was sent: leave edit mode and bring the
    /// draft back, or go on editing after an error.
    pub(in crate::ui) fn apply_edit_answer(
        &mut self,
        answer: &quill::state::Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_ui.edit_sending().is_none() {
            return;
        }
        match answer {
            quill::state::Answer::Done => self.finish_edit_restore_draft(window, cx),
            quill::state::Answer::Failed(_) => self.chat_ui.back_to_editing(),
        }
        cx.notify();
    }

    /// R8: the runtime `message_text_length_max` (TDLib's compiled default
    /// before the first `updateOption`, and in demo mode).
    pub(in crate::ui) fn text_length_limit(&self) -> i32 {
        self.live
            .as_ref()
            .map(|live| live.driver.session.messages.message_text_length_max)
            .unwrap_or(4096)
    }

    /// The delete the user confirmed in the box: `confirm` is what the box
    /// showed, not whatever is selected now.
    pub(in crate::ui) fn confirm_delete(
        &mut self,
        confirm: quill::composer::DeleteConfirm,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.delete_confirmed(&confirm);
            // The message dissolves only once the delete went out: a refused
            // send leaves it on screen, and so does a refused delete.
            if let Ok(request) = result.as_ref().copied()
                && self.begin_vanish(
                    confirm.chat_id,
                    &[confirm.message_id],
                    Deletion::Sent(request),
                )
                && let Some(live) = self.live.as_mut()
            {
                live.driver.session.acks.expect(request);
            }
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_CHAT_DELETING)),
                Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_DELETE_MESSAGE)),
            });
        } else if self.demo_session.is_some() {
            self.begin_vanish(confirm.chat_id, &[confirm.message_id], Deletion::Local);
            self.apply_demo_delete(confirm.chat_id, confirm.message_id);
            self.set_note(StatusNote::silent(tr(
                keys::Q_CHAT_DEMO_DELETE_APPLIED_LOCALLY_NO,
            )));
        }
        cx.notify();
    }

    pub(in crate::ui) fn clear_reply(&mut self, cx: &mut Context<Self>) {
        // tdesktop FieldHeader Escape / replyCancelled: header only — keep typed text.
        let kept = cancel_reply_draft(self.chat_ui.take_reply(), String::new()).0;
        self.chat_ui.set_reply(kept);
        self.note_open_draft(true, cx);
        self.set_note(StatusNote::silent(tr(keys::Q_CHAT_REPLY_CANCELLED)));
        cx.notify();
    }

    /// Sticker/GIF/voice sends consume the composer reply. Drop it from the UI
    /// and from the stored draft, and keep any unsent text.
    pub(in crate::ui) fn consume_sent_reply(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        // Its quote picker goes with it (`ChatUi::set_reply`): a later
        // reply to the same message does not open it again.
        self.chat_ui.set_reply(None);
        if self.chat_ui.is_editing() {
            self.chat_ui.drop_stashed_reply();
            return;
        }
        let (content, _) = self.composer_draft_parts(chat_id, cx);
        let topic = self.open_draft_topic(chat_id);
        self.save_chat_draft(chat_id, topic, content, None, false, cx);
    }
}
