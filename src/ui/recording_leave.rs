//! A message being recorded belongs to one place: the account, chat and
//! topic (forum topic, thread, direct-messages conversation or Saved
//! Messages sublist) it was started in. Anything that would leave that
//! place asks first, and what was asked for happens only after "Discard"
//! (tdesktop `HistoryWidget::preventsClose`, `ChatWidget::preventsClose`
//! and `Domain::activate`, which ask on every section change and account
//! switch, not on quit). "Keep" leaves everything as it was.
//!
//! - A move the user asks for goes through [`QuillApp::hold_move`] with the
//!   whole action, before anything of it runs.
//! - A move the app has already queued (a jump into another topic, a
//!   resolved thread) goes through [`QuillApp::hold_queued_move`], which
//!   drops it on "Keep".
//! - A chat an answer opens waits in the session (`LaterOpens`) and then
//!   takes the first way.
#![deny(clippy::indexing_slicing)]

use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::*;
use quill::connect::SendPlace;
use quill::ids::{ChatId, ConversationKey, TopicId};
use quill::lang::{keys, tr};

use super::app::QuillApp;
use super::chat_window::ChatOpen;
use super::composer_sends::SendSlot;
use super::recording_state::CaptureFor;
use super::shell::{DialogKind, QuillShell};

/// Where a recording was started, and where it will be sent.
#[derive(Clone)]
pub(super) struct Home {
    pub(super) conversation: ConversationKey,
    pub(super) slot: SendSlot,
    pub(super) place: SendPlace,
}

/// Where a move leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MoveTo {
    /// This chat, in the window that shows it, wherever in it the open ends.
    Chat(ChatId),
    /// This conversation of this chat, in the window that shows it.
    Topic(ChatId, TopicId),
    /// A comment thread taking the view to its discussion group.
    ThreadSwitch(ChatId, Option<TopicId>),
    /// Away from what the main window shows: comments on a channel post,
    /// asked for before their discussion group is known.
    Main,
    /// Away from what the window in place shows, wherever to.
    Elsewhere,
    /// Another account.
    Account,
}

pub(super) type AfterDiscard = Box<dyn FnOnce(&mut QuillApp, &mut Window, &mut Context<QuillApp>)>;

pub(super) type AfterKeep = Box<dyn FnOnce(&mut QuillApp, &mut Context<QuillApp>)>;

/// The question a move asks. The box shows in the window the move was asked
/// in, and what it holds runs as that window.
pub(super) struct Question {
    pub(super) asker: Option<ChatId>,
    pub(super) then: AfterDiscard,
    pub(super) keep: Option<AfterKeep>,
}

impl QuillApp {
    /// The place a recording started now would belong to.
    pub(super) fn recording_home(&self) -> Option<Home> {
        let session = self.session()?;
        let chat_id = session.open_chat_id()?;
        Some(Home {
            conversation: session.open_conversation(chat_id),
            slot: self.send_slot()?,
            place: self
                .live
                .as_ref()
                .map(|live| live.driver.send_place(chat_id))
                .unwrap_or_default(),
        })
    }

    /// Whether `to` leaves the place of the message being recorded. It is
    /// the recording of the window that will show the move that counts.
    /// Another account takes every window along.
    pub(super) fn leaves_recording(&self, to: MoveTo) -> bool {
        if self.recording.purpose() != Some(CaptureFor::Message) {
            return false;
        }
        let (chat_id, topic, target) = match to {
            MoveTo::Account => return true,
            MoveTo::Elsewhere => return self.recording_here(),
            MoveTo::Main => return self.recording.origin() == Some(None),
            MoveTo::Chat(chat_id) => (chat_id, None, self.window_taking(chat_id)),
            MoveTo::Topic(chat_id, topic) => (chat_id, Some(topic), self.window_taking(chat_id)),
            // The group's own window is passed over (`route_chat_open`).
            MoveTo::ThreadSwitch(chat_id, topic) => {
                let here = self.windows.scope.filter(|here| *here == chat_id);
                (chat_id, topic, here)
            }
        };
        if self.recording.origin() != Some(target) {
            return false;
        }
        self.recording.home().is_none_or(|home| {
            let from = &home.conversation;
            from.chat_id != chat_id
                || match topic {
                    Some(topic) => from.topic != topic,
                    // Opening the shown chat again keeps its topic. Only the
                    // main window then leaves a comment thread.
                    None => target.is_none() && matches!(from.topic, TopicId::Thread { .. }),
                }
        })
    }

    /// The window a chat asked for now shows in (`route_chat_open`): its
    /// own, else the main window.
    fn window_taking(&self, chat_id: ChatId) -> Option<ChatId> {
        (self.windows.scope == Some(chat_id) || self.windows.has_window(chat_id)).then_some(chat_id)
    }

    /// Where `open` leads.
    pub(super) fn open_leads_to(&self, open: &ChatOpen) -> MoveTo {
        let thread = open.thread.as_ref().or_else(|| {
            self.session()
                .filter(|_| open.thread_switch)
                .and_then(|session| session.threads.thread.as_ref())
        });
        if open.thread_switch {
            let topic = thread.map(|thread| TopicId::Thread {
                message_thread_id: thread.thread_id,
            });
            return MoveTo::ThreadSwitch(open.chat_id, topic);
        }
        match open.topic {
            Some(topic) => MoveTo::Topic(open.chat_id, TopicId::forum(topic)),
            None => MoveTo::Chat(open.chat_id),
        }
    }

    /// Hold `then`, a move to `to`, if it would leave a recording: ask, and
    /// run it only after "Discard". `true` when it is held, and the caller
    /// does nothing more.
    pub(super) fn hold_move(
        &mut self,
        to: MoveTo,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        if !self.leaves_recording(to) {
            return false;
        }
        self.ask_about_recording(Box::new(then), None, cx);
        true
    }

    /// [`Self::hold_move`] for a move already under way, which goes on by
    /// itself once nothing records; "Keep" drops it with `keep`.
    pub(super) fn hold_queued_move(
        &mut self,
        to: MoveTo,
        cx: &mut Context<Self>,
        keep: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) -> bool {
        if !self.leaves_recording(to) {
            return false;
        }
        self.ask_about_recording(Box::new(|_, _, _| {}), Some(Box::new(keep)), cx);
        true
    }

    pub(super) fn ask_about_recording(
        &mut self,
        then: AfterDiscard,
        keep: Option<AfterKeep>,
        cx: &mut Context<Self>,
    ) {
        // One question at a time: the first move asked for is the one held.
        if self.recording.question().is_some() {
            return;
        }
        let asker = self.windows.scope;
        self.recording
            .ask_discard(Some(Question { asker, then, keep }));
        let waits = self.ask_waits();
        self.windows
            .open_box_in(DialogKind::DiscardRecording, asker, waits);
        cx.notify();
    }

    /// While something records in the main window, a chat an answer opens
    /// waits instead of opening; what waited opens now, through the question.
    pub(super) fn sync_later_opens(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wait = self.recording.purpose() == Some(CaptureFor::Message)
            && self.recording.origin() == Some(None);
        let waited = self
            .session_mut()
            .map(|session| session.chats_state.opens.set_waiting(wait))
            .unwrap_or_default();
        for chat_id in waited {
            self.select_listed_chat(chat_id, window, cx);
        }
    }

    fn build_recording_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::DiscardRecording, |this, _, cx| {
                this.keep_recording(cx)
            });
        app.update(cx, |_, cx| {
            let body = div()
                .text_sm()
                .child(tr(keys::Q_MISC_DISCARD_RECORDING))
                .into_any_element();
            let footer = div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("keep-recording")
                        .label(tr(keys::Q_MISC_KEEP))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.keep_recording(cx);
                            this.close_kit_dialog_if_done(DialogKind::DiscardRecording, window, cx);
                        })),
                )
                .child(
                    Button::new("discard-record-confirm")
                        .label(tr(keys::Q_MISC_DISCARD))
                        .danger()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_kit_dialog_if_done(DialogKind::DiscardRecording, window, cx);
                            this.confirm_discard_recording(window, cx);
                        })),
                );
            dialog
                .overlay(true)
                .content(super::shell::one_shot_dialog_content(body))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

crate::ui::shell::register_dialogs! {
    /// "Discard recording?" for a move that would leave the recording.
    DiscardRecording => DialogSpec::new(
        90,
        |app| app.recording.question().is_some(),
        QuillApp::build_recording_dialog,
    )
    .close(|app, _, cx| app.keep_recording(cx)),
}
