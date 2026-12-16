//! Suggest a birthday to another user (`suggestUserBirthdate`).
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::dialogs::BirthdayDialog;
use crate::ui::pressable::action_row;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use quill::lang::{keys, tr};

impl QuillApp {
    /// Opens the birthday form targeted at suggesting a date for `user_id`.
    pub(in crate::ui) fn open_suggest_birthday_dialog(
        &mut self,
        user_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self
            .session()
            .filter(|s| quill::profile_forms::can_suggest_birthday(s, user_id))
            .and_then(|s| s.user(user_id))
            .map(|u| u.display_name())
        else {
            return;
        };
        let dialog = BirthdayDialog::suggest_for(window, cx, user_id, name);
        dialog
            .day_input
            .update(cx, |input, cx| input.focus(window, cx));
        self.open_profile_dialog(ProfileDialog::Birthday(dialog));
        cx.notify();
    }

    /// Optional action row shown in Edit Contact when the user is eligible.
    pub(super) fn edit_contact_suggest_birthday_row(
        &self,
        user_id: i64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.session()
            .filter(|s| quill::profile_forms::can_suggest_birthday(s, user_id))?;
        Some(
            action_row(
                "edit-contact-suggest-birthday",
                Some(IconName::Calendar),
                tr(keys::Q_PEOPLE_SUGGEST_BIRTHDAY),
                false,
                cx,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_suggest_birthday_dialog(user_id, window, cx);
            }))
            .into_any_element(),
        )
    }

    /// Sends `suggestUserBirthdate` after `parse_birthday` succeeds.
    pub(super) fn submit_suggested_birthday(
        &mut self,
        user_id: i64,
        parts: (u8, u8, Option<i32>),
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(live) = self.live.as_mut() else {
            self.set_note(StatusNote::info(tr(keys::Q_PEOPLE_BIRTHDAY_SUGGESTED)));
            cx.notify();
            return true;
        };
        match live.driver.suggest_user_birthdate(user_id, parts) {
            Ok(request) => self.finish_profile_request(
                Some(request),
                StatusNote::info(tr(keys::Q_PEOPLE_BIRTHDAY_SUGGESTED)),
                cx,
            ),
            Err(_) => {
                self.set_note(StatusNote::error(tr(
                    keys::Q_PEOPLE_COULD_NOT_SUGGEST_BIRTHDAY,
                )));
                cx.notify();
                false
            }
        }
    }
}
