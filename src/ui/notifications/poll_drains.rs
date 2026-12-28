//! The poll's drains: answers that landed in the session and now show or
//! start something (a box, a viewer, a browser page, the clipboard, a status
//! note). The poll runs them only while Quill is unlocked; while locked they
//! stay where they landed and run at the first pass after the unlock
//! (docs/decisions/lock-is-a-render-state.md, "What runs while locked").
//! A step added here waits for the unlock by itself; one added to
//! `poll_live` outside its gate must be listed in scripts/lock-surfaces.txt
//! (`scripts/lock_surfaces.py`).
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};

impl QuillApp {
    /// Each window in `failed` gets "Couldn't jump to that date" in its own
    /// toast host. True when a note was set.
    pub(crate) fn say_date_jumps_failed(&mut self, failed: Vec<Option<ChatId>>) -> bool {
        let any = !failed.is_empty();
        for window in failed {
            self.as_asked_by(window, |this| {
                this.set_note(StatusNote::error(tr(keys::Q_MISC_COULD_NOT_JUMP_TO_THAT)));
            });
        }
        any
    }

    /// Drain what the last ingest left for the UI. Returns whether anything
    /// was drained (the poll redraws at once).
    pub(super) fn poll_drains(&mut self, cx: &mut Context<Self>) -> bool {
        let mut progressed = self.drain_twofa_step();
        if self.drain_oauth(cx) {
            progressed = true;
        }
        if let Some(result) = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.messages.forwards.take_result())
        {
            self.present_forward_answer(result, cx);
            progressed = true;
        }
        if let Some(live) = self.live.as_mut() {
            live.driver.pump_psa_labels();
            live.driver.pump_wanted_full_infos();
        }
        // M1: a `messageLink` response lands here (`getMessageLink`) —
        // copy the link to the clipboard, exactly like tdesktop's "Copy
        // Message Link".
        if let Some(answer) = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.messages.message_link.take())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(answer.link));
            // Telegram Desktop `CopyPostLink`: a public link says so; a
            // private one warns that only members can open it.
            self.set_note(StatusNote::info(quill::message_menu::link_copied_note(
                answer.is_public,
            )));
            progressed = true;
        }
        // Batch 7: keep a translated chat's translations coming, and
        // Saved Messages' sublists and tags loaded, in every window.
        if self.poll_every_window(cx) {
            progressed = true;
        }
        // `parity:platform-deep-links`: drive the launch-link flow —
        // `getDeepLinkInfo` once auth is Ready, then follow-ups / dialog /
        // deferred chat open from each terminal session state.
        self.pump_deep_link(cx);
        // A sticker the set box waits on lands (or fails) with its download.
        if self.settle_sticker_pick_download(cx) {
            progressed = true;
        }
        // A box that sent its request closes on the answer (`box_submits`).
        self.settle_box_submits(cx);
        // M1 fix-up: a "Share link" gated off by
        // `messageProperties.can_get_link` (or a failed `getMessageLink`)
        // and a failed `resendMessages` surface here instead of silently
        // doing nothing.
        for err in self
            .live
            .as_mut()
            .map(|live| live.driver.session.messages.message_link_error.take_all())
            .unwrap_or_default()
        {
            self.set_note(StatusNote::error(err));
            progressed = true;
        }
        // Message widgets: their bots' answers and public data polls.
        let answers = self
            .live
            .as_mut()
            .map(|live| live.driver.take_widget_answers())
            .unwrap_or_default();
        if !answers.is_empty() {
            self.land_widget_answers(answers, cx);
            progressed = true;
        }
        // A refused delete ends the delete animation waiting for it.
        self.settle_vanishing(cx);
        // B7: a basic group became a supergroup: leave the old chat.
        if self.pump_chat_upgrades(cx) {
            progressed = true;
        }
        // B10: open a profile photo gallery that was waiting for its list.
        if self.pump_profile_gallery(cx) {
            progressed = true;
        }
        // Slice CL1: a refused chat-list action (`toggleChatIsPinned`,
        // `toggleChatIsMarkedAsUnread`, `deleteChatHistory`) surfaces
        // here instead of silently doing nothing.
        for err in self
            .live
            .as_mut()
            .map(|live| live.driver.session.chats_state.chat_action_error.take_all())
            .unwrap_or_default()
        {
            self.set_note(StatusNote::error(err));
            progressed = true;
        }
        // A date lookup that failed says so in the window that asked.
        let failed = self
            .live
            .as_mut()
            .map(|live| live.driver.session.take_failed_date_jumps())
            .unwrap_or_default();
        if self.say_date_jumps_failed(failed) {
            progressed = true;
        }
        if self.drain_replies_blocked() {
            progressed = true;
        }
        // MED2 fix-up: a refused `recognizeSpeech` surfaces in the status
        // note instead of silently doing nothing after
        // "transcription requested".
        for err in self
            .live
            .as_mut()
            .map(|live| {
                live.driver
                    .session
                    .messages
                    .recognize_speech_error
                    .take_all()
            })
            .unwrap_or_default()
        {
            self.set_note(StatusNote::error(err));
            progressed = true;
        }
        // Slice msg-richtext-ai-tools: a failed AI request surfaces in
        // the status note instead of silently doing nothing after "AI
        // working…".
        for err in self
            .live
            .as_mut()
            .map(|live| live.driver.session.messages.ai_error.take_all())
            .unwrap_or_default()
        {
            self.set_note(StatusNote::error(err));
            progressed = true;
        }
        for err in self
            .live
            .as_mut()
            .map(|live| live.driver.session.messages.resend_error.take_all())
            .unwrap_or_default()
        {
            self.set_note(StatusNote::error(err));
            progressed = true;
        }
        // TDLib 1.8.68 community management (rename / photo /
        // permissions / delete) refused.
        for err in self
            .live
            .as_mut()
            .map(|live| live.driver.session.groups.community_error.take_all())
            .unwrap_or_default()
        {
            self.set_note(StatusNote::error(err));
            progressed = true;
        }
        // Slice G1 fix-up: an invite-link mutation (create/edit/revoke/
        // replace-primary) failed — the loaded list is kept, so the
        // error surfaces here instead of wiping the panel.
        for err in self
            .live
            .as_mut()
            .map(|live| live.driver.session.groups.invite_link_error.take_all())
            .unwrap_or_default()
        {
            self.set_note(StatusNote::error(err));
            progressed = true;
        }
        // Ban / delete-all / report-spam from the delete box, and "Save to
        // Profile": their outcome lands in the status note.
        for note in self
            .live
            .as_mut()
            .map(|live| {
                let messages = &mut live.driver.session.messages;
                let mut notes = messages.message_action_note.take_all();
                notes.extend(messages.save_failed_note.take_all());
                notes
            })
            .unwrap_or_default()
        {
            self.set_note(StatusNote::info(note));
            progressed = true;
        }
        // The transfer-ownership dialog: a finished transfer closes it
        // (and leaves, for "appoint and leave").
        if self.finish_ownership_transfer_ui(cx) {
            progressed = true;
        }
        // The sticker set box: an edit's toast, refresh, or the set's end.
        if self.sticker_set_box_tick(cx) {
            progressed = true;
        }
        // Slice CL3: a `reportChat` outcome arrived — surface it in the
        // status bar alongside the other async error drains.
        if let Some(note) = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.chats_state.report_chat_outcome.take())
        {
            self.set_note(StatusNote::info(note));
            progressed = true;
        }
        // Slice G1 fix-up: a membership change made the member lists and
        // the administrators `Stale`: the ones on screen ask again, so
        // they show the new membership instead of sticking on "Loading
        // members…". A list nobody shows stays `Stale` until it is shown.
        if self.member_dialog_is_stale() {
            self.refresh_shown_member_dialog(cx);
            progressed = true;
        }
        self.inline_members_refresh_stale(cx);
        // The Administrators lists that went stale ask again: they are
        // fetched only on open, and would otherwise draw "Loading" forever.
        if let Some(live) = self.live.as_mut() {
            for chat in live.driver.session.groups.stale_admin_chats() {
                if let Ok(Some(_)) = live.driver.fetch_chat_administrators(ChatId(chat)) {
                    progressed = true;
                }
            }
        }
        // Phase 3.2: bot answers to inline keyboard callback presses.
        let callback_answers = self
            .live
            .as_mut()
            .map(|live| std::mem::take(&mut live.driver.session.bots.callback_answers))
            .unwrap_or_default();
        for quill::state::CallbackAnswer { answer, chat } in callback_answers {
            // A URL in it opens as a link clicked where the button was.
            let asker = chat.and_then(|chat| self.window_showing(chat));
            self.as_asked_by(asker, |this| this.present_callback_answer(answer, cx));
            progressed = true;
        }
        // B1: `getLoginUrlInfo` / `getLoginUrl` answers to login-URL button
        // presses. The button's request context (kept in the session while
        // the request was in flight) backs the confirmation dialog and the
        // error degrade.
        let login_url = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.bots.login_url.take_answer());
        if let Some((info, request)) = login_url {
            // Its consent box and its link belong to the window showing
            // the button's chat, not to the main window this poll runs in.
            let asker = self.window_showing(request.chat_id);
            self.as_asked_by(asker, |this| {
                this.present_login_url_info(info, Some(request), cx)
            });
            progressed = true;
        }
        // A saved sticker-set change that did not go through: said once.
        if self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.stickers.manager.take_failure())
            .is_some()
        {
            self.set_note(StatusNote::error(tr(
                keys::Q_MEDIA_COULDNT_UPDATE_STICKERS_TRY_AGAIN,
            )));
            progressed = true;
        }
        // Slice P1: a `paymentResult` verification URL — the provider's
        // page the buyer must complete (schema:4740).
        if let Some(step) = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.payments.verification_url.take())
        {
            self.open_payment_verification(&step, cx);
            progressed = true;
        }
        // Slice P1 fix-up: a failed `getPaymentReceipt` surfaces in the
        // status bar — the receipt dialog never opens, and `payment_note`
        // only renders inside the checkout dialog.
        if let Some(err) = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.payments.receipt_error.take())
        {
            self.set_note(StatusNote::error(err));
            progressed = true;
        }
        let notices = self
            .live
            .as_mut()
            .map(|live| std::mem::take(&mut live.driver.session.payments.notices))
            .unwrap_or_default();
        for notice in notices {
            self.set_note(match notice.kind {
                quill::state::NoticeKind::Info => StatusNote::info(notice.text),
                quill::state::NoticeKind::Error => StatusNote::error(notice.text),
            });
            progressed = true;
        }
        if let Some(note) = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.payments.unlocked_notice.take())
        {
            self.set_note(StatusNote::info(note));
            progressed = true;
        }
        for notice in self
            .live
            .as_mut()
            .map(|live| {
                live.driver
                    .session
                    .messages
                    .send_permission_error
                    .take_all()
            })
            .unwrap_or_default()
        {
            self.set_note(StatusNote::error(notice));
            progressed = true;
        }
        for notice in self
            .live
            .as_mut()
            .map(|live| live.driver.session.messages.flood_notice.take_all())
            .unwrap_or_default()
        {
            self.set_note(StatusNote::error(notice));
            progressed = true;
        }
        // TDLib refused the `logOut`: the account stays signed in.
        if let Some(err) = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.take_logout_refusal())
        {
            self.set_note(StatusNote::error(crate::ui::user_error::user_error_for(
                quill::lang::keys::Q_NOTES_FAILED_LOG_OUT,
                &err,
            )));
            progressed = true;
        }
        self.poll_folder_new_chats();
        self.prune_drop_topic();
        if self.settle_folder_share(cx)
            | self.settle_recommended_adds(cx)
            | self.settle_folder_deletes(cx)
            | self.settle_add_contact(cx)
            | self.drain_new_contact(cx)
            | self.settle_edit_contact(cx)
            | self.drive_folder_invite(cx)
            | self.drain_folder_limit(cx)
            | self.drain_chat_look(cx)
            | self.drain_peer_color(cx)
            | self.drain_wanted_reactor_tab(cx)
            | self.drain_wallpaper_preview(cx)
            | self.drain_chat_appearance(cx)
            | self.drain_earn(cx)
            | self.drain_public_link_freed(cx)
            | self.drain_show_or_premium(cx)
            | self.drain_language(cx)
            | self.drain_bot_create(cx)
            | self.drain_peer_qr(cx)
            | self.drain_story_stealth(cx)
            | self.drain_communities(cx)
            | self.drain_newsfeed(cx)
            | self.drain_new_chat_done(cx)
            | self.drain_statistics_theme(cx)
            | self.drain_search_initial_selection(cx)
        {
            progressed = true;
        }
        progressed
    }
}
