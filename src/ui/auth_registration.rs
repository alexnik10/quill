#![deny(clippy::indexing_slicing)]
use super::app::QuillApp;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};
use quill::telegram::envelope::AuthorizationState;
use zeroize::Zeroize;

impl QuillApp {
    pub(super) fn registration_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let AuthorizationState::WaitRegistration { terms } = self.current_auth() else {
            return div().into_any_element();
        };
        let accepted = terms.is_none() || self.auth_ui.registration.is_accepted();
        let pending = self.auth_submit_busy();
        let mut form = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                Textarea::new(&self.auth_ui.registration_first_input)
                    .aria_label(tr(keys::Q_MISC_FIRST_NAME)),
            )
            .child(
                Textarea::new(&self.auth_ui.registration_last_input)
                    .aria_label(tr(keys::Q_MISC_LAST_NAME)),
            );
        if let Some(terms) = terms {
            let label = if terms.min_user_age > 0 {
                tr_with(
                    keys::Q_MISC_I_ACCEPT_THESE_TERMS_AND,
                    &[("min_user_age", &terms.min_user_age.to_string())],
                )
            } else {
                tr(keys::Q_MISC_I_ACCEPT_THESE_TERMS).into()
            };
            form = form
                .child(
                    div()
                        .id("registration-terms")
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .with_scrollbar()
                        .text_sm()
                        .child(terms.text.clone()),
                )
                .child(
                    Checkbox::new("accept-registration-terms")
                        .label(label)
                        .checked(accepted)
                        .disabled(pending)
                        .on_click(cx.listener(move |this, &on: &bool, _, cx| {
                            this.auth_ui.registration.tick(&terms, on);
                            cx.notify();
                        })),
                );
        }
        form.child(
            Checkbox::new("registration-notify-contacts")
                .label(tr(keys::Q_MISC_NOTIFY_MY_CONTACTS_THAT_I))
                .checked(self.auth_ui.registration_notify_contacts)
                .disabled(pending)
                .on_click(cx.listener(|this, &on, _, cx| {
                    this.auth_ui.registration_notify_contacts = on;
                    cx.notify();
                })),
        )
        .child(
            Button::new("create-telegram-account")
                .label(if pending {
                    tr(keys::Q_MISC_CREATING_ACCOUNT)
                } else {
                    tr(keys::Q_MISC_CREATE_ACCOUNT)
                })
                .disabled(!accepted || pending)
                .on_click(cx.listener(|this, _, window, cx| this.submit_registration(window, cx))),
        )
        .into_any_element()
    }

    fn submit_registration(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.live.is_none() {
            return;
        }
        let mut first = self
            .screen
            .auth_ui
            .registration_first_input
            .read(cx)
            .value()
            .to_string();
        let mut last = self
            .screen
            .auth_ui
            .registration_last_input
            .read(cx)
            .value()
            .to_string();
        let terms = self.screen.auth_ui.registration.accepted_terms().cloned();
        let notify = self.screen.auth_ui.registration_notify_contacts;
        let result =
            self.send_auth(|driver| driver.register_user(&first, &last, terms.as_ref(), notify));
        first.zeroize();
        last.zeroize();
        let Some(result) = result else {
            return;
        };
        self.screen.connection.set_note_for(
            &self.screen.windows,
            match result {
                // The name and the accepted terms stay until the step is done
                // (`sync_auth_forms`; the poll drops the terms with it).
                Ok(_) => {
                    StatusNote::silent(tr(keys::Q_MISC_REGISTRATION_SUBMITTED_WAITING_FOR_TELEGRAM))
                }
                Err(_) => StatusNote::error(tr(keys::Q_MISC_COULD_NOT_REGISTER_CHECK_YOUR)),
            },
        );
        cx.notify();
    }
}
