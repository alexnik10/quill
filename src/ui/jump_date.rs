//! "Jump to date": the calendar box opened from the history's date pill and
//! the in-chat search bar (tdesktop `Ui::CalendarBox`). A media tab in the
//! search highlights the days that have such messages
//! (`getChatMessageCalendar`); any day can be picked — the jump lands on
//! that day's first message (`getChatMessageByDate`).
#![deny(clippy::indexing_slicing)]

use super::QuillApp;
use super::{DialogKind, QuillShell};
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::local_time::{now_unix, short_weekday_name};
use quill::search_filters::{SearchMediaKind, YearMonth, day_number, local_day_number};
use quill::state::CalendarMode;
use std::cell::Cell;
use std::rc::Rc;

/// Telegram launched on 2013-08-14; nothing is older.
const EARLIEST: YearMonth = YearMonth {
    year: 2013,
    month: 8,
};
const CELL: f32 = 36.;

/// The seven weekday column headers: the pack's abbreviated names, never a
/// byte slice of the full name (Cyrillic short names are two letters, not one).
fn weekday_headers() -> [&'static str; 7] {
    [0, 1, 2, 3, 4, 5, 6].map(short_weekday_name)
}

impl QuillApp {
    pub(super) fn open_jump_date_ui(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            if live.driver.open_history_calendar().is_err() {
                self.set_note(StatusNote::silent(tr(keys::Q_MISC_OPEN_A_CHAT_TO_JUMP)));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.open_history_calendar(now_unix());
        }
        cx.notify();
    }

    pub(in crate::ui) fn open_delete_by_date_calendar(
        &mut self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) {
        let opened = if let Some(live) = self.live.as_mut() {
            live.driver
                .session
                .open_delete_by_date_calendar(chat_id, now_unix())
        } else if let Some(session) = self.demo_session.as_mut() {
            session.open_delete_by_date_calendar(chat_id, now_unix())
        } else {
            false
        };
        if !opened {
            self.set_note(StatusNote::silent(tr(keys::Q_PEOPLE_ACTION_FAILED)));
        }
        cx.notify();
    }

    pub(super) fn pick_delete_by_date_day(&mut self, day: i64, cx: &mut Context<Self>) {
        if let Some(cal) = self
            .live
            .as_mut()
            .and_then(|l| l.driver.session.search.history_calendar.as_mut())
            .or_else(|| {
                self.demo_session
                    .as_mut()
                    .and_then(|s| s.search.history_calendar.as_mut())
            })
        {
            cal.pick_delete_day(day);
        }
        cx.notify();
    }

    pub(super) fn close_jump_date_ui(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            live.driver.close_history_calendar();
        } else if let Some(session) = self.demo_session.as_mut() {
            session.close_history_calendar();
        }
        cx.notify();
    }

    fn jump_date_month(&mut self, month: YearMonth, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.show_calendar_month(month);
        } else if let Some(calendar) = self
            .demo_session
            .as_mut()
            .and_then(|s| s.search.history_calendar.as_mut())
        {
            calendar.show_month(month);
        }
        cx.notify();
    }

    fn jump_date_pick(&mut self, day: i64, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            // `Ok(None)`: the jump was refused locally (nothing sent), so
            // there is nothing to say "Jumping" about.
            let note = match live.driver.jump_to_date(day) {
                Ok(Some(_)) => Some(StatusNote::silent(tr(keys::Q_MISC_JUMPING_TO_DATE))),
                Ok(None) => None,
                Err(_) => Some(StatusNote::error(tr(keys::Q_MISC_COULD_NOT_JUMP_TO_THAT))),
            };
            if let Some(note) = note {
                self.screen
                    .connection
                    .set_note_for(&self.screen.windows, note);
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.close_history_calendar();
        }
        cx.notify();
    }

    pub(crate) fn build_jump_date_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::JumpToDate, |this, _, cx| {
                this.close_jump_date_ui(cx);
            });
        app.update(cx, |this, cx| {
            let delete_mode = this.session().is_some_and(|s| {
                s.search
                    .history_calendar
                    .as_ref()
                    .is_some_and(|c| matches!(c.mode, CalendarMode::DeleteRange { .. }))
            });
            let title = if delete_mode {
                tr(keys::Q_CHAT_DELETE_BY_DATE_TITLE)
            } else {
                tr(keys::Q_MISC_JUMP_TO_DATE)
            };
            let body = this.jump_date_body(cx);
            let body = Rc::new(Cell::new(Some(body)));
            dialog
                .overlay(true)
                .title(crate::ui::shell::dialog_title(title))
                .content(move |content, _, _| {
                    let body = body.take().unwrap_or_else(|| div().into_any_element());
                    content.child(body)
                })
                .on_close(on_close)
        })
    }

    pub(super) fn jump_date_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(calendar) = self
            .session()
            .and_then(|s| s.search.history_calendar.clone())
        else {
            return div().into_any_element();
        };
        let today = local_day_number(now_unix());
        let month = calendar.month;
        let current = YearMonth::of(now_unix());
        let can_prev = month > EARLIEST;
        let can_next = month < current;
        let theme = cx.theme().clone();

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                Button::new("jump-date-prev")
                    .icon(gpui_kit::assets::IconName::ChevronLeft)
                    .ghost()
                    .disabled(!can_prev)
                    .tooltip(tr(keys::Q_MISC_PREVIOUS_MONTH))
                    .accessibility_label(tr(keys::Q_MISC_PREVIOUS_MONTH))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.jump_date_month(month.prev(), cx);
                    })),
            )
            .child(
                div()
                    .id("jump-date-title")
                    .font_semibold()
                    .role(Role::Heading)
                    .aria_label(month.title())
                    .child(month.title()),
            )
            .child(
                Button::new("jump-date-next")
                    .icon(gpui_kit::assets::IconName::ChevronRight)
                    .ghost()
                    .disabled(!can_next)
                    .tooltip(tr(keys::Q_MISC_NEXT_MONTH))
                    .accessibility_label(tr(keys::Q_MISC_NEXT_MONTH))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.jump_date_month(month.next(), cx);
                    })),
            );

        let mut weekdays = div().flex();
        for label in weekday_headers() {
            weekdays = weekdays.child(
                div()
                    .w(px(CELL))
                    .flex()
                    .justify_center()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(label.to_string()),
            );
        }

        let mut grid = div().flex().flex_col().gap_0p5();
        let delete_mode = matches!(calendar.mode, CalendarMode::DeleteRange { .. });
        let selected_range = calendar.selected_range();
        for week in month.grid() {
            let mut row = div().flex();
            for cell in week {
                let Some(day) = cell else {
                    row = row.child(div().size(px(CELL)));
                    continue;
                };
                let dn = day_number(month.year, month.month, day);
                let future = dn > today;
                let marked = calendar.day(dn).is_some();
                let is_endpoint = selected_range.is_some_and(|(s, e)| dn == s || dn == e);
                let in_range = selected_range.is_some_and(|(s, e)| dn > s && dn < e);
                let label = if marked {
                    tr_with(keys::Q_MISC_HAS_MESSAGES, &[("day", &day.to_string())])
                } else {
                    day.to_string()
                };
                let mut cell = div()
                    .id(("jump-date-day", dn as u64))
                    .size(px(CELL))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .text_sm()
                    .role(Role::Button)
                    .aria_label(label)
                    .child(day.to_string());
                if dn == today {
                    cell = cell.border_1().border_color(theme.primary);
                }
                if future {
                    cell = cell.text_color(theme.muted_foreground.opacity(0.4));
                } else {
                    cell = cell
                        .cursor_pointer()
                        .tab_index(0)
                        .hover(|s| s.bg(theme.secondary_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if delete_mode {
                                this.pick_delete_by_date_day(dn, cx);
                            } else {
                                this.jump_date_pick(dn, cx);
                            }
                        }));
                    if is_endpoint {
                        cell = cell
                            .bg(theme.primary)
                            .text_color(theme.primary_foreground)
                            .font_semibold();
                    } else if in_range || marked {
                        cell = cell
                            .bg(theme.primary.opacity(0.16))
                            .text_color(theme.primary)
                            .font_semibold();
                    }
                }
                row = row.child(cell);
            }
            grid = grid.child(row);
        }

        if delete_mode {
            let range_note = match selected_range {
                None => tr(keys::Q_CHAT_DELETE_BY_DATE_HINT).to_string(),
                Some((start, end)) if start == end => tr_with(
                    keys::Q_CHAT_DELETE_BY_DATE_SINGLE,
                    &[("date", &super::message_actions::format_day_number(start))],
                ),
                Some((start, end)) => tr_with(
                    keys::Q_CHAT_DELETE_BY_DATE_RANGE,
                    &[
                        ("start", &super::message_actions::format_day_number(start)),
                        ("end", &super::message_actions::format_day_number(end)),
                    ],
                ),
            };
            let target_chat = calendar.chat_id;
            return div()
                .id("jump-date")
                .mx_auto()
                .flex()
                .flex_col()
                .gap_2()
                .w(px(CELL * 7.))
                .child(header)
                .child(weekdays)
                .child(grid)
                .child(
                    div()
                        .id("delete-by-date-summary")
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(range_note),
                )
                .child(
                    div().flex().justify_end().pt_1().child(
                        Button::new("delete-by-date-submit")
                            .label(tr(keys::BOX_DELETE))
                            .primary()
                            .with_size(self.control_size())
                            .disabled(selected_range.is_none())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some((start, end)) = selected_range {
                                    this.close_jump_date_ui(cx);
                                    this.close_kit_dialog_if_done(
                                        DialogKind::JumpToDate,
                                        window,
                                        cx,
                                    );
                                    this.open_delete_by_date_confirm(
                                        target_chat,
                                        start,
                                        end,
                                        window,
                                        cx,
                                    );
                                }
                            })),
                    ),
                )
                .into_any_element();
        }

        let hint = if calendar.is_loading() {
            tr(keys::Q_MISC_LOADING_DAYS).to_string()
        } else if calendar.media == SearchMediaKind::All {
            tr(keys::Q_MISC_PICK_A_DAY_TO_SEE).to_string()
        } else {
            tr_with(
                keys::Q_MISC_DAYS_WITH_ARE_HIGHLIGHTED,
                &[(
                    "to_lowercase",
                    &(calendar.media.label().to_lowercase()).to_string(),
                )],
            )
        };
        let note = self
            .session()
            .and_then(|s| s.search.date_jump_note(s.view_in_place()));
        div()
            .id("jump-date")
            .mx_auto()
            .flex()
            .flex_col()
            .gap_2()
            .w(px(CELL * 7.))
            .child(header)
            .child(weekdays)
            .child(grid)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note.unwrap_or(hint)),
            )
            .into_any_element()
    }
}

crate::ui::shell::register_dialogs! {
    /// Find in history: the "Jump to date" calendar box.
    JumpToDate => DialogSpec::new(
        // Slice parity:platform-shortcuts-reference: informational, lowest
        // priority.
        7100,
        |app| app.session().is_some_and(|s| s.search.history_calendar.is_some()),
        QuillApp::build_jump_date_dialog,
    )
    .close(|app, _, cx| app.close_jump_date_ui(cx)),
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "jump_date_tests.rs"]
mod tests;
