//! contacts list, import/add dialogs.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_row::chat_avatar;
use super::chat_row::{RowTextStyle, row_body, row_lines};
use super::pressable::PressableDiv;
use super::shell::{DialogKind, QuillShell};
use super::*;
use crate::ui::chat_list_state::SidebarTab;
use crate::ui::dialogs::AddContactStage;
use crate::ui::line_room::LineRoom;
use crate::ui::status_note::StatusNote;
use crate::ui::user_error::user_error_for;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};
use quill::state::{ContactRow, InfoPanelTarget};
use quill::style::RowLines;

impl QuillApp {
    /// kit Phase 2 (redo): import contacts hosted in a kit `Dialog` via
    /// `window.open_dialog`. Esc / backdrop / ✕ clear state via `on_close`.
    pub(super) fn build_import_contacts_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::ImportContacts, |this, _, cx| {
                this.close_import_contacts_dialog(cx);
            });
        app.update(cx, |this, cx| {
            let dialog = dialog
                .overlay(true)
                .title(crate::ui::shell::dialog_title(tr(
                    keys::Q_PEOPLE_IMPORT_CONTACTS,
                )));
            let Some(dialog_state) = this.dialogs.import_contacts_dialog.as_ref() else {
                return dialog.on_close(on_close);
            };
            let view = dialog_state.stage.view();
            let can_import = view.can_import();
            let body = Self::import_contacts_body(view, cx).into_any_element();
            let footer = div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("import-contacts-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_import_contacts_dialog(cx);
                            this.close_kit_dialog_if_done(DialogKind::ImportContacts, window, cx);
                        })),
                )
                .child(
                    Button::new("import-contacts-submit")
                        .label(tr(keys::Q_PEOPLE_IMPORT))
                        .primary()
                        .disabled(!can_import)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.submit_import_contacts_dialog(window, cx);
                            this.close_kit_dialog_if_done(DialogKind::ImportContacts, window, cx);
                        })),
                );
            dialog
                .content(crate::ui::shell::one_shot_dialog_content(
                    body.into_any_element(),
                ))
                .footer(footer)
                .on_close(on_close)
        })
    }

    /// kit Phase 2 (redo): add contact hosted in a kit `Dialog` via
    /// `window.open_dialog`. Esc / backdrop / ✕ clear state via `on_close`.
    pub(super) fn build_add_contact_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let new_contact = app
            .read(cx)
            .dialogs
            .add_contact_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.user_id == 0);
        if new_contact {
            return Self::build_new_contact_dialog(app, shell, dialog, cx);
        }
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::AddContact, |this, _, cx| {
                this.close_add_contact_dialog(cx);
            });
        app.update(cx, |this, cx| {
            let Some(dialog_state) = this.dialogs.add_contact_dialog.as_ref() else {
                return dialog
                    .overlay(true)
                    .title(crate::ui::shell::dialog_title(tr(
                        keys::Q_PEOPLE_ADD_CONTACT,
                    )))
                    .on_close(on_close);
            };
            let name = this
                .session()
                .and_then(|s| s.user(dialog_state.user_id))
                .map(|u| u.display_name())
                .unwrap_or_else(|| {
                    tr_with(
                        keys::Q_PEOPLE_USER,
                        &[("user_id", &dialog_state.user_id.to_string())],
                    )
                });
            let body = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(keys::Q_PEOPLE_PHONE_NUMBER)),
                        )
                        .child(
                            Textarea::new(&dialog_state.phone_input)
                                .aria_label(tr(keys::Q_PEOPLE_PHONE_NUMBER))
                                .h(px(40.)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(keys::Q_PEOPLE_FIRST_NAME)),
                        )
                        .child(
                            Textarea::new(&dialog_state.first_name_input)
                                .aria_label(tr(keys::Q_PEOPLE_FIRST_NAME))
                                .h(px(40.)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(keys::Q_PEOPLE_LAST_NAME)),
                        )
                        .child(
                            Textarea::new(&dialog_state.last_name_input)
                                .aria_label(tr(keys::Q_PEOPLE_LAST_NAME))
                                .h(px(40.)),
                        ),
                )
                .children(this.contact_photo_rows(
                    dialog_state.user_id,
                    crate::ui::profile_panels::contact_photo_rows::PhotoRowsHost::AddContact,
                    cx,
                ))
                .into_any_element();
            let stage = dialog_state.stage.clone();
            let saving = matches!(stage, AddContactStage::Saving(_));
            let body = match stage {
                AddContactStage::Failed(line) => div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .id("add-contact-error")
                            .text_xs()
                            .text_color(danger_dark())
                            .child(line),
                    )
                    .child(body)
                    .into_any_element(),
                _ => body,
            };
            let footer = div()
                .flex()
                .gap_2()
                .child(
                    Button::new("add-contact-submit")
                        .label(tr(keys::Q_PEOPLE_ADD_CONTACT))
                        .loading(saving)
                        .disabled(saving)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.submit_add_contact_dialog(window, cx);
                            this.close_kit_dialog_if_done(DialogKind::AddContact, window, cx);
                        })),
                )
                .child(
                    Button::new("add-contact-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_add_contact_dialog(cx);
                            this.close_kit_dialog_if_done(DialogKind::AddContact, window, cx);
                        })),
                );
            dialog
                .overlay(true)
                .title(crate::ui::shell::dialog_title(tr_with(
                    keys::NEW_CONTACT_ADD_NAME,
                    &[("user", &name.to_string())],
                )))
                .content(crate::ui::shell::one_shot_dialog_content(
                    body.into_any_element(),
                ))
                .footer(footer)
                .on_close(on_close)
        })
    }

    /// The Contacts tab is open over a list a contact change invalidated
    /// (add, delete, import, clear outdate it): fetch it again, so
    /// the tab does not sit on "Loading contacts..." with nothing in
    /// flight. Without sync the tab keeps its last list, but it still
    /// needs one. A send that fails ends the loading with Retry.
    pub(in crate::ui) fn refetch_open_contacts(&mut self) {
        if self.chat_list.tab != SidebarTab::Contacts {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            live.driver.refetch_invalidated_contacts();
        }
    }

    pub(super) fn retry_contacts(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut()
            && let Err(err) = live.driver.fetch_contacts()
        {
            self.set_note(StatusNote::error(user_error_for(
                keys::Q_NOTES_FAILED_CONTACTS,
                &err,
            )));
        }
        cx.notify();
    }

    /// Contacts list for the Contacts tab: loading / error / empty / rows
    /// under their section headers. A tap opens the user info panel. The
    /// items are direct children of the scroll container, at the fixed
    /// heights `quill::contacts_index` uses for the index bar.
    pub(super) fn contacts_list(
        &self,
        items: Vec<quill::contacts_index::ListItem>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use quill::contacts_index::{HEADER_HEIGHT, ListItem, ROW_SPACE};
        let failed = self
            .session()
            .is_some_and(|s| s.users_state.contacts.error().is_some());
        let loading = self
            .session()
            .is_some_and(|s| s.users_state.contacts.data().is_none())
            && !failed;
        let note = |text: &'static str, cx: &mut Context<Self>| {
            div()
                .px_2()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        };
        let mut list = div()
            .id("contacts-list")
            .role(gpui_kit::Role::Group)
            .a11y_tag(quill::agent::ui_driver::redact::PART_RESULTS)
            .flex()
            .flex_col();
        if failed {
            list = list
                .child(note(tr(keys::Q_PEOPLE_COULDN_T_LOAD_CONTACTS), cx))
                .child(
                    Button::new("contacts-retry")
                        .label(tr(keys::Q_PEOPLE_RETRY))
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.retry_contacts(cx);
                        })),
                );
        } else if loading {
            list = list.child(note(tr(keys::Q_PEOPLE_LOADING_CONTACTS), cx));
        } else if items.is_empty() {
            let searching = !self
                .chat_list
                .global
                .contacts_search
                .read(cx)
                .value()
                .trim()
                .is_empty();
            list = list.child(note(
                if searching {
                    tr(keys::CONTACTS_NOT_FOUND)
                } else {
                    tr(keys::Q_PEOPLE_NO_CONTACTS_YET)
                },
                cx,
            ));
        } else {
            for item in items {
                list = list.child(match item {
                    ListItem::Header(letter) => div()
                        .h(px(HEADER_HEIGHT))
                        .px_2()
                        .flex()
                        .items_end()
                        .pb_1()
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().primary)
                        .child(letter.to_string())
                        .into_any_element(),
                    ListItem::Contact(row) => div()
                        .py(px(ROW_SPACE))
                        .child(self.contact_row(&row, cx))
                        .into_any_element(),
                });
            }
        }
        list
    }

    /// Slice A6: set the local "Sync contacts" switch to the requested
    /// value, persist it to `contacts_prefs.json`, and refresh (or
    /// freeze) the tab.
    pub(super) fn set_contact_sync(&mut self, on: bool, cx: &mut Context<Self>) {
        let next = on;
        if let Some(live) = self.live.as_mut() {
            // Not saved, so not switched: the switch and the file agree
            // after a restart too.
            if let Err(err) = live.driver.set_contact_sync(next) {
                self.screen.connection.set_note_for(
                    &self.screen.windows,
                    StatusNote::error(tr_with(
                        keys::Q_PEOPLE_COULDNT_SAVE_CONTACT_PREFS,
                        &[("err", &err.to_string())],
                    )),
                );
                cx.notify();
                return;
            }
            if next && live.driver.session.users_state.contacts.data().is_none() {
                // Re-enable refetches the server list so the tab
                // converges with TDLib immediately.
                if let Err(err) = live.driver.fetch_contacts() {
                    self.set_note(StatusNote::error(user_error_for(
                        keys::Q_NOTES_FAILED_CONTACTS,
                        &err,
                    )));
                }
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            // Demo mode — flip the in-memory pref so the toggle visibly
            // works in screenshots.
            session.settings.contact_prefs.sync_enabled = next;
        }
        cx.notify();
    }

    pub(super) fn contact_row(&self, row: &ContactRow, cx: &mut Context<Self>) -> impl IntoElement {
        let m = self.shape();
        let sizes = m.contact_sizes();
        let user_id = row.user_id;
        let name = row.name.clone();
        let status = row.status_text.clone();
        let photo = self
            .session()
            .and_then(|s| s.user_photo_path(user_id))
            .and_then(|path| {
                quill::local_path::sandboxed_display_path(path, &self.media_display_roots())
            });
        let selected = self.session().and_then(|s| s.users_state.open_info_panel)
            == Some(InfoPanelTarget::User(user_id));
        // A right-to-left name stays beside the photo: the text is as wide
        // as it needs, also where its lines have fixed places.
        let line = |text: Div| match m.chat_row_lines {
            RowLines::Centred => text,
            RowLines::Fixed => div().flex().child(text.min_w_0()),
        };
        let online = self
            .session()
            .and_then(|s| s.user(user_id))
            .is_some_and(|user| !user.is_bot && user.status.is_online());
        div()
            .id(("contact-row", user_id as u64))
            .test_support()
            .a11y_tag(quill::agent::ui_driver::redact::chat_tag(user_id))
            .h(px(sizes.height))
            .px(px(sizes.side_padding))
            .flex()
            .items_center()
            .rounded(self.list_row_corners(cx))
            .role(gpui_kit::Role::Button)
            .aria_label(format!("{} · {}", name, status))
            .tab_index(0)
            .cursor_pointer()
            .pressable(cx.theme())
            .bg(if selected {
                cx.theme().accent.opacity(0.15)
            } else {
                cx.theme().sidebar
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_user_panel(user_id, window, cx);
            }))
            .child(
                row_body(&m, &sizes, px(sizes.height))
                    .child(super::chat_row::with_presence_dot(
                        chat_avatar(&name, photo.as_deref(), sizes.photo),
                        online,
                        sizes.online,
                        cx,
                    ))
                    .child(row_lines(
                        &m,
                        &sizes,
                        [
                            line(
                                div()
                                    .row_text(sizes.name)
                                    .truncate()
                                    .line_room(sizes.name.size, sizes.line)
                                    .child(super::bidi_line::name_line(name)),
                            ),
                            line(
                                div()
                                    .row_text(sizes.preview)
                                    .truncate()
                                    .text_color(if online {
                                        cx.theme().primary
                                    } else {
                                        cx.theme().muted_foreground
                                    })
                                    .child(status),
                            ),
                        ],
                    )),
            )
    }

    pub(super) fn open_add_contact_dialog(
        &mut self,
        user_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (phone, first, last) = self
            .session()
            .and_then(|s| s.user(user_id))
            .map(|u| {
                (
                    u.phone_number.clone(),
                    u.first_name.clone(),
                    u.last_name.clone(),
                )
            })
            .unwrap_or_default();
        self.dialogs.add_contact_dialog = Some(AddContactDialog::new(
            window, cx, user_id, &phone, &first, &last,
        ));
        self.open_box(DialogKind::AddContact);
        if let Some(dialog) = &self.dialogs.add_contact_dialog {
            dialog
                .phone_input
                .update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    /// The add-contact dialog prefilled from a shared contact card (the
    /// account may be unknown to the session, so the card's own phone and
    /// names are used).
    pub(super) fn open_add_contact_dialog_for(
        &mut self,
        user_id: i64,
        phone: &str,
        first: &str,
        last: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialogs.add_contact_dialog = Some(AddContactDialog::new(
            window, cx, user_id, phone, first, last,
        ));
        self.open_box(DialogKind::AddContact);
        if let Some(dialog) = &self.dialogs.add_contact_dialog {
            dialog
                .phone_input
                .update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    /// Poll-loop half: the Add Contact box's request answered. The box
    /// closes when the contact is added and shows the refusal when it is not.
    pub(super) fn settle_add_contact(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(AddContactStage::Saving(request)) = self
            .dialogs
            .add_contact_dialog
            .as_ref()
            .map(|d| d.stage.clone())
        else {
            return false;
        };
        // A request the session no longer knows, with no answer kept, is
        // lost (a reset, or more than the kept answers came meanwhile): the
        // box shows the refusal and Add tries again, never a spinner.
        let answer = self.session_mut().and_then(|s| {
            s.chat_list.dialog_answers.take(request).or_else(|| {
                s.requests.get(request).is_none().then(|| {
                    quill::state::DialogAnswer::Failed(tr(keys::Q_OPS_ERR_REQUEST_LOST).to_string())
                })
            })
        });
        let Some(answer) = answer else {
            return false;
        };
        match answer {
            quill::state::DialogAnswer::Failed(line) => {
                if let Some(dialog) = self.dialogs.add_contact_dialog.as_mut() {
                    dialog.stage = AddContactStage::Failed(line);
                }
            }
            quill::state::DialogAnswer::Done
            | quill::state::DialogAnswer::Checked(_)
            | quill::state::DialogAnswer::LimitHit => {
                self.dialogs.add_contact_dialog = None;
                self.set_note(StatusNote::silent(tr(keys::Q_PEOPLE_CONTACT_ADD_REQUESTED)));
            }
        }
        cx.notify();
        true
    }

    pub(super) fn close_add_contact_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialogs.add_contact_dialog = None;
        if let Some(live) = self.live.as_mut() {
            live.driver.forget_new_contact();
        }
        cx.notify();
    }

    /// Submit the add-contact dialog. The phone field is required —
    /// `addContact` needs an `importedContact`, and Quill does not offer
    /// adding by bare user id.
    pub(super) fn submit_add_contact_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = self
            .dialogs
            .add_contact_dialog
            .as_ref()
            .and_then(|dialog| dialog.draft(cx));
        let Some((user_id, phone, first, last)) = draft else {
            self.set_note(StatusNote::silent(tr(keys::Q_PEOPLE_ENTER_A_NAME_OR_PHONE)));
            cx.notify();
            return;
        };
        if let Some(dialog) = self.dialogs.add_contact_dialog.as_ref()
            && matches!(dialog.stage, AddContactStage::Saving(_))
        {
            // The first Add is still waiting for its answer.
            return;
        }
        if let Some(live) = self.live.as_mut() {
            match live.driver.add_contact(user_id, &phone, &first, &last) {
                // The box stays until its own request answers.
                Ok(Some(request)) => {
                    if let Some(dialog) = self.dialogs.add_contact_dialog.as_mut() {
                        dialog.stage = AddContactStage::Saving(request);
                    }
                }
                Ok(None) => {
                    self.dialogs.add_contact_dialog = None;
                }
                Err(err) => {
                    self.set_note(StatusNote::error(user_error_for(
                        keys::Q_NOTES_FAILED_ADD_CONTACT,
                        &err,
                    )));
                }
            }
        } else {
            // Demo: no driver — just close.
            self.dialogs.add_contact_dialog = None;
            self.set_note(StatusNote::silent(tr(keys::Q_PEOPLE_CONTACT_ADD_REQUESTED)));
        }
        let _ = window;
        cx.notify();
    }
}

crate::ui::shell::register_dialogs! {
    ImportContacts => DialogSpec::new(
        5900,
        |app| app.dialogs.import_contacts_dialog.is_some(),
        QuillApp::build_import_contacts_dialog,
    )
    .close(|app, _, cx| app.close_import_contacts_dialog(cx)),

    AddContact => DialogSpec::new(
        6200,
        |app| app.dialogs.add_contact_dialog.is_some(),
        QuillApp::build_add_contact_dialog,
    )
    .close(|app, _, cx| app.close_add_contact_dialog(cx)),
}
