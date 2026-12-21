//! Starting a video chat or live stream from a chat: the leave-current
//! confirmation (tdesktop `Calls::Instance::confirmLeaveCurrent`,
//! calls/calls_instance.cpp), the create confirmation with its "schedule"
//! link (`CreateOrJoinConfirmation` in `ChooseJoinAsProcess::processList`,
//! calls/group/calls_choose_join_as.cpp) and `ScheduleGroupCallBox` (same
//! file) on the kit date and time picker.
//!
//! "Start" first asks who you may appear as (`requestList`): with only
//! yourself it is the confirmation, otherwise `ChooseJoinAsBox`
//! (`group_call_join_as.rs`). The steps share one registered dialog, each
//! replacing the last as tdesktop's boxes replace each other. Nothing is created until "Create",
//! "Schedule" or "Start Streaming" goes through; the call you are in ends
//! only then (`createGroupCall` → `destroyCurrentCall`).
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::group_call_state::VideoChatCreate;
use super::super::group_call_stream_layout::StreamJoinIntent;
use super::super::scheduled::{TimePicker, new_date_time_picker, picked_unix};
use super::super::shell::{DialogKind, QuillShell};
use super::super::status_note::StatusNote;
use super::super::wall_clock::WallClock;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::date_picker::DatePicker;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::calls::group_call_create::{
    BeforeCreate, Countdown, CreateKind, CurrentCall, JoinAsStep, LeaveText,
    SCHEDULE_MIN_AHEAD_SECS, before_create, check_schedule, countdown, countdown_wait,
    default_schedule_at, join_as_step, schedule_max,
};
use quill::clock::Instant;
use quill::ids::{ChatId, RequestId};
use quill::lang::{keys, tr, tr_with, trn};
use quill::telegram::envelope::MessageSender;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// The open create flow: the chat, what it creates and the step on screen.
pub(crate) struct GroupCallCreate {
    pub(crate) chat_id: ChatId,
    pub(crate) kind: CreateKind,
    pub(crate) step: CreateStep,
}

impl GroupCallCreate {
    /// Who the new call is joined as (`JoinInfo::joinAs`); `None` is
    /// yourself. It is read off the step that holds the choice, never kept
    /// beside it.
    pub(crate) fn join_as(&self) -> Option<MessageSender> {
        match &self.step {
            CreateStep::ChooseJoinAs { selected, .. } => Some(*selected),
            CreateStep::Confirm { join_as } => *join_as,
            CreateStep::Leave(_) | CreateStep::Waiting(_) | CreateStep::Schedule(_) => None,
        }
    }
}

pub(crate) enum CreateStep {
    /// "Leave your currently active video chat and join this video chat?"
    Leave(LeaveText),
    /// The "join as" list is being asked for; no box shows meanwhile.
    Waiting(RequestId),
    /// `ChooseJoinAsBox`: who to start the call as.
    ChooseJoinAs {
        options: Vec<MessageSender>,
        selected: MessageSender,
    },
    /// "Start a video chat in this group?" with Create and the link; the
    /// identity it creates as (`None`: yourself).
    Confirm { join_as: Option<MessageSender> },
    /// `ScheduleGroupCallBox`.
    Schedule(ScheduleStep),
}

pub(crate) struct ScheduleStep {
    pub(crate) picker: TimePicker,
    /// The time Schedule refused, with why (outside the allowed range).
    /// Shown while that time is the picked one: another pick clears it.
    pub(crate) error: Option<(Option<i64>, &'static str)>,
    /// Re-renders the countdown when its line changes, while the box shows.
    _refresh: Task<()>,
}

impl QuillApp {
    /// "Start video chat" / "Schedule video chat" / the call button for a
    /// chat with no call, and "Start Streaming": confirm leaving the call
    /// you are in first (`confirmLeaveCurrent`), then go on.
    pub(in crate::ui) fn begin_group_call_create(
        &mut self,
        chat_id: ChatId,
        kind: CreateKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session() else {
            return;
        };
        let to_channel = session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.kind.is_channel());
        let current = session.current_call_for_create(self.group_call_screen.joining_call());
        match before_create(current, chat_id, to_channel) {
            BeforeCreate::Proceed => self.continue_group_call_create(chat_id, kind, window, cx),
            BeforeCreate::ShowCurrent => {
                self.group_call_boxes.start_dialog = None;
                self.show_group_call_window(cx);
            }
            BeforeCreate::Ask(text) => {
                self.group_call_boxes.start_dialog = Some(GroupCallCreate {
                    chat_id,
                    kind,
                    step: CreateStep::Leave(text),
                });
                self.open_box(DialogKind::GroupCallStart);
                cx.notify();
            }
        }
    }

    /// Past the leave confirmation: the create confirmation, the schedule
    /// box, or the stream itself.
    fn continue_group_call_create(
        &mut self,
        chat_id: ChatId,
        kind: CreateKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            CreateKind::Now => match self.live.as_mut() {
                Some(live) => match live.driver.request_create_join_as(chat_id) {
                    Ok(request) => {
                        self.group_call_boxes.start_dialog = Some(GroupCallCreate {
                            chat_id,
                            kind,
                            step: CreateStep::Waiting(request),
                        });
                        self.open_box(DialogKind::GroupCallStart);
                    }
                    Err(_) => {
                        self.group_call_boxes.start_dialog = None;
                        server_error_toast(window, cx);
                    }
                },
                // Screenshot demos and tests have no TDLib: yourself only.
                None => {
                    self.group_call_boxes.start_dialog = Some(GroupCallCreate {
                        chat_id,
                        kind,
                        step: CreateStep::Confirm { join_as: None },
                    });
                    self.open_box(DialogKind::GroupCallStart);
                }
            },
            CreateKind::Schedule => self.open_group_call_schedule(chat_id, window, cx),
            CreateKind::Rtmp => {
                self.group_call_boxes.start_dialog = None;
                self.start_rtmp_stream_now(window, cx);
            }
        }
        cx.notify();
    }

    /// `ScheduleGroupCallBox`: opens on the next whole hour at least half
    /// an hour away; days past the seventh one ahead cannot be picked.
    pub(in crate::ui) fn open_group_call_schedule(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clock = WallClock::of(cx);
        let now = clock.now();
        let offset_at = |unix| clock.offset_at(unix);
        let initial = default_schedule_at(now, &offset_at);
        let max = schedule_max(now, &offset_at);
        let picker = new_date_time_picker(window, cx, initial, max - now);
        let wait = countdown_nap(initial, now);
        let refresh = self.schedule_refresh_timer(Instant::now() + wait, cx);
        self.group_call_boxes.start_dialog = Some(GroupCallCreate {
            chat_id,
            kind: CreateKind::Schedule,
            step: CreateStep::Schedule(ScheduleStep {
                picker,
                error: None,
                _refresh: refresh,
            }),
        });
        self.open_box(DialogKind::GroupCallStart);
        cx.notify();
    }

    /// One wake-up when the countdown line next changes (`countdown_wait` of
    /// the picked time), then the next, owned by the schedule step
    /// (`ScheduleStep::_refresh`): leaving the step drops it. A new pick
    /// changes the time and redraws by itself.
    fn schedule_refresh_timer(&mut self, due: Instant, cx: &mut Context<Self>) -> Task<()> {
        self.spawn_screen(cx, async move |this, cx| {
            let wait = due.saturating_duration_since(Instant::now());
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |app, cx| {
                if !matches!(
                    app.group_call_boxes
                        .start_dialog
                        .as_ref()
                        .map(|flow| &flow.step),
                    Some(CreateStep::Schedule(_))
                ) {
                    return;
                }
                let due = app.schedule_countdown_due(cx);
                let next = app.schedule_refresh_timer(due, cx);
                if let Some(GroupCallCreate {
                    step: CreateStep::Schedule(step),
                    ..
                }) = app.group_call_boxes.start_dialog.as_mut()
                {
                    step._refresh = next;
                }
                cx.notify();
            });
        })
    }

    /// When the picked time's countdown line next changes.
    fn schedule_countdown_due(&self, cx: &App) -> Instant {
        let now = WallClock::of(cx).now();
        let picked = match self.group_call_boxes.start_dialog.as_ref().map(|f| &f.step) {
            Some(CreateStep::Schedule(step)) => {
                picked_unix(&step.picker, SCHEDULE_MIN_AHEAD_SECS, cx)
            }
            _ => None,
        };
        Instant::now() + countdown_nap(picked.unwrap_or(now), now)
    }

    fn close_group_call_create(&mut self, cx: &mut Context<Self>) {
        self.group_call_boxes.start_dialog = None;
        cx.notify();
    }

    /// "Schedule": `createVideoChat` with the picked `start_date`, once it
    /// is in range (`ChooseDateTimeBox::collect`).
    fn confirm_group_call_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(GroupCallCreate {
            chat_id,
            step: CreateStep::Schedule(step),
            ..
        }) = self.group_call_boxes.start_dialog.as_ref()
        else {
            return;
        };
        let chat_id = *chat_id;
        let clock = WallClock::of(cx);
        let now = clock.now();
        let max = schedule_max(now, &|unix| clock.offset_at(unix));
        let raw = picked_unix(&step.picker, SCHEDULE_MIN_AHEAD_SECS, cx);
        let picked = raw
            .ok_or(quill::schedule::ScheduleError::Invalid)
            .and_then(|date| check_schedule(date, now, max));
        match picked {
            Ok(date) => self.send_group_call_create(chat_id, date, None, window, cx),
            Err(err) => {
                if let Some(GroupCallCreate {
                    step: CreateStep::Schedule(step),
                    ..
                }) = self.group_call_boxes.start_dialog.as_mut()
                {
                    step.error = Some((raw, err.message()));
                }
                cx.notify();
            }
        }
    }

    /// The "join as" list arrived (`processList`): none is the server
    /// error, only yourself the create confirmation, several the
    /// `ChooseJoinAsBox`. A failed request creates the call as yourself
    /// right away, as tdesktop's `requestList` failure does.
    pub(in crate::ui) fn accept_create_join_as(
        &mut self,
        answer: Result<Vec<MessageSender>, ()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat_id) = self
            .group_call_boxes
            .start_dialog
            .as_ref()
            .map(|f| f.chat_id)
        else {
            return;
        };
        let options = match answer {
            Ok(options) => options,
            Err(()) => {
                self.send_group_call_create(chat_id, 0, None, window, cx);
                return;
            }
        };
        let me = self
            .session()
            .and_then(|s| s.my_user_id)
            .map(|user_id| MessageSender::User { user_id });
        let step = match join_as_step(options, me) {
            JoinAsStep::Empty => {
                self.group_call_boxes.start_dialog = None;
                server_error_toast(window, cx);
                cx.notify();
                return;
            }
            JoinAsStep::OnlyMe(me) => CreateStep::Confirm { join_as: Some(me) },
            JoinAsStep::Choose { options, selected } => {
                CreateStep::ChooseJoinAs { options, selected }
            }
        };
        if let Some(flow) = self.group_call_boxes.start_dialog.as_mut() {
            flow.step = step;
        }
        cx.notify();
    }

    /// `ChooseJoinAsBox`: a row was picked.
    pub(in crate::ui) fn select_create_join_as(
        &mut self,
        sender: MessageSender,
        cx: &mut Context<Self>,
    ) {
        if let Some(flow) = self.group_call_boxes.start_dialog.as_mut()
            && let CreateStep::ChooseJoinAs { selected, .. } = &mut flow.step
        {
            *selected = sender;
        }
        cx.notify();
    }

    /// Per frame: the "join as" answer for the flow waiting on it, and a
    /// `createVideoChat` the server refused (the toast, and no join).
    pub(in crate::ui) fn group_call_create_frame_upkeep(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let waiting = match self.group_call_boxes.start_dialog.as_ref().map(|f| &f.step) {
            Some(CreateStep::Waiting(request)) => Some(*request),
            _ => None,
        };
        let session = match self.live.as_mut() {
            Some(live) => Some(&mut live.driver.session),
            None => self.demo_session.as_deref_mut(),
        };
        let Some(session) = session else {
            return;
        };
        // The list belongs to the box waiting for it: a box that closed or
        // was replaced drops it, and a box whose request is no longer the
        // session's closes (nothing will answer it).
        let held = session.calls.create_join_as.as_ref().map(|j| j.request());
        let orphaned = held.is_some() && held != waiting;
        let abandoned = waiting.is_some() && held != waiting;
        let answer = match (waiting, session.calls.create_join_as.as_ref()) {
            (Some(request), Some(join_as)) if join_as.request() == request => join_as.answer(),
            _ => None,
        };
        if answer.is_some() || orphaned {
            session.calls.create_join_as = None;
        }

        let failed = std::mem::take(&mut session.calls.failed_creates);
        let answered = std::mem::take(&mut session.calls.answered_creates);
        if abandoned {
            self.group_call_boxes.start_dialog = None;
            cx.notify();
        }
        if let Some(answer) = answer {
            self.accept_create_join_as(answer, window, cx);
        }
        if let VideoChatCreate::Sent(request) = self.group_call_boxes.create
            && answered.contains(&request)
        {
            self.group_call_boxes.create = VideoChatCreate::Idle;
        }
        if let VideoChatCreate::Sent(request) = self.group_call_boxes.create
            && failed.contains(&request)
        {
            self.group_call_boxes.create = VideoChatCreate::Idle;
            if matches!(
                self.group_call_screen.stream_wish(),
                Some((StreamJoinIntent::Created { .. }, _))
            ) {
                self.group_call_screen.clear_stream_wish();
            }
            server_error_toast(window, cx);
            cx.notify();
        }
    }

    /// `createVideoChat` (now when `start_date` is 0) as `join_as`. The
    /// call you are in ends first; a call created to start now is joined
    /// once it is tracked (tdesktop `createGroupCall` joins it), and only
    /// when the request went out.
    fn send_group_call_create(
        &mut self,
        chat_id: ChatId,
        start_date: i64,
        join_as: Option<MessageSender>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // One `createVideoChat` at a time: a second would replace the stage
        // and its answer (or refusal) would never be matched. The box stays
        // up, and a note says the first is still starting.
        if self.video_chat_create_in_flight() {
            self.set_note(StatusNote::silent(tr(keys::Q_AV_STARTING_THE_VIDEO_CHAT)));
            cx.notify();
            return;
        }
        self.group_call_boxes.start_dialog = None;
        // The call you are in ends only for a request the driver will take.
        if let Some(live) = self.live.as_ref()
            && live
                .driver
                .check_create_video_chat(chat_id.0, String::new(), start_date)
                .is_err()
        {
            self.created_video_chat(chat_id, None, start_date == 0, join_as, window, cx);
            return;
        }
        self.end_current_call_for_create(cx);
        let sent = match self.live.as_mut() {
            Some(live) => live
                .driver
                .start_video_chat(chat_id.0, String::new(), start_date)
                .ok(),
            // Screenshot demos and tests have no TDLib: nothing to send.
            None => self.demo_session.is_some().then_some(RequestId(0)),
        };
        self.created_video_chat(chat_id, sent, start_date == 0, join_as, window, cx);
    }

    /// A `createVideoChat` this account sent is still waiting for its
    /// answer (the registry holds it until TDLib answers or it is swept).
    pub(in crate::ui) fn video_chat_create_in_flight(&self) -> bool {
        let VideoChatCreate::Sent(request) = self.group_call_boxes.create else {
            return false;
        };
        self.session()
            .is_some_and(|session| session.requests.get(request).is_some())
    }

    /// After a `createVideoChat` went out (`sent`) or was refused: remember
    /// it to match a server failure, and join the call once it is tracked.
    pub(in crate::ui) fn created_video_chat(
        &mut self,
        chat_id: ChatId,
        sent: Option<RequestId>,
        join: bool,
        join_as: Option<MessageSender>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.group_call_boxes.create = sent.map_or(VideoChatCreate::Idle, VideoChatCreate::Sent);
        match sent {
            None => server_error_toast(window, cx),
            Some(_) if join => self.note_stream_join_intent(StreamJoinIntent::Created {
                chat: chat_id.0,
                join_as,
            }),
            Some(_) => {}
        }
        cx.notify();
    }

    /// tdesktop `destroyCurrentCall` right before a new call is created:
    /// hang up a one-to-one call and leave the tracked video chat you are
    /// in or joining (`leaveGroupCall` and the transport torn down). A
    /// tracked call you only looked at (its pre-join window, a scheduled
    /// one) is only dropped: tdesktop has no current call then and sends
    /// nothing, and TDLib would refuse the leave with an error that lands
    /// on the new call.
    pub(in crate::ui) fn end_current_call_for_create(&mut self, cx: &mut Context<Self>) {
        let joining = self.group_call_screen.joining_call();
        let Some(session) = self.session() else {
            return;
        };
        let one_to_one = session.current_call_for_create(joining) == CurrentCall::OneToOne;
        let in_call = session.group_call_joined_or_joining(joining);
        let tracked = session.calls.active_group_call.is_some();
        if one_to_one {
            self.hang_up_call(cx);
        }
        if !tracked {
            return;
        }
        if !in_call {
            if let Some(live) = self.live.as_mut() {
                live.driver.drop_group_call_locally();
            } else if let Some(session) = self.demo_session.as_mut() {
                session.leave_group_call_local();
            }
        } else {
            self.leave_active_group_call(cx);
        }
        self.group_call_screen.clear_stream_joining();
    }

    /// The registered dialog: the step on screen.
    pub(crate) fn build_group_call_create_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::GroupCallStart, |this, _, cx| {
                this.close_group_call_create(cx);
            });
        app.update(cx, |this, cx| {
            let Some(flow) = this.group_call_boxes.start_dialog.as_ref() else {
                return dialog.overlay(true).on_close(on_close);
            };
            let channel = this
                .session()
                .and_then(|s| s.chats.get(&flow.chat_id.0))
                .is_some_and(|chat| chat.kind.is_channel());
            let (title, body, confirm) = match &flow.step {
                CreateStep::Leave(text) => (None, leave_body(*text, cx), leave_button(*text, cx)),
                // Not shown (`is_open`); a placeholder until the answer.
                CreateStep::Waiting(_) => {
                    (None, div().into_any_element(), div().into_any_element())
                }
                CreateStep::ChooseJoinAs { options, selected } => (
                    Some(if channel {
                        tr(keys::GROUP_CALL_START_AS_HEADER_CHANNEL)
                    } else {
                        tr(keys::GROUP_CALL_START_AS_HEADER)
                    }),
                    this.join_as_body(flow.chat_id, channel, options, *selected, cx),
                    footer_button(
                        "group-call-join-as-continue",
                        tr(keys::CONTINUE),
                        cx,
                        |this, window, cx| {
                            if let Some((chat_id, join_as)) = this
                                .group_call_boxes
                                .start_dialog
                                .as_ref()
                                .map(|f| (f.chat_id, f.join_as()))
                            {
                                this.send_group_call_create(chat_id, 0, join_as, window, cx);
                            }
                        },
                    ),
                ),
                CreateStep::Confirm { .. } => (
                    None,
                    create_body(flow.chat_id, channel, cx),
                    footer_button(
                        "group-call-create-confirm",
                        tr(keys::CREATE_GROUP_CREATE),
                        cx,
                        |this, window, cx| {
                            if let Some((chat_id, join_as)) = this
                                .group_call_boxes
                                .start_dialog
                                .as_ref()
                                .map(|f| (f.chat_id, f.join_as()))
                            {
                                this.send_group_call_create(chat_id, 0, join_as, window, cx);
                            }
                        },
                    ),
                ),
                CreateStep::Schedule(step) => (
                    Some(if channel {
                        tr(keys::GROUP_CALL_SCHEDULE_TITLE_CHANNEL)
                    } else {
                        tr(keys::GROUP_CALL_SCHEDULE_TITLE)
                    }),
                    schedule_body(step, channel, cx),
                    footer_button(
                        "group-call-schedule-confirm",
                        tr(keys::SCHEDULE_BUTTON),
                        cx,
                        |this, window, cx| this.confirm_group_call_schedule(window, cx),
                    ),
                ),
            };
            let footer = div()
                .flex()
                .w_full()
                .justify_end()
                .gap_2()
                .child(
                    div()
                        .debug_selector(|| "group-call-create-cancel".into())
                        .child(
                            Button::new("group-call-create-cancel")
                                .label(tr(keys::CANCEL))
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_group_call_create(cx);
                                    this.close_kit_dialog_if_done(
                                        DialogKind::GroupCallStart,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
                .child(confirm);
            dialog
                .overlay(true)
                .width(px(380.))
                .when_some(title, |dialog, title| {
                    dialog.title(crate::ui::shell::dialog_title(title))
                })
                .content(crate::ui::shell::scrollable_dialog_content({
                    let body = Rc::new(Cell::new(Some(body)));
                    move |content, _, _| {
                        let body = body.take().unwrap_or_else(|| div().into_any_element());
                        content.child(body)
                    }
                }))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

type StepAction = fn(&mut QuillApp, &mut Window, &mut Context<QuillApp>);

/// `Lang::Hard::ServerError`, tdesktop's toast for a failed request.
pub(in crate::ui) fn server_error_toast(window: &mut Window, cx: &mut Context<QuillApp>) {
    window.push_notification(
        Notification::new().message(tr(keys::Q_OPS_SERVER_ERROR)),
        cx,
    );
}

/// The step's primary button; the dialog closes when the step cleared the
/// flow.
fn footer_button(
    id: &'static str,
    label: &'static str,
    cx: &mut Context<QuillApp>,
    action: StepAction,
) -> AnyElement {
    div()
        .debug_selector(move || id.into())
        .child(Button::new(id).label(label).primary().on_click(cx.listener(
            move |this, _, window, cx| {
                action(this, window, cx);
                this.close_kit_dialog_if_done(DialogKind::GroupCallStart, window, cx);
            },
        )))
        .into_any_element()
}

/// `confirmLeaveCurrent`'s question.
fn leave_body(text: LeaveText, cx: &mut Context<QuillApp>) -> AnyElement {
    let key = match text {
        LeaveText::EndCall { to_channel: false } => keys::CALL_LEAVE_TO_OTHER_SURE,
        LeaveText::EndCall { to_channel: true } => keys::CALL_LEAVE_TO_OTHER_SURE_CHANNEL,
        LeaveText::LeaveGroupCall {
            from_channel: true,
            to_channel: true,
        } => keys::GROUP_CALL_LEAVE_CHANNEL_TO_OTHER_SURE_CHANNEL,
        LeaveText::LeaveGroupCall {
            from_channel: true,
            to_channel: false,
        } => keys::GROUP_CALL_LEAVE_CHANNEL_TO_OTHER_SURE,
        LeaveText::LeaveGroupCall {
            from_channel: false,
            to_channel: true,
        } => keys::GROUP_CALL_LEAVE_TO_OTHER_SURE_CHANNEL,
        LeaveText::LeaveGroupCall {
            from_channel: false,
            to_channel: false,
        } => keys::GROUP_CALL_LEAVE_TO_OTHER_SURE,
    };
    div()
        .id("group-call-create-leave")
        .debug_selector(|| "group-call-create-leave".into())
        .pt_2()
        .text_sm()
        .text_color(cx.theme().foreground)
        .whitespace_normal()
        .child(tr(key))
        .into_any_element()
}

/// "End call" for a one-to-one call, "Leave" for a video chat.
fn leave_button(text: LeaveText, cx: &mut Context<QuillApp>) -> AnyElement {
    let label = match text {
        LeaveText::EndCall { .. } => tr(keys::CALL_BAR_HANGUP),
        LeaveText::LeaveGroupCall { .. } => tr(keys::GROUP_CALL_LEAVE),
    };
    footer_button(
        "group-call-create-leave-confirm",
        label,
        cx,
        |this, window, cx| {
            if let Some((chat_id, kind)) = this
                .group_call_boxes
                .start_dialog
                .as_ref()
                .map(|flow| (flow.chat_id, flow.kind))
            {
                this.continue_group_call_create(chat_id, kind, window, cx);
            }
        },
    )
}

/// `lng_group_call_create_sure(_channel)`, a blank line and "You can also
/// {link}." where the link opens the schedule box.
fn create_body(chat_id: ChatId, channel: bool, cx: &mut Context<QuillApp>) -> AnyElement {
    let question = if channel {
        tr(keys::GROUP_CALL_CREATE_SURE_CHANNEL)
    } else {
        tr(keys::GROUP_CALL_CREATE_SURE)
    };
    div()
        .flex()
        .flex_col()
        .gap_3()
        .pt_2()
        .text_sm()
        .text_color(cx.theme().foreground)
        .child(
            div()
                .id("group-call-create-sure")
                .debug_selector(|| "group-call-create-sure".into())
                .whitespace_normal()
                .child(question),
        )
        .child(or_schedule_link(chat_id, channel, cx))
        .into_any_element()
}

/// "You can also {link}." (`lng_group_call_or_schedule`): the link opens
/// the schedule box.
pub(super) fn or_schedule_link(
    chat_id: ChatId,
    channel: bool,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let link = if channel {
        tr(keys::GROUP_CALL_SCHEDULE_CHANNEL)
    } else {
        tr(keys::GROUP_CALL_SCHEDULE)
    };
    let or_schedule = tr(keys::GROUP_CALL_OR_SCHEDULE);
    let (before, after) = or_schedule
        .split_once("{link}")
        .unwrap_or((or_schedule, ""));
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .child(before)
        .child(
            div()
                .debug_selector(|| "group-call-create-schedule".into())
                .child(
                    Button::new("group-call-create-schedule")
                        .label(link)
                        .link()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_group_call_schedule(chat_id, window, cx);
                        })),
                ),
        )
        .child(after)
        .into_any_element()
}

/// The nap before the countdown line is checked again: to its next change,
/// and at most a minute, because a new pick moves that change and the one
/// pending wake-up was set for the old pick.
fn countdown_nap(date: i64, now: i64) -> Duration {
    Duration::from_secs(countdown_wait(date, now).min(60))
}

/// The live "will start in …" line for the picked time.
fn notified_line(step: &ScheduleStep, channel: bool, cx: &App) -> Option<String> {
    picked_unix(&step.picker, SCHEDULE_MIN_AHEAD_SECS, cx).map(|date| {
        let duration = match countdown(date, WallClock::of(cx).now()) {
            Countdown::Days(n) => trn(keys::DAYS, n),
            Countdown::Hours(n) => trn(keys::HOURS, n),
            Countdown::Minutes(n) => trn(keys::MINUTES, n),
        };
        let key = if channel {
            keys::GROUP_CALL_SCHEDULE_NOTIFIED_CHANNEL
        } else {
            keys::GROUP_CALL_SCHEDULE_NOTIFIED_GROUP
        };
        tr_with(key, &[("duration", &duration)])
    })
}

/// The date and time picker and the live "will start in …" line.
fn schedule_body(step: &ScheduleStep, channel: bool, cx: &mut Context<QuillApp>) -> AnyElement {
    let notified = notified_line(step, channel, cx);
    let picked = picked_unix(&step.picker, SCHEDULE_MIN_AHEAD_SECS, cx);
    let shown_error = step
        .error
        .filter(|(refused, _)| *refused == picked)
        .map(|(_, error)| error);
    let picker_label = if channel {
        tr(keys::GROUP_CALL_SCHEDULE_TITLE_CHANNEL)
    } else {
        tr(keys::GROUP_CALL_SCHEDULE_TITLE)
    };
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .debug_selector(|| "group-call-schedule-picker".into())
                .child(
                    DatePicker::new(&step.picker.state)
                        .accessibility_label(picker_label)
                        .small(),
                ),
        )
        .when_some(shown_error, |this, error| {
            this.child(
                div()
                    .id("group-call-schedule-error")
                    .debug_selector(|| "group-call-schedule-error".into())
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(error),
            )
        })
        .when_some(notified, |this, text| {
            this.child(
                div()
                    .id("group-call-schedule-notified")
                    .debug_selector(|| "group-call-schedule-notified".into())
                    .text_sm()
                    .whitespace_normal()
                    .text_color(cx.theme().muted_foreground)
                    .child(text),
            )
        })
        .into_any_element()
}

crate::ui::shell::register_dialogs! {
    GroupCallStart => DialogSpec::new(
        400,
        |app| app
            .group_call_boxes
            .start_dialog
            .as_ref()
            .is_some_and(|flow| !matches!(flow.step, CreateStep::Waiting(_))),
        QuillApp::build_group_call_create_dialog,
    )
    .close(|app, _, cx| app.close_group_call_create(cx)),
}

#[cfg(feature = "demo-capture")]
#[path = "group_call_create_demo.rs"]
mod demo;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "group_call_create_tests.rs"]
mod ui_tests;
