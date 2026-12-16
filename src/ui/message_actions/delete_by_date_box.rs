//! Confirmation alert and `deleteChatMessagesByDate` dispatch for clearing
//! messages within a picked date or date range (private chats and basic groups).
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::checkbox::Checkbox;
use quill::clear_history::{DeleteByDatePlan, date_range_timestamps, delete_by_date_plan};
use quill::lang::{keys, tr, tr_with};
use quill::local_time::{civil_at, month_name};
use quill::state::ChatSummary;
use std::cell::Cell;
use std::rc::Rc;

/// Formats a local day number (`days since 1970-01-01`) as e.g. `12 March 2026`.
pub(in crate::ui) fn format_day_number(day_number: i64) -> String {
    let date = civil_at(day_number * 86_400, 0);
    format!("{} {} {}", date.day, month_name(date.month), date.year)
}

impl QuillApp {
    /// Whether "Clear History by Date…" is offered for `chat`.
    pub(in crate::ui) fn delete_by_date_plan_for(
        &self,
        chat: &ChatSummary,
    ) -> Option<DeleteByDatePlan> {
        let session = self.session()?;
        delete_by_date_plan(chat, session.is_saved_messages(chat.id))
    }

    /// Ask for confirmation after a date or range was picked, then send
    /// `deleteChatMessagesByDate`.
    pub(in crate::ui) fn open_delete_by_date_confirm(
        &mut self,
        chat_id: ChatId,
        first_day: i64,
        last_day: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session() else {
            return;
        };
        let Some(chat) = session.chats.get(&chat_id.0) else {
            return;
        };
        let Some(plan) = self.delete_by_date_plan_for(chat) else {
            return;
        };
        let (first_day, last_day) = (first_day.min(last_day), first_day.max(last_day));
        let Some((min_date, max_date)) = date_range_timestamps(first_day, last_day) else {
            return;
        };
        let question = if first_day == last_day {
            let date = format_day_number(first_day);
            tr_with(
                keys::Q_CHAT_DELETE_BY_DATE_CONFIRM_SINGLE,
                &[("date", &date), ("chat", chat.title.as_str())],
            )
        } else {
            let start = format_day_number(first_day);
            let end = format_day_number(last_day);
            tr_with(
                keys::Q_CHAT_DELETE_BY_DATE_CONFIRM_RANGE,
                &[
                    ("start", &start),
                    ("end", &end),
                    ("chat", chat.title.as_str()),
                ],
            )
        };
        let text = format!(
            "{question}\n\n{}",
            tr(keys::Q_CHAT_DELETE_BY_DATE_RECENT_NOTE)
        );
        let checkbox_label = plan.allow_revoke.then(|| match &chat.kind {
            ChatKind::Private { user_id } => session
                .user(user_id.0)
                .map(|user| {
                    tr_with(
                        keys::DELETE_FOR_OTHER_CHECK,
                        &[("user", user.first_name.as_str())],
                    )
                })
                .unwrap_or_else(|| tr(keys::DELETE_FOR_EVERYONE_CHECK).to_string()),
            _ => tr(keys::DELETE_FOR_EVERYONE_CHECK).to_string(),
        });
        let revoke = Rc::new(Cell::new(false));
        let app = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (app, revoke) = (app.clone(), revoke.clone());
            let checkbox_state = revoke.clone();
            alert
                .description(text.clone())
                .when_some(checkbox_label.clone(), |alert, label| {
                    alert.content(move |content, _, _| {
                        let state = checkbox_state.clone();
                        content.child(
                            Checkbox::new("delete-by-date-revoke")
                                .label(label.clone())
                                .checked(state.get())
                                .on_click(move |checked, window, _| {
                                    state.set(*checked);
                                    window.refresh();
                                }),
                        )
                    })
                })
                .ok_text(tr(keys::BOX_DELETE))
                .cancel_text(tr(keys::CANCEL))
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let revoke = revoke.get();
                    let _ = app.update(cx, |this, cx| {
                        this.delete_by_date_now(chat_id, min_date, max_date, revoke, cx);
                    });
                    true
                })
        });
    }

    pub(in crate::ui) fn delete_by_date_now(
        &mut self,
        chat_id: ChatId,
        min_date: i32,
        max_date: i32,
        revoke: bool,
        cx: &mut Context<Self>,
    ) {
        let note = match self.live.as_mut() {
            Some(live) => match live
                .driver
                .delete_chat_messages_by_date(chat_id, min_date, max_date, revoke)
            {
                Ok(Some(_)) => tr(keys::Q_CHAT_DELETING_MESSAGES_BY_DATE).to_string(),
                Ok(None) => tr(keys::Q_PEOPLE_REQUEST_ALREADY_IN_FLIGHT).to_string(),
                Err(_) => tr(keys::Q_PEOPLE_ACTION_FAILED).to_string(),
            },
            None => tr(keys::Q_CHAT_DELETING_MESSAGES_BY_DATE).to_string(),
        };
        self.set_note(StatusNote::info(note));
        cx.notify();
    }
}
