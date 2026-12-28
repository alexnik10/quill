//! Scheduled messages: the date+time picker popup above the composer, the
//! scheduled-messages dialog (send now, reschedule, edit, delete) and the
//! composer's scheduled-messages button.
//!
//! Mirrors tdesktop's `ScheduleBox` / `ChooseDateTimeBox` and
//! `HistoryView::ScheduledMemento` (see
//! `docs/decisions/codex-scheduled-messages.md`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::composer_sends::{SendOnce, SendSlot};
use super::danger_dark;
use super::message_text::format_unix_date_time;
use super::scheduled_box::ScheduledLoad;
use super::shell::DialogKind;
use super::shell::QuillShell;
use super::wall_clock::WallClock;
use crate::ui::message_media::upload_status;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::calendar::Matcher;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::date_picker::{DatePicker, DatePickerState, DateRangePreset, DateTime};
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::time_field::{HourCycle, TimePrecision};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::composer::{ComposerEdit, ComposerScheduling};
use quill::ids::MessageId;
use quill::lang::{keys, tr, tr_with};
use quill::schedule::{
    MAX_SCHEDULE_SECS, MIN_SCHEDULE_SECS, ScheduleError, ScheduleKind, default_schedule_time,
    parse_picker_stamp, repeat_period_text, validate_send_date,
};
use quill::telegram::envelope::{
    MessageSchedulingState, MessageSendState, ParsedMessage, effective_content,
};
use quill::upload_view::{file_upload_view, upload_file_id};
use std::cell::Cell;
use std::rc::Rc;

/// M1: label for a scheduled message's planned send time
/// (`messageSchedulingState`, schema 1.8.67 lines 5902/5905).
pub(super) fn scheduled_message_label(message: &ParsedMessage, kind: ScheduleKind) -> String {
    // A refused one will not go out: say that, not when it would have
    // (tdesktop marks the message failed, `history_view_bottom_info.cpp`).
    if matches!(message.send_state, MessageSendState::Failed { .. }) {
        return tr(keys::Q_OPS_SCHEDULED_FAILED).to_string();
    }
    let noun = match kind {
        ScheduleKind::Reminder => "reminder",
        ScheduleKind::Schedule => "scheduled",
    };
    match message.scheduling_state {
        Some(MessageSchedulingState::SendAtDate {
            send_date,
            repeat_period,
        }) => {
            let when = format_unix_date_time(send_date as i64);
            if repeat_period > 0 {
                // tdesktop puts the period before the time ("daily 12:30").
                tr_with(
                    keys::Q_OPS_FOR,
                    &[
                        ("noun", noun),
                        ("when", &when.to_string()),
                        ("repeat_period_text", (repeat_period_text(repeat_period))),
                    ],
                )
            } else {
                format!("{noun} for {when}")
            }
        }
        Some(MessageSchedulingState::SendWhenOnline) => {
            tr(keys::Q_OPS_SEND_WHEN_ONLINE).to_string()
        }
        None => noun.to_string(),
    }
}

/// What a confirmed picker time applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScheduleTarget {
    /// The composer's next send.
    Composer,
    /// The composer's text, sent as soon as the time is confirmed (the
    /// "Schedule" shortcut; tdesktop's schedule box sends on Schedule),
    /// carrying `effect` (the "Send with Effect" card's Schedule item;
    /// zero for none).
    ComposerThenSend { effect: i64 },
    /// An already scheduled message (`editMessageSchedulingState`).
    Reschedule(MessageId),
    /// Every message ticked in the scheduled-messages dialog.
    RescheduleSelected,
    /// The share box's destinations (`forwardMessages` scheduling state).
    Share,
    /// The poll box's poll, sent when the time is confirmed.
    Poll,
}

impl ScheduleTarget {
    /// The time goes to the composer's next send.
    pub(super) fn is_composer(self) -> bool {
        matches!(self, Self::Composer | Self::ComposerThenSend { .. })
    }

    /// The picker is a step inside its box, not the popup over the composer.
    pub(super) fn in_box(self) -> bool {
        matches!(self, Self::Share | Self::Poll)
    }
}

/// The date+time picker popup (tdesktop's `ChooseDateTimeBox`).
pub(super) struct SchedulePicker {
    pub target: ScheduleTarget,
    pub date: TimePicker,
    pub error: Option<&'static str>,
    /// The "Repeat" choice in seconds (zero: never), Premium only.
    pub repeat: i32,
    /// For the composer: the chat the picker was opened in, which the
    /// chosen time goes to.
    pub slot: Option<SendSlot>,
}

/// The test environment of Telegram adds two short repeat periods
/// (`session->isTestMode()` in tdesktop).
pub(super) fn using_test_dc() -> bool {
    std::env::var("QUILL_USE_TEST_DC")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
        || quill::advanced::test_environment::active_is_test()
}

/// `YYYY-MM-DDTHH:MM:00` of a unix time in the local zone, the shape
/// `jiff::civil::DateTime` parses (the kit does not re-export jiff).
fn local_stamp(unix: i64, clock: &WallClock) -> String {
    let c = clock.civil(unix);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:00",
        c.year, c.month, c.day, c.hour, c.minute
    )
}

pub(super) fn picker_value(unix: i64, cx: &App) -> Option<DateTime> {
    let stamp = local_stamp(unix, &WallClock::of(cx));
    Some(DateTime::Single(Some(stamp.parse().ok()?)))
}

/// Local calendar day of `unix` as `YYYY-MM-DD`; compares lexically.
fn local_day(unix: i64, clock: &WallClock) -> String {
    let c = clock.civil(unix);
    format!("{:04}-{:02}-{:02}", c.year, c.month, c.day)
}

/// A date picker and the instant it opened showing, so a time left as it was
/// keeps its own pass of a repeated hour.
#[derive(Clone)]
pub(crate) struct TimePicker {
    pub(crate) state: Entity<DatePickerState>,
    initial: i64,
}

impl TimePicker {
    /// Shows `initial` in `state`.
    pub(crate) fn open(
        state: Entity<DatePickerState>,
        initial: i64,
        window: &mut Window,
        cx: &mut Context<QuillApp>,
    ) -> Self {
        if let Some(value) = picker_value(initial, cx) {
            state.update(cx, |state, cx| state.set_date_time(value, window, cx));
        }
        Self { state, initial }
    }
}

/// A date+time picker that opens at `initial` and allows days from today
/// to `max_ahead_secs` ahead. Shared by the schedule popup and the
/// restrict-until picker of the member dialogs.
pub(super) fn new_date_time_picker(
    window: &mut Window,
    cx: &mut Context<QuillApp>,
    initial: i64,
    max_ahead_secs: i64,
) -> TimePicker {
    let clock = WallClock::of(cx);
    let now = clock.now();
    // Days outside [today, today + max_ahead] cannot be picked.
    let first_day = local_day(now, &clock);
    let last_day = local_day(now + max_ahead_secs, &clock);
    let date = cx.new(|cx| {
        DatePickerState::new(window, cx)
            .time_precision(TimePrecision::Minute)
            .hour_cycle(HourCycle::H23)
            .disabled_matcher(Matcher::custom(move |day| {
                let day = day.strftime(&tr(keys::Q_OPS_Y_M_D)).to_string();
                day < first_day || day > last_day
            }))
    });
    TimePicker::open(date, initial, window, cx)
}

/// The unix time a date picker currently shows (local zone), if it holds
/// a complete date and time. `lead` is how far ahead of now the picker's
/// earliest allowed time is, zero when past times are fine: a repeated
/// hour's first showing sooner than that gives way to its second.
pub(super) fn picked_unix(picker: &TimePicker, lead: i64, cx: &App) -> Option<i64> {
    let clock = WallClock::of(cx);
    picker
        .state
        .read(cx)
        .date_time()
        .start()
        .and_then(|value| {
            parse_picker_stamp(&value.strftime(&tr(keys::Q_OPS_Y_M_D_H_M)).to_string())
        })
        .map(|civil| clock.resolve(&civil, picker.initial, lead))
}

impl QuillApp {
    /// Reminder wording in Saved Messages (the chat with yourself),
    /// schedule wording everywhere else (`SendMenu::Type::Reminder`).
    pub(super) fn schedule_kind(&self) -> ScheduleKind {
        let saved = self
            .session()
            .and_then(|s| s.open_chat_id().map(|id| s.is_saved_messages(id)))
            .unwrap_or(false);
        ScheduleKind::for_saved_messages(saved)
    }

    pub(in crate::ui) fn open_chat_takes_scheduled(&self) -> bool {
        self.session().is_some_and(|session| {
            session
                .open_chat_id()
                .and_then(|id| session.chats.get(&id.0))
                .is_some_and(|chat| session.chat_takes_scheduled(chat))
        })
    }

    /// "Send when online" is offered in a private chat with a person whose
    /// last seen shows (tdesktop `CanScheduleUntilOnline`).
    pub(super) fn can_send_when_online(&self) -> bool {
        // The share box schedules to several chats at once.
        if self
            .chat_ui
            .schedule_picker
            .as_ref()
            .is_some_and(|picker| picker.target == ScheduleTarget::Share)
        {
            return false;
        }
        let Some(session) = self.session() else {
            return false;
        };
        session
            .open_chat_id()
            .and_then(|id| session.chats.get(&id.0))
            .is_some_and(|chat| session.chat_takes_send_when_online(chat))
    }

    /// "Send when online" from the Send button's menu: what is in the
    /// composer goes now, scheduled for when the other person is online.
    pub(super) fn send_when_online(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The person may have hidden their last seen since the menu opened.
        if !self.can_send_when_online() {
            return;
        }
        let once = SendOnce {
            when_online: true,
            ..SendOnce::default()
        };
        self.submit_from_send_button(once, window, cx);
    }

    /// Opens the picker above the composer at the target's current time
    /// (or ten minutes from now).
    pub(super) fn open_schedule_picker(
        &mut self,
        target: ScheduleTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The shortcut and the effects menu end here too.
        if (target.is_composer() || target == ScheduleTarget::Poll)
            && !self.open_chat_takes_scheduled()
        {
            return;
        }
        let now = WallClock::of(cx).now();
        let existing = match target {
            ScheduleTarget::Composer | ScheduleTarget::ComposerThenSend { .. } => {
                match self.pending_send().scheduling {
                    ComposerScheduling::SendAtDate { date, .. } => Some(date),
                    _ => None,
                }
            }
            ScheduleTarget::Share | ScheduleTarget::Poll | ScheduleTarget::RescheduleSelected => {
                None
            }
            ScheduleTarget::Reschedule(id) => self.session().and_then(|s| {
                s.scheduled_in(s.open_chat_id()?)
                    .find(|m| m.id == id)
                    .and_then(|m| match m.scheduling_state {
                        Some(MessageSchedulingState::SendAtDate { send_date, .. }) => {
                            Some(i64::from(send_date))
                        }
                        _ => None,
                    })
            }),
        };
        // The change dialog starts from the repeat chosen before.
        let repeat = match target {
            target if target.is_composer() => self.pending_send().scheduling.repeat_period(),
            _ => 0,
        };
        let initial = existing
            .filter(|date| validate_send_date(*date, now).is_ok())
            .unwrap_or_else(|| default_schedule_time(now));
        let date = new_date_time_picker(window, cx, initial, MAX_SCHEDULE_SECS);
        let slot = match target {
            target if target.is_composer() => self.send_slot(),
            _ => None,
        };
        // One box at a time: a reschedule hides the list (its ticks wait
        // for the new time or for Cancel), any other picker closes it.
        match target {
            ScheduleTarget::Reschedule(_) | ScheduleTarget::RescheduleSelected => {
                self.hide_scheduled_dialog_for_picker();
            }
            _ => self.close_scheduled_dialog(),
        }
        self.chat_ui.schedule_picker = Some(SchedulePicker {
            target,
            date,
            error: None,
            repeat,
            slot,
        });
        cx.notify();
    }

    /// Closes the picker; a reschedule returns to the scheduled list.
    pub(super) fn close_schedule_picker(&mut self, cx: &mut Context<Self>) {
        let reopen = matches!(
            self.chat_ui.schedule_picker.as_ref().map(|p| p.target),
            Some(ScheduleTarget::Reschedule(_) | ScheduleTarget::RescheduleSelected)
        );
        self.chat_ui.schedule_picker = None;
        if reopen {
            self.resume_scheduled_dialog(cx);
        }
        cx.notify();
    }

    /// Reads the picker, validates it like `ChooseDateTimeBox::collect`
    /// and applies it.
    pub(super) fn confirm_schedule_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.chat_ui.schedule_picker.as_ref() else {
            return;
        };
        let target = picker.target;
        let picked = picked_unix(&picker.date, MIN_SCHEDULE_SECS, cx)
            .ok_or(ScheduleError::Invalid)
            .and_then(|unix| validate_send_date(unix, WallClock::of(cx).now()));
        match picked {
            Ok(send_date) => {
                self.apply_schedule(target, ComposerScheduling::at(send_date), window, cx)
            }
            Err(err) => {
                if let Some(picker) = self.chat_ui.schedule_picker.as_mut() {
                    picker.error = Some(err.message());
                }
                cx.notify();
            }
        }
    }

    /// Applies a chosen send time to the composer or to a scheduled message.
    pub(super) fn apply_schedule(
        &mut self,
        target: ScheduleTarget,
        scheduling: ComposerScheduling,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = self.schedule_kind();
        // The Repeat choice counts for Premium only (the locked button never
        // sets it, and a lapsed subscription drops it).
        let (repeat, picker_slot) = self
            .chat_ui
            .schedule_picker
            .take()
            .map(|picker| (picker.repeat, picker.slot))
            .unwrap_or((0, None));
        let scheduling = if self.repeat_allowed(target) {
            scheduling.repeating(repeat)
        } else {
            scheduling.repeating(0)
        };
        match target {
            ScheduleTarget::Composer | ScheduleTarget::ComposerThenSend { .. } => {
                // The picker's own chat, which may no longer be on screen.
                let open = self.send_slot();
                let Some(slot) = picker_slot.or_else(|| open.clone()) else {
                    return;
                };
                self.composer_sends.update(&slot, |send| {
                    send.scheduling = scheduling;
                });
                // Sending now would send another chat's text.
                let send_effect = match target {
                    ScheduleTarget::ComposerThenSend { effect } if open.as_ref() == Some(&slot) => {
                        Some(effect)
                    }
                    _ => None,
                };
                self.set_note(match (scheduling, kind) {
                    (ComposerScheduling::SendAtDate { date, .. }, ScheduleKind::Reminder) => {
                        StatusNote::silent(tr_with(
                            keys::Q_OPS_REMINDER_SET_FOR,
                            &[(
                                "format_unix_date_time",
                                &(format_unix_date_time(date)).to_string(),
                            )],
                        ))
                    }
                    (ComposerScheduling::SendAtDate { date, .. }, ScheduleKind::Schedule) => {
                        StatusNote::silent(tr_with(
                            keys::Q_OPS_SCHEDULED_FOR,
                            &[(
                                "format_unix_date_time",
                                &(format_unix_date_time(date)).to_string(),
                            )],
                        ))
                    }
                    _ => StatusNote::info(tr(keys::Q_OPS_WILL_SEND_WHEN_THE_CONTACT)),
                });
                cx.notify();
                if let Some(effect) = send_effect {
                    let once = super::composer_sends::SendOnce {
                        effect,
                        ..Default::default()
                    };
                    self.send_composer_after_schedule(once, window, cx);
                }
            }
            ScheduleTarget::Reschedule(message_id) => {
                self.edit_scheduled_state(message_id, scheduling, cx);
                self.resume_scheduled_dialog(cx);
            }
            ScheduleTarget::RescheduleSelected => {
                for id in self.chat_ui.scheduled_box.take_selected() {
                    self.edit_scheduled_state(id, scheduling, cx);
                }
                self.resume_scheduled_dialog(cx);
            }
            ScheduleTarget::Poll => {
                let options = self
                    .open_chat_id()
                    .map(|chat| quill::composer::SendOptions {
                        scheduling,
                        ..self.send_options_to(chat)
                    });
                self.submit_poll_dialog_with(options, window, cx);
            }
            ScheduleTarget::Share => {
                self.submit_share(
                    quill::share_box::ShareSend::Scheduled(scheduling),
                    window,
                    cx,
                );
            }
        }
    }

    /// `editMessageSchedulingState` for a scheduled message: a new time, or
    /// `ComposerScheduling::None` to send it now.
    pub(super) fn edit_scheduled_state(
        &mut self,
        message_id: MessageId,
        scheduling: ComposerScheduling,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let Some(chat_id) = live.driver.session.open_chat_id() else {
            return;
        };
        let sending_now = scheduling == ComposerScheduling::None;
        match live
            .driver
            .edit_scheduled_message(chat_id, message_id, scheduling)
        {
            Ok(_) => {
                self.set_note(if sending_now {
                    StatusNote::silent(tr(keys::Q_OPS_SENDING))
                } else {
                    StatusNote::silent(tr(keys::Q_OPS_RESCHEDULING))
                });
            }
            Err(_) => {
                self.set_note(if sending_now {
                    StatusNote::error(tr(keys::Q_OPS_COULD_NOT_SEND_THE_MESSAGE))
                } else {
                    StatusNote::error(tr(keys::Q_OPS_COULD_NOT_RESCHEDULE_THE_MESSAGE))
                });
            }
        }
        cx.notify();
    }

    /// The date+time picker popup above the composer (tdesktop's
    /// `ScheduleBox`): title, date and time field, "Send when online" where
    /// the chat allows it, Cancel and Schedule/Remind.
    pub(super) fn schedule_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(picker) = self.chat_ui.schedule_picker.as_ref() else {
            return div().into_any_element();
        };
        let kind = self.schedule_kind();
        let now = WallClock::of(cx).now();
        let presets: Vec<DateRangePreset> = [
            (tr(keys::Q_OPS_IN_1_HOUR), 3600),
            (tr(keys::Q_OPS_IN_8_HOURS), 8 * 3600),
            (tr(keys::Q_OPS_IN_24_HOURS), 24 * 3600),
        ]
        .into_iter()
        .filter_map(|(label, secs)| {
            picker_value(now + secs, cx).map(|value| DateRangePreset::date_time(label, value))
        })
        .collect();
        let target = picker.target;
        let mut footer = div().flex().items_center().gap_2();
        if self.can_send_when_online() {
            footer = footer.child(
                Button::new("schedule-when-online")
                    .label(tr(keys::SCHEDULED_SEND_UNTIL_ONLINE))
                    .ghost()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_schedule(target, ComposerScheduling::SendWhenOnline, window, cx);
                    })),
            );
        }
        footer = footer
            .child(div().flex_1())
            .child(
                Button::new("schedule-cancel")
                    .label(tr(keys::CANCEL))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.close_schedule_picker(cx))),
            )
            .child(
                Button::new("schedule-confirm")
                    .label(kind.submit_label())
                    .primary()
                    .on_click(
                        cx.listener(|this, _, window, cx| this.confirm_schedule_picker(window, cx)),
                    ),
            );
        div()
            .id("schedule-popup")
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .child(div().text_sm().font_semibold().child(kind.picker_title()))
            .child(
                DatePicker::new(&picker.date.state)
                    .accessibility_label(kind.picker_title())
                    .presets(presets)
                    .placeholder(tr(keys::Q_OPS_PICK_A_DATE_AND_TIME)),
            )
            .children(self.schedule_repeat_row(picker.repeat, cx))
            .when_some(picker.error, |this, error| {
                this.child(
                    div()
                        .id("schedule-error")
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(error),
                )
            })
            .child(footer)
            .into_any_element()
    }

    /// The composer's scheduled-messages button
    /// (`updateChatHasScheduledMessages`), shown only while the open chat
    /// has scheduled messages.
    pub(super) fn scheduled_messages_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session()?;
        let chat_id = session.open_chat_id()?;
        if !session.chat_has_scheduled_messages(chat_id) {
            return None;
        }
        let title = match self.schedule_kind() {
            ScheduleKind::Reminder => tr(keys::Q_OPS_REMINDERS),
            ScheduleKind::Schedule => tr(keys::SCHEDULED_MESSAGES),
        };
        Some(
            crate::ui::chrome::bars::field_button(
                Button::new("composer-scheduled"),
                self.shape().composer_button(),
            )
            .icon(gpui_kit::assets::IconName::CalendarClock)
            .ghost()
            .tooltip(title)
            .accessibility_label(title)
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_scheduled_dialog(cx);
            }))
            .into_any_element(),
        )
    }

    /// kit Phase 2 (redo): scheduled messages hosted in a kit `Dialog`
    /// via `window.open_dialog`. Esc / backdrop / ✕ clear state via
    /// `on_close`.
    pub(super) fn build_scheduled_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::Scheduled, |this, _, cx| {
                this.close_scheduled_dialog();
                cx.notify();
            });
        app.update(cx, |this, cx| {
            let title = this.schedule_kind().list_title();
            let dialog = dialog
                .overlay(true)
                .title(crate::ui::shell::dialog_title(title));
            let body = this.scheduled_dialog_body(cx);
            dialog
                .content(crate::ui::shell::scrollable_dialog_content({
                    // `content` needs an `Fn` closure, but the body is built once
                    // per dialog render — hand it over through a one-shot cell.
                    let body = Rc::new(Cell::new(Some(body.into_any_element())));
                    move |content, _, _| {
                        let body = body.take().unwrap_or_else(|| div().into_any_element());
                        content.child(body)
                    }
                }))
                .on_close(on_close)
        })
    }

    /// The scheduled messages that are ticked and still scheduled.
    fn selected_scheduled(&self) -> Vec<MessageId> {
        let mut selected = self.chat_ui.scheduled_box.selected().to_vec();
        let existing: Vec<MessageId> = self
            .session()
            .and_then(|s| Some(s.scheduled_in(s.open_chat_id()?).map(|m| m.id).collect()))
            .unwrap_or_default();
        quill::selection_pin::prune_selected(&mut selected, &existing);
        selected
    }

    /// "Send now" for the ticked messages, after Telegram Desktop's
    /// `lng_scheduled_send_now_many` question.
    fn confirm_send_selected_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selected_scheduled();
        if ids.is_empty() {
            return;
        }
        let question = quill::selection_pin::send_now_question(ids.len());
        let app = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (app, ids) = (app.clone(), ids.clone());
            alert
                .description(question.clone())
                .ok_text(tr(keys::SHARE_CONFIRM))
                .cancel_text(tr(keys::CANCEL))
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let ids = ids.clone();
                    let _ = app.update(cx, |this, cx| {
                        for id in ids {
                            this.edit_scheduled_state(id, ComposerScheduling::None, cx);
                        }
                        this.chat_ui.scheduled_box.clear_selection();
                        cx.notify();
                    });
                    true
                })
        });
    }

    /// "Delete" for the ticked messages
    /// (`lng_selected_delete_sure*`).
    fn confirm_delete_selected_scheduled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selected_scheduled();
        if ids.is_empty() {
            return;
        }
        let question = quill::selection_pin::delete_question(ids.len());
        let app = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (app, ids) = (app.clone(), ids.clone());
            alert
                .description(question.clone())
                .ok_text(tr(keys::BOX_DELETE))
                .cancel_text(tr(keys::CANCEL))
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let ids = ids.clone();
                    let _ = app.update(cx, |this, cx| {
                        for id in ids {
                            this.delete_scheduled_message(id, cx);
                        }
                        this.chat_ui.scheduled_box.clear_selection();
                        cx.notify();
                    });
                    true
                })
        });
    }

    /// The bar above the list while messages are ticked: the count, Send
    /// now, Reschedule, Delete and Clear.
    fn scheduled_selection_bar(&self, count: usize, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("scheduled-selection-bar")
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(format!("{count} selected")),
            )
            .child(
                Button::new("scheduled-selection-send")
                    .label(tr(keys::Q_OPS_SEND_NOW))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.confirm_send_selected_now(window, cx);
                    })),
            )
            .child(
                Button::new("scheduled-selection-reschedule")
                    .label(tr(keys::Q_OPS_RESCHEDULE))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_schedule_picker(ScheduleTarget::RescheduleSelected, window, cx);
                        this.close_kit_dialog_if_done(DialogKind::Scheduled, window, cx);
                    })),
            )
            .child(
                Button::new("scheduled-selection-delete")
                    .label(tr(keys::BOX_DELETE))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.confirm_delete_selected_scheduled(window, cx);
                    })),
            )
            .child(
                Button::new("scheduled-selection-clear")
                    .label(tr(keys::LOCAL_STORAGE_CLEAR_SOME))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chat_ui.scheduled_box.clear_selection();
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    /// kit Phase 2 (redo): list body extracted from the old
    /// `scheduled_dialog` — kept pure (no custom scrim/panel).
    pub(super) fn scheduled_dialog_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let kind = self.schedule_kind();
        match self.chat_ui.scheduled_box.load() {
            // The list is on its way (or did not come): never the empty
            // text, which says there is nothing scheduled.
            Some(ScheduledLoad::Loading(_)) => {
                return div()
                    .id("scheduled-loading")
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_CHAT_LOADING_SCHEDULED_MESSAGES))
                    .into_any_element();
            }
            Some(ScheduledLoad::Failed(line)) => {
                return div()
                    .id("scheduled-failed")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(danger_dark())
                            .child(line.clone()),
                    )
                    .child(
                        div().flex().child(
                            Button::new("scheduled-retry")
                                .label(tr(keys::Q_MONEY_RETRY))
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.resume_scheduled_dialog(cx);
                                })),
                        ),
                    )
                    .into_any_element();
            }
            Some(ScheduledLoad::Ready) | None => {}
        }
        let messages: Vec<ParsedMessage> = self
            .session()
            .and_then(|session| {
                Some(
                    session
                        .scheduled_in(session.open_chat_id()?)
                        .cloned()
                        .collect(),
                )
            })
            .unwrap_or_default();
        let selected = self.selected_scheduled();
        let bar = (!selected.is_empty()).then(|| self.scheduled_selection_bar(selected.len(), cx));
        let mut list = div()
            .id("scheduled-list")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(360.))
            .overflow_y_scroll()
            .with_scrollbar();
        if messages.is_empty() {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(kind.empty_list()),
            );
        }
        for message in messages {
            let id = message.id;
            let preview = effective_content(&message.content, message.ephemeral.as_ref()).preview();
            let label = scheduled_message_label(&message, kind);
            // A file still going up shows how far it is; Delete cancels it.
            let uploading = (message.send_state == MessageSendState::Pending)
                .then(|| upload_file_id(&message.content))
                .flatten()
                .zip(self.session())
                .and_then(|(file, session)| file_upload_view(file, &session.media.files))
                .map(upload_status);
            // M1: scheduled sends are the user's own — editing routes
            // through the same composer edit flow with `scheduled: true`
            // so `edit_snapshot` validates against the scheduled list.
            let edit = ComposerEdit::from_own_content(
                message.chat_id,
                message.id,
                true,
                false,
                &message.content,
            )
            .map(|mut edit| {
                edit.scheduled = true;
                edit
            });
            let mut actions = div().flex().flex_wrap().items_center().justify_end();
            actions = actions
                .child(
                    Button::new(format!("scheduled-send-now-{}", id.0))
                        .label(tr(keys::Q_OPS_SEND_NOW))
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_scheduled_state(id, ComposerScheduling::None, cx);
                        })),
                )
                .child(
                    Button::new(format!("scheduled-reschedule-{}", id.0))
                        .label(tr(keys::Q_OPS_RESCHEDULE))
                        .ghost()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_schedule_picker(ScheduleTarget::Reschedule(id), window, cx);
                            this.close_kit_dialog_if_done(DialogKind::Scheduled, window, cx);
                        })),
                );
            if let Some(edit) = edit {
                actions = actions.child(
                    Button::new(format!("scheduled-edit-{}", id.0))
                        .label(tr(keys::Q_OPS_EDIT))
                        .ghost()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.close_scheduled_dialog();
                            this.begin_edit(edit.clone(), window, cx);
                            this.close_kit_dialog_if_done(DialogKind::Scheduled, window, cx);
                        })),
                );
            }
            actions = actions.child(
                Button::new(format!("scheduled-delete-{}", id.0))
                    .label(tr(keys::BOX_DELETE))
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.delete_scheduled_message(id, cx);
                    })),
            );
            list = list.child(
                div()
                    .id(("scheduled-row", id.0 as u64))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(cx.theme().sidebar)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Checkbox::new(format!("scheduled-pick-{}", id.0))
                                    .checked(selected.contains(&id))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.chat_ui.scheduled_box.toggle(id);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .w_full()
                                    .child(div().text_sm().child(preview))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(label),
                                    )
                                    .children(uploading.map(|status| {
                                        div()
                                            .debug_selector(move || {
                                                format!("scheduled-upload-{}", id.0)
                                            })
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!(
                                                "{} {status}",
                                                tr(keys::Q_CHAT_UPLOADING)
                                            ))
                                    })),
                            ),
                    )
                    .child(actions),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(bar)
            .child(list)
            .into_any_element()
    }
}

crate::ui::shell::register_dialogs! {
    Scheduled => DialogSpec::new(
        300,
        |app| app.chat_ui.scheduled_box.is_open(),
        QuillApp::build_scheduled_dialog,
    )
    .per_window()
    .close(|app, _, cx| {
            app.close_scheduled_dialog();
            cx.notify();
        }),
}
