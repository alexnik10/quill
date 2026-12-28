//! "Add members" inside the Members box: the contacts picker with its
//! loading, failed and empty states, and the add itself (tdesktop
//! `AddParticipantsBoxController`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::shell::DialogKind;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    /// Open or close the picker. Opening asks for the contacts, which only
    /// the Contacts tab has asked for otherwise.
    pub(super) fn toggle_member_add(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.admin.member_dialog.as_mut() else {
            return;
        };
        dialog.add_open = !dialog.add_open;
        if dialog.add_open {
            self.ask_member_add_contacts(cx);
        }
        cx.notify();
    }

    fn ask_member_add_contacts(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            // A refused send leaves the list failed, which the picker says.
            let _ = live.driver.fetch_contacts();
        }
        cx.notify();
    }

    pub(super) fn member_add_picker(
        &self,
        query: &str,
        selected: &[i64],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut list = div()
            .id("g1-add-contacts")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(160.))
            .overflow_y_scroll()
            .with_scrollbar();
        let rows = self.g1_contact_rows(query, cx);
        for row in rows.iter().take(50) {
            list = list.child(self.g1_contact_checkbox(
                "g1-add".to_string(),
                row,
                selected.contains(&row.user_id),
                row.user_id,
                cx,
            ));
        }
        if rows.is_empty() {
            list = list.child(self.member_add_status(cx));
        }
        let submit = Button::new("g1-add-submit")
            .label(if selected.is_empty() {
                tr(keys::CHANNEL_ADD_MEMBERS).to_string()
            } else {
                tr_with(
                    keys::Q_PEOPLE_ADD_MEMBER_S,
                    &[("len", &selected.len().to_string())],
                )
            })
            .disabled(selected.is_empty())
            .on_click(cx.listener(|this, _, window, cx| {
                this.submit_member_add(cx);
                this.close_kit_dialog_if_done(DialogKind::Member, window, cx);
            }));
        vec![list.into_any_element(), submit.into_any_element()]
    }

    fn member_add_status(&self, cx: &mut Context<Self>) -> AnyElement {
        // What the picker says when it has no one to show.
        let contacts = self.session().map(|session| &session.users_state.contacts);
        let failed = contacts.is_some_and(|contacts| contacts.error().is_some());
        let (id, text) = if failed {
            (
                "g1-add-failed-contacts",
                keys::Q_PEOPLE_COULDN_T_LOAD_CONTACTS,
            )
        } else if contacts.is_some_and(|contacts| contacts.data().is_some()) {
            ("g1-add-none", keys::CONTACTS_NOT_FOUND)
        } else {
            ("g1-add-loading", keys::CONTACTS_LOADING)
        };
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(tr(text))
            .when(failed, |line| {
                line.child(
                    Button::new("g1-add-contacts-retry")
                        .label(tr(keys::Q_MONEY_RETRY))
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ask_member_add_contacts(cx);
                        })),
                )
            })
            .test_support()
            .into_any_element()
    }

    pub(super) fn submit_member_add(&mut self, cx: &mut Context<Self>) {
        let (chat_id, user_ids) = match self.admin.member_dialog.as_mut() {
            Some(dialog) => (dialog.chat_id, std::mem::take(&mut dialog.add_selected)),
            None => return,
        };
        if user_ids.is_empty() {
            return;
        }
        let (note, sent) = self.add_members(chat_id, &user_ids);
        // An add that did not go out keeps the picked contacts to try again.
        if !sent && let Some(dialog) = self.admin.member_dialog.as_mut() {
            dialog.add_selected = user_ids;
        }
        self.set_note(note);
        // TDLib sends `updateChatMember` to bots only: the add's own answer
        // (`failedToAddMembers`) drops the cached pages and marks the chat
        // stale, and `poll_live` refetches the open dialog's page then.
        self.refresh_member_dialog(cx);
    }

    /// Send the add; the note for it and whether it left.
    pub(super) fn add_members(
        &mut self,
        chat_id: quill::ids::ChatId,
        user_ids: &[i64],
    ) -> (StatusNote, bool) {
        let Some(live) = self.live.as_mut() else {
            return (
                StatusNote::info(tr(keys::Q_PEOPLE_ADDING_MEMBERS_NEEDS_A_LIVE)),
                false,
            );
        };
        match live.driver.add_chat_members(chat_id, user_ids) {
            Ok(Some(_)) => (StatusNote::silent(tr(keys::Q_PEOPLE_ADDING_MEMBERS)), true),
            // The last add is still out, or the right went.
            Ok(None) => (
                StatusNote::info(tr(keys::Q_PEOPLE_REQUEST_ALREADY_IN_FLIGHT)),
                false,
            ),
            Err(_) => (
                StatusNote::error(tr(keys::Q_PEOPLE_COULD_NOT_ADD_MEMBERS)),
                false,
            ),
        }
    }
}
