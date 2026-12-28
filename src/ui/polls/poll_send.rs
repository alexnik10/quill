//! Sending the poll box's poll: at once from "Create", or silently or
//! scheduled from the menu beside it (tdesktop `CreatePollBox` with
//! `SendMenu`). "Send when online" has no place here: in private chats a
//! poll goes only to oneself or a bot (`chat_takes_polls`).
#![deny(clippy::indexing_slicing)]

use super::{PollClose, PollDraft};
use crate::ui::app::QuillApp;
use crate::ui::scheduled::ScheduleTarget;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::*;
use quill::composer::{ComposerScheduling, SendOptions};
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::schedule::ScheduleKind;

/// One item of the menu beside "Create".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PollSendChoice {
    Silent,
    Schedule,
}

impl QuillApp {
    /// The schedule picker is the poll box's current step.
    pub(super) fn poll_schedule_open(&self) -> bool {
        self.chat_ui
            .schedule_picker
            .as_ref()
            .is_some_and(|picker| picker.target == ScheduleTarget::Poll)
    }

    /// The box's poll and the chat it goes to, once it can be sent; says
    /// why it can't otherwise.
    fn poll_to_send(&mut self, cx: &mut Context<Self>) -> Option<(ChatId, PollDraft)> {
        // Create again while this box's own poll is out is that one.
        if self
            .chat_ui
            .poll_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.send.request().is_some())
        {
            return None;
        }
        let close_max = self.poll_close_max_secs();
        let draft = PollDraft {
            close_max,
            ..self.chat_ui.poll_dialog.as_ref()?.draft(cx)
        };
        // A custom deadline that passed while the box was open.
        if matches!(draft.deadline, Some(PollClose::Date(date)) if date > 0 && date <= quill::local_time::now_unix())
        {
            self.set_note(StatusNote::error(tr(keys::POLLS_CREATE_DEADLINE_EXPIRED)));
            cx.notify();
            return None;
        }
        if self
            .chat_ui
            .poll_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.limit_by_country() && dialog.country_codes().is_empty())
        {
            self.set_note(StatusNote::error(tr(keys::POLLS_CREATE_CHOOSE_COUNTRY)));
            cx.notify();
            return None;
        }
        if let Some(reason) = draft.validate() {
            self.set_note(StatusNote::error(reason.to_string()));
            cx.notify();
            return None;
        }
        if self
            .chat_ui
            .poll_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.media_preparing())
        {
            self.set_note(StatusNote::info(tr(keys::Q_MEDIA_WAIT_FOR_THE_VIDEO_TO)));
            cx.notify();
            return None;
        }
        let plan = self.session().and_then(|session| {
            let chat_id = session.open_chat_id()?;
            let chat = session.chats.get(&chat_id.0)?;
            chat.can_post().then_some(chat_id)
        });
        let Some(chat_id) = plan else {
            self.set_note(StatusNote::silent(tr(keys::Q_MEDIA_SELECT_A_CHAT_TO_SEND)));
            cx.notify();
            return None;
        };
        Some((chat_id, draft))
    }

    /// Phase 4.2: freeze the dialog, validate, and send `inputMessagePoll`
    /// through the driver (same `sendMessage` path as the composer). The
    /// pending reply (if any) is attached like a normal send.
    pub(in crate::ui) fn submit_poll_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submit_poll_dialog_with(None, window, cx);
    }

    /// [`Self::submit_poll_dialog`] with its own `messageSendOptions`.
    pub(in crate::ui) fn submit_poll_dialog_with(
        &mut self,
        options: Option<SendOptions>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((chat_id, draft)) = self.poll_to_send(cx) else {
            return;
        };
        // Phase A1: slow-mode gate applies to polls too.
        let scheduling = options.map_or(ComposerScheduling::None, |options| options.scheduling);
        // A scheduled poll goes later and is not held.
        if scheduling == ComposerScheduling::None && self.slow_mode_blocked(chat_id, cx) {
            return;
        }
        // Slice G1: the poll carries the composer's quote, if any.
        let reply_to = self.send_reply_for(chat_id, cx);
        if let Some(live) = self.live.as_mut() {
            let result = live
                .driver
                .send_poll_draft(chat_id, &draft, reply_to, options.as_ref());
            match result {
                Ok(request) => {
                    live.driver.session.acks.expect(request);
                    if let Some(dialog) = self.chat_ui.poll_dialog.as_mut() {
                        dialog.send = super::dialogs::checklist::DialogSend::Sending { request };
                    }
                    self.set_note(
                        self.send_started_note(scheduling, tr(keys::Q_MEDIA_SENDING_POLL)),
                    );
                }
                Err(_) => {
                    self.set_note(StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_SEND_POLL)));
                }
            }
            cx.notify();
            return;
        }
        // Screenshot demos have no live driver; close the dialog honestly.
        let _ = window;
        self.chat_ui.poll_dialog = None;
        self.set_note(StatusNote::info(tr(
            keys::Q_MEDIA_POLLS_NEED_A_LIVE_CONNECTION,
        )));
        cx.notify();
    }

    /// What the menu beside "Create" offers in the open chat.
    fn poll_send_choices(&self) -> Vec<PollSendChoice> {
        let mut choices = Vec::new();
        // Saved Messages takes reminders, never silent sends.
        if self.schedule_kind() != ScheduleKind::Reminder {
            choices.push(PollSendChoice::Silent);
        }
        if self.open_chat_takes_scheduled() {
            choices.push(PollSendChoice::Schedule);
        }
        choices
    }

    fn send_poll_as(
        &mut self,
        choice: PollSendChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match choice {
            PollSendChoice::Silent => {
                let options = SendOptions {
                    disable_notification: true,
                    ..SendOptions::default()
                };
                self.submit_poll_dialog_with(Some(options), window, cx);
            }
            PollSendChoice::Schedule => {
                // A poll that can't be sent says so now, not after the time
                // was picked.
                if self.poll_to_send(cx).is_some() {
                    self.open_schedule_picker(ScheduleTarget::Poll, window, cx);
                }
            }
        }
    }

    /// "More" beside "Create": how else the poll can go.
    fn poll_send_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let choices = self.poll_send_choices();
        if choices.is_empty() {
            return None;
        }
        let kind = self.schedule_kind();
        let owner = cx.entity().downgrade();
        Some(
            Button::new("poll-send-options")
                .icon(IconName::EllipsisVertical)
                .ghost()
                .tooltip(tr(keys::Q_MEDIA_MORE))
                .accessibility_label(tr(keys::Q_MEDIA_MORE))
                .dropdown_menu(move |mut menu, _, _| {
                    for &choice in &choices {
                        let label = match choice {
                            PollSendChoice::Silent => tr(keys::SEND_SILENT_MESSAGE),
                            PollSendChoice::Schedule => kind.menu_label(false),
                        };
                        let owner = owner.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.send_poll_as(choice, window, cx);
                                });
                            }));
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    /// Cancel and Create, pinned under the scrolling box. The country and
    /// deadline pickers bring their own buttons, so they get none.
    pub(super) fn poll_box_footer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.chat_ui.poll_dialog.as_ref()?;
        if dialog.picker_open() || self.poll_schedule_open() {
            return None;
        }
        let sending = dialog.send.request().is_some();
        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .child(
                Button::new("poll-cancel")
                    .label(tr(keys::CANCEL))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.request_close_poll_dialog(cx);
                    })),
            )
            .children((!sending).then(|| self.poll_send_menu(cx)).flatten())
            .child(
                Button::new("poll-create")
                    .label(tr(keys::POLLS_CREATE))
                    .primary()
                    .loading(sending)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.submit_poll_dialog(window, cx);
                    })),
            );
        Some(footer.into_any_element())
    }
}
