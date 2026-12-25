//! Starting a round video and sending a finished recording.
//!
//! Finishing a recording takes time off the UI thread (ffmpeg ends the
//! file, the Opus encoder is joined), and the user can open another chat
//! meanwhile. The chat, reply target and caption are therefore fixed when
//! Send is tapped ([`SendTarget`]) and travel with the background job: the
//! recording goes to the chat, topic and thread it was sent from, never to
//! whichever is open when the file is ready.
#![deny(clippy::indexing_slicing)]

use super::account_job::StartedOn;
use super::app::QuillApp;
use super::composer_sends::SendSlot;
use super::composer_state::Reservation;
use super::recording_state::{CaptureFor, CaptureMedia, StartId};
use super::status_note::StatusNote;
use gpui_kit::*;
use quill::composer::{AttachmentKind, ComposerAttachment, ComposerReplyTo};
use quill::ids::{ChatId, RequestId};
use quill::lang::{keys, tr};
use quill::telegram::SendReply;
use quill::video::{VideoNoteCapture, VideoNoteDraft};
use quill::voice::{VoiceCapture, VoiceDraft};

/// Where a recording goes, fixed when Send is tapped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SendTarget {
    /// Chat ids are the account's own: the recording goes out only while
    /// the screen it was fixed on is current, never through the account
    /// switched to.
    account: StartedOn,
    chat_id: ChatId,
    /// The composer slot (account, chat and topic) the recording consumed:
    /// its draft clear is registered here, whichever chat is open when the
    /// file is ready.
    slot: SendSlot,
    /// The topic and thread inside the chat, fixed at the tap too.
    place: quill::connect::SendPlace,
    reply: Option<ComposerReplyTo>,
    caption: String,
    /// The draft clear held for this recording from the tap until its send
    /// goes out or is given up (`settle_claim`).
    claim: Option<Reservation>,
}

impl SendTarget {
    pub(super) fn new(
        account: StartedOn,
        chat_id: ChatId,
        slot: SendSlot,
        reply: Option<ComposerReplyTo>,
        caption: &str,
    ) -> Self {
        Self {
            account,
            chat_id,
            slot,
            place: Default::default(),
            reply,
            caption: caption.trim().to_owned(),
            claim: None,
        }
    }

    /// The target with the claim its tap made on the slot's draft clear.
    fn claiming(mut self, claim: Reservation) -> Self {
        self.claim = Some(claim);
        self
    }

    /// The topic and thread of the chat the send goes to.
    fn at(mut self, place: quill::connect::SendPlace) -> Self {
        self.place = place;
        self
    }

    /// The reply of the request: the pending reply when it belongs to the
    /// target chat.
    fn reply_to(&self) -> Option<SendReply> {
        self.reply.as_ref()?.send_target(self.chat_id)
    }

    /// The composer on screen is the target's own slot (chat and topic), so
    /// it holds its reply, draft and caption.
    fn is_open(&self, open: Option<&SendSlot>) -> bool {
        open == Some(&self.slot)
    }

    /// What a failed send puts back into the composer: only into the
    /// target chat's own composer, and only into a part the user has not
    /// touched since Send (text typed or a reply picked meanwhile stays).
    fn restore_plan(
        &self,
        open: Option<&SendSlot>,
        composer_text: &str,
        reply: Option<&ComposerReplyTo>,
    ) -> Restore {
        if !self.is_open(open) {
            return Restore::default();
        }
        Restore {
            caption: !self.caption.is_empty() && composer_text.trim().is_empty(),
            reply: self.reply.is_some() && reply.is_none(),
        }
    }
}

/// Which parts of a failed send go back into the composer.
#[derive(Debug, Default, PartialEq, Eq)]
struct Restore {
    caption: bool,
    reply: bool,
}

impl QuillApp {
    /// The conversation the recording was started in is the one shown: its
    /// composer's caption goes with the message and is cleared with it.
    fn recording_shown(&self) -> bool {
        self.recording
            .home()
            .is_none_or(|home| self.open_conversation().as_ref() == Some(&home.conversation))
    }

    /// Fix the target of a send of the recording: the conversation it was
    /// started in, whatever the view shows now. `None` when slow mode holds
    /// it back (the recording stays until the timer expires). The reply and
    /// caption are that conversation's composer's, so they ride only when it
    /// is the one shown.
    fn begin_recording_send(
        &mut self,
        caption: &str,
        cx: &mut Context<Self>,
    ) -> Option<SendTarget> {
        let account = self.started_on()?;
        let home = self
            .recording
            .home()
            .cloned()
            .or_else(|| self.recording_home())?;
        let chat_id = home.conversation.chat_id;
        if self.slow_mode_blocked(chat_id, cx) {
            return None;
        }
        let shown = self.recording_shown();
        let reply = shown.then(|| self.reply_for_send(cx)).flatten();
        let caption = if shown { caption } else { "" };
        let (slot, place) = (home.slot, home.place);
        Some(SendTarget::new(account, chat_id, slot, reply, caption).at(place))
    }

    /// The recording consumes the composer when Send is tapped, not when
    /// the file is ready: text typed or a reply picked while it is
    /// finished belongs to the next message, and Enter in that window must
    /// not send the caption again. A voice message takes the whole
    /// composer as its caption; a round video takes the reply only.
    fn consume_composer_for_send(
        &mut self,
        target: &SendTarget,
        take_text: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if take_text {
            self.chat_ui.set_reply(None);
            self.composer
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.forget_local_draft(target.chat_id);
        } else {
            self.consume_sent_reply(target.chat_id, cx);
        }
    }

    /// Send was tapped: the slot's draft clear is held for the recording
    /// until its file is ready, so a text sent from the slot meanwhile
    /// keeps its own.
    fn reserve_draft_clear_for(&mut self, target: SendTarget) -> SendTarget {
        // Asked before the send drops the local copy.
        let left_on_server = self.session().is_some_and(|session| {
            session
                .draft_for(target.chat_id, target.slot.draft.topic)
                .is_some()
        });
        let claim = self
            .composer_sends
            .reserve_draft_clear(&target.slot, target.chat_id);
        self.composer_sends
            .note_draft_left_on_server(&target.slot, left_on_server);
        target.claiming(claim)
    }

    /// The recording's send went out as `request` (its clear waits for the
    /// ack), or did not go (the clear it held goes).
    fn settle_claim(&mut self, target: &SendTarget, request: Option<RequestId>) {
        let Some(claim) = target.claim.as_ref() else {
            return;
        };
        match request {
            Some(request) => self
                .composer_sends
                .arm_draft_clear(&target.slot, claim, request),
            None => self.composer_sends.release_draft_clear(&target.slot, claim),
        }
    }

    /// The send failed: put the caption and reply back unless the user
    /// started something new in the meantime.
    fn restore_composer_after_failed_send(
        &mut self,
        target: &SendTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.composer.read(cx).value().to_string();
        let plan = target.restore_plan(self.send_slot().as_ref(), &text, self.chat_ui.reply());
        if plan.reply {
            self.chat_ui.set_reply(target.reply.clone());
        }
        if plan.caption {
            self.set_composer_markup(&target.caption, window, cx);
        }
        if plan.reply || plan.caption {
            self.note_open_draft(false, cx);
        }
    }

    /// The recording bar's Send for a voice message from the window whose
    /// state is in place.
    pub(super) fn send_voice_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.send_story_reply_voice_recording(cx) {
            return;
        }
        // An edit half done is not the recording's caption: it stays in the
        // field (the recording takes the composer only when composing).
        let editing = self.chat_ui.is_editing();
        let caption = if editing {
            String::new()
        } else {
            self.composer_markup(cx)
        };
        // Read before the capture is taken, which ends the recording.
        let shown = self.recording_shown();
        let Some(target) = self.begin_recording_send(&caption, cx) else {
            return;
        };
        let play_once = self.recording.play_once() && self.once_allowed_in(Some(target.chat_id));
        let Some(capture) = self.take_voice_capture() else {
            return;
        };
        // The draft an edit set aside is still the user's: no clear for it.
        let target = if editing || !shown {
            target
        } else {
            self.reserve_draft_clear_for(target)
        };
        if shown {
            self.consume_composer_for_send(&target, !editing, window, cx);
        }
        let finish = capture.close_microphone();
        self.sync_voice_action();
        cx.notify();
        // The encoder is joined off the UI thread.
        let finished = cx.background_spawn(async move { finish.complete() });
        self.spawn_scoped_in(window, cx, async move |this, cx| {
            let result = finished.await;
            let path = result.as_ref().ok().map(|draft| draft.path.clone());
            let sent = this.update_in(cx, |this, window, cx| {
                this.send_finished_voice(result, &target, play_once, window, cx);
            });
            if sent.is_err() {
                let _ = this.app().update(cx, |this, cx| {
                    this.recording_dropped(
                        &target,
                        path,
                        keys::Q_NOTES_VOICE_NOTE_NOT_SENT_WINDOW_CLOSED,
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    /// The send's update came back `Gone`: its window closed, or the
    /// account it was recorded on left the screen. Runs as the app
    /// (`ScopedApp::app`): the file goes, and the note says which, rather
    /// than send the file to whichever chat or account is current.
    fn recording_dropped(
        &mut self,
        target: &SendTarget,
        path: Option<std::path::PathBuf>,
        window_closed: quill::lang::Key,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = path {
            let _ = std::fs::remove_file(path);
        }
        self.settle_claim(target, None);
        let key = if self.on_screen(&target.account) {
            window_closed
        } else {
            keys::Q_NOTES_RECORDING_NOT_SENT_ACCOUNT_CHANGED
        };
        self.set_note(StatusNote::silent(tr(key)));
        cx.notify();
    }

    fn send_finished_voice(
        &mut self,
        result: Result<VoiceDraft, String>,
        target: &SendTarget,
        play_once: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = self.send_voice_draft(result, target, play_once, window, cx);
        self.settle_claim(target, request);
    }

    /// The request the voice note went out as, `None` when it did not go.
    fn send_voice_draft(
        &mut self,
        result: Result<VoiceDraft, String>,
        target: &SendTarget,
        play_once: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        let mut sent_as = None;
        let draft = match result {
            Ok(draft) => draft,
            Err(err) => {
                self.restore_composer_after_failed_send(target, window, cx);
                self.set_note(StatusNote::error(err));
                cx.notify();
                return None;
            }
        };
        if let Some(live) = self.live.as_mut() {
            let sent = live.driver.send_voice_note_to(
                target.chat_id,
                &target.place,
                &draft,
                &target.caption,
                target.reply_to(),
                play_once,
            );
            if let Ok(request) = sent {
                self.set_note(StatusNote::silent(tr(keys::Q_MISC_SENDING_VOICE_NOTE)));
                sent_as = Some(request);
            } else {
                let _ = std::fs::remove_file(&draft.path);
                self.restore_composer_after_failed_send(target, window, cx);
                self.set_note(StatusNote::error(tr(
                    keys::Q_MISC_COULD_NOT_SEND_VOICE_NOTE,
                )));
            }
        } else if self.demo_session.is_some() {
            if target.is_open(self.send_slot().as_ref()) {
                self.apply_demo_voice(&draft, &target.caption, target.reply.as_ref());
                self.set_note(StatusNote::silent(tr(
                    keys::Q_MISC_DEMO_VOICE_NOTE_APPLIED_LOCALLY,
                )));
            } else {
                let _ = std::fs::remove_file(&draft.path);
                self.set_note(StatusNote::silent(tr(
                    keys::Q_NOTES_RECORDING_NOT_SENT_CHAT_CHANGED,
                )));
            }
        } else {
            let _ = std::fs::remove_file(&draft.path);
            self.set_note(StatusNote::silent(tr(
                keys::Q_NOTES_RECORDING_NOT_SENT_NO_ACCOUNT,
            )));
        }
        cx.notify();
        sent_as
    }

    /// Send the finished recording, whichever mode is active, from the
    /// window whose state is in place (`send_recording` puts the
    /// recording's own window in place first).
    pub(super) fn send_recording_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording.video().is_some() {
            self.send_video_note_recording(window, cx);
        } else {
            self.send_voice_recording(window, cx);
        }
    }

    /// Finish the round video capture and send it (`inputMessageVideoNote`).
    /// Slow-mode gate first, the capture is only consumed when the send
    /// goes ahead, demo mode routes locally.
    pub(super) fn send_video_note_recording(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.story_reply_video_recording(window, cx) || self.finish_story_round(cx) {
            return;
        }
        // Read before the capture is taken, which ends the recording.
        let shown = self.recording_shown();
        let Some(target) = self.begin_recording_send("", cx) else {
            return;
        };
        let Some(capture) = self.recording.take_video() else {
            return;
        };
        let target = if self.chat_ui.is_editing() || !shown {
            target
        } else {
            self.reserve_draft_clear_for(target)
        };
        if shown {
            self.consume_composer_for_send(&target, false, window, cx);
        }
        self.sync_voice_action();
        cx.notify();
        // ffmpeg finishes the file after the stop signal: off the main thread.
        let finished = cx.background_spawn(async move { capture.finish() });
        self.spawn_scoped_in(window, cx, async move |this, cx| {
            let result = finished.await;
            let path = result.as_ref().ok().map(|draft| draft.path.clone());
            let sent = this.update_in(cx, |this, window, cx| {
                this.send_finished_video_note(result, &target, window, cx);
            });
            if sent.is_err() {
                let _ = this.app().update(cx, |this, cx| {
                    this.recording_dropped(
                        &target,
                        path,
                        keys::Q_MISC_VIDEO_NOTE_NOT_SENT_ITS_WINDOW_CLOSED,
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    fn send_finished_video_note(
        &mut self,
        result: Result<VideoNoteDraft, String>,
        target: &SendTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = self.send_video_note_draft(result, target, window, cx);
        self.settle_claim(target, request);
    }

    /// The request the round video went out as, `None` when it did not go.
    fn send_video_note_draft(
        &mut self,
        result: Result<VideoNoteDraft, String>,
        target: &SendTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<RequestId> {
        let mut sent_as = None;
        let draft = match result {
            Ok(draft) => draft,
            Err(err) => {
                self.restore_composer_after_failed_send(target, window, cx);
                self.set_note(StatusNote::error(err));
                cx.notify();
                return None;
            }
        };
        if let Some(live) = self.live.as_mut() {
            let sent = live.driver.send_recorded_video_note_to(
                target.chat_id,
                &target.place,
                &draft,
                target.reply_to(),
            );
            if let Ok(request) = sent {
                self.set_note(StatusNote::silent(tr(keys::Q_MISC_SENDING_VIDEO_NOTE)));
                sent_as = Some(request);
            } else {
                let _ = std::fs::remove_file(&draft.path);
                self.restore_composer_after_failed_send(target, window, cx);
                self.set_note(StatusNote::error(tr(
                    keys::Q_MISC_COULD_NOT_SEND_VIDEO_NOTE,
                )));
            }
        } else if self.demo_session.is_some() {
            if !target.is_open(self.send_slot().as_ref()) {
                let _ = std::fs::remove_file(&draft.path);
                self.set_note(StatusNote::silent(tr(
                    keys::Q_NOTES_RECORDING_NOT_SENT_CHAT_CHANGED,
                )));
            } else if let Some(att) =
                ComposerAttachment::pick(&draft.path, AttachmentKind::VideoNote)
            {
                self.apply_demo_outgoing("", Some(&att), target.reply.as_ref());
                self.set_note(StatusNote::silent(tr(
                    keys::Q_MISC_DEMO_VIDEO_NOTE_APPLIED_LOCALLY,
                )));
            } else {
                let _ = std::fs::remove_file(&draft.path);
                self.set_note(StatusNote::silent(tr(
                    keys::Q_MISC_DEMO_RECORDED_CLIP_IS_OUTSIDE,
                )));
            }
        } else {
            let _ = std::fs::remove_file(&draft.path);
            self.set_note(StatusNote::silent(tr(
                keys::Q_NOTES_RECORDING_NOT_SENT_NO_ACCOUNT,
            )));
        }
        cx.notify();
        sent_as
    }

    /// Start a round video capture for `purpose`. Finding the encoder and
    /// launching ffmpeg wait on the system, so they run off the UI thread:
    /// tapping record never stalls drawing. The capture is held by the
    /// window that asked, or dropped (clip and log removed) once that
    /// window closed.
    pub(super) fn start_video_capture(
        &mut self,
        purpose: CaptureFor,
        lock: bool,
        cx: &mut Context<Self>,
    ) {
        // Nothing records under the lock (`close_for_lock` stops it).
        if self.recording_busy() || self.refused_while_locked() {
            return;
        }
        let hq = self
            .session()
            .is_some_and(|session| session.settings.media_prefs.hq_round_videos);
        let choice = self.capture_choice();
        let start = self.recording.next_start_id();
        // The camera is opened from inside the task the stage holds: a
        // start cancelled before the task first runs opens nothing.
        let opening = self.spawn_scoped(cx, async move |this, cx| {
            let result = cx
                .background_spawn(async move { VideoNoteCapture::start(hq, &choice) })
                .await;
            let held = this.update(cx, |this, cx| {
                this.hold_started_video(result, start, purpose, lock, cx);
            });
            if held.is_err() {
                let _ = this.main().update(cx, |this, _| {
                    this.recording.finish_start(start);
                });
            }
        });
        self.begin_capture_start(start, true, purpose, opening);
    }

    fn hold_started_video(
        &mut self,
        result: Result<VideoNoteCapture, String>,
        start: StartId,
        purpose: CaptureFor,
        lock: bool,
        cx: &mut Context<Self>,
    ) {
        let home = self.recording.opening_home(start);
        let wanted = self.recording.finish_start(start);
        match result {
            Ok(capture) if wanted => {
                self.hold_capture_from(CaptureMedia::Video(capture), purpose, home);
                self.begin_record_tick(cx);
                let note = match purpose {
                    CaptureFor::Message => {
                        self.recording.set_locked(lock);
                        self.sync_voice_action();
                        keys::Q_MISC_RECORDING_VIDEO_NOTE
                    }
                    CaptureFor::StoryReply => keys::Q_MEDIA_RECORDING_VIDEO_REPLY,
                    CaptureFor::StoryEditor => keys::Q_MISC_RECORDING_VIDEO_NOTE,
                };
                self.set_note(StatusNote::silent(tr(note)));
            }
            Ok(capture) => {
                cx.background_spawn(async move { capture.discard() })
                    .detach();
            }
            Err(err) if wanted => self.set_note(StatusNote::error(err)),
            Err(_) => {}
        }
        cx.notify();
    }

    pub(super) fn start_voice_capture(&mut self, purpose: CaptureFor, cx: &mut Context<Self>) {
        // Nothing records under the lock (`close_for_lock` stops it).
        if self.recording_busy() || self.refused_while_locked() {
            return;
        }
        let start = self.recording.next_start_id();
        let open = self.recording.open_voice.clone();
        // The microphone is opened from inside the task the stage holds: a
        // start cancelled before the task first runs opens nothing.
        let task = self.spawn_scoped(cx, async move |this, cx| {
            let mut result = Some(cx.background_spawn(async move { open() }).await);
            let held = this.update(cx, |this, cx| {
                if let Some(result) = result.take() {
                    this.hold_started_voice(result, start, purpose, cx);
                }
            });
            if held.is_err() {
                let _ = this.main().update(cx, |this, _| {
                    this.recording.finish_start(start);
                });
                if let Some(Ok(capture)) = result {
                    cx.background_spawn(async move { capture.discard() })
                        .detach();
                }
            }
        });
        self.begin_capture_start(start, false, purpose, task);
    }

    fn hold_started_voice(
        &mut self,
        result: Result<VoiceCapture, String>,
        start: StartId,
        purpose: CaptureFor,
        cx: &mut Context<Self>,
    ) {
        let home = self.recording.opening_home(start);
        let wanted = self.recording.finish_start(start);
        match result {
            Ok(capture) if wanted => {
                self.hold_capture_from(CaptureMedia::Voice(capture), purpose, home);
                self.begin_record_tick(cx);
                let note = match purpose {
                    CaptureFor::Message => {
                        self.sync_voice_action();
                        keys::Q_MISC_RECORDING_VOICE_NOTE
                    }
                    CaptureFor::StoryReply | CaptureFor::StoryEditor => {
                        keys::Q_MEDIA_RECORDING_VOICE_REPLY
                    }
                };
                self.set_note(StatusNote::silent(tr(note)));
            }
            Ok(capture) => {
                cx.background_spawn(async move { capture.discard() })
                    .detach();
            }
            Err(err) if wanted => self.set_note(StatusNote::error(err)),
            Err(_) => {}
        }
        cx.notify();
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "recording_start_tests.rs"]
mod start_tests;

#[cfg(test)]
mod tests {
    use super::{Restore, SendTarget};
    use crate::ui::account_job::StartedOn;
    use crate::ui::composer_sends::SendSlot;
    use quill::composer::{ComposerReplyTo, DraftKey, DraftTopic};
    use quill::ids::{AccountKey, ChatId, MessageId};

    fn slot_in(chat: i64) -> SendSlot {
        SendSlot {
            account: AccountKey::primary(),
            draft: DraftKey {
                chat_id: chat,
                topic: DraftTopic::Chat,
            },
        }
    }

    fn on_screen() -> StartedOn {
        StartedOn::new(Default::default())
    }

    fn reply_in(chat: i64) -> ComposerReplyTo {
        ComposerReplyTo::new(ChatId(chat), MessageId(40))
    }

    #[test]
    fn the_target_keeps_the_chat_it_was_fixed_for() {
        let target = SendTarget::new(on_screen(), ChatId(1), slot_in(1), None, "  hi ");
        assert!(target.is_open(Some(&slot_in(1))));
        // The user opened another chat while the file was finished.
        assert!(!target.is_open(Some(&slot_in(2))));
        assert!(!target.is_open(None));
        // Or another topic of the same chat.
        let topic = SendSlot {
            account: AccountKey::primary(),
            draft: DraftKey {
                chat_id: 1,
                topic: DraftTopic::Forum(5),
            },
        };
        assert!(!target.is_open(Some(&topic)));
        assert_eq!(target.caption, "hi");
    }

    #[test]
    fn a_failed_send_puts_back_what_the_user_has_not_replaced() {
        let target = SendTarget::new(
            on_screen(),
            ChatId(1),
            slot_in(1),
            Some(reply_in(1)),
            " caption ",
        );
        let slot = slot_in(1);
        let open = Some(&slot);
        // Composer still empty: both come back.
        assert_eq!(
            target.restore_plan(open, "", None),
            Restore {
                caption: true,
                reply: true
            }
        );
        // Text typed and another reply picked after Send stay.
        let newer = reply_in(1);
        assert_eq!(
            target.restore_plan(open, "next", Some(&newer)),
            Restore::default()
        );
        // Only the part left empty comes back.
        assert_eq!(
            target.restore_plan(open, "  ", Some(&newer)),
            Restore {
                caption: true,
                reply: false
            }
        );
    }

    #[test]
    fn a_failed_send_restores_nothing_into_another_chat() {
        let target = SendTarget::new(
            on_screen(),
            ChatId(1),
            slot_in(1),
            Some(reply_in(1)),
            "caption",
        );
        assert_eq!(
            target.restore_plan(Some(&slot_in(2)), "", None),
            Restore::default()
        );
        assert_eq!(target.restore_plan(None, "", None), Restore::default());
    }

    #[test]
    fn a_video_without_caption_restores_only_the_reply() {
        let target = SendTarget::new(on_screen(), ChatId(1), slot_in(1), Some(reply_in(1)), "");
        assert_eq!(
            target.restore_plan(Some(&slot_in(1)), "", None),
            Restore {
                caption: false,
                reply: true
            }
        );
    }

    #[test]
    fn the_reply_belongs_to_the_target_chat_only() {
        let target = SendTarget::new(on_screen(), ChatId(1), slot_in(1), Some(reply_in(1)), "");
        assert_eq!(target.reply_to().map(|r| r.message_id), Some(MessageId(40)));
        let elsewhere = SendTarget::new(on_screen(), ChatId(2), slot_in(2), Some(reply_in(1)), "");
        assert!(elsewhere.reply_to().is_none());
    }
}
