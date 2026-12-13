//! Batch 4: what the server tells the user about the account — the
//! new-login alert (`updateUnconfirmedSession`, tdesktop's
//! "Someone just got access to your messages!" suggestion and its
//! "New Login Prevented" box), service notification popups
//! (`updateServiceNotification`) and the terms of service prompt
//! (`updateTermsOfService`, tdesktop `TermsBox`).

use super::super::a11y::A11yExt as _;
use super::super::account_state::OpenNotice;
use super::super::app::QuillApp;
use super::super::shell::{DialogKind, QuillShell};
use super::super::*;
use crate::ui::status_note::StatusNote;
use gpui_kit::accesskit::Live;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};
use quill::state::{LoginReview, prevented_login_message, unconfirmed_login_message};
use std::cell::Cell;
use std::rc::Rc;

/// Where the terms prompt is (tdesktop: the box, its "sorry" confirm and
/// the final "delete" warning).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TermsStage {
    /// The terms text, with where its age line stands.
    Terms(AgeLine),
    DeclineSorry,
    DeleteWarning,
}

/// The "I confirm that I am at least N" line of the terms text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AgeLine {
    #[default]
    Unticked,
    Ticked,
    /// Agree was pressed without the tick: the line asks for it.
    Missing,
}

impl Default for TermsStage {
    fn default() -> Self {
        Self::Terms(AgeLine::default())
    }
}

/// The prompt for one version of the terms (`terms_id`). Another version,
/// or none, replaces it whole: it opens on the terms text with nothing
/// ticked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TermsPrompt {
    terms_id: String,
    stage: TermsStage,
}

impl QuillApp {
    /// The stage of the prompt for terms `terms_id`.
    fn terms_stage(&self, terms_id: &str) -> TermsStage {
        match &self.auth_ui.terms_prompt {
            Some(prompt) if prompt.terms_id == terms_id => prompt.stage,
            _ => TermsStage::default(),
        }
    }

    fn set_terms_stage(&mut self, terms_id: &str, stage: TermsStage) {
        self.auth_ui.terms_prompt = Some(TermsPrompt {
            terms_id: terms_id.to_string(),
            stage,
        });
    }
}

/// Which notice the dialog shows now, most important first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AccountNotice {
    Terms,
    Service,
    LoginPrevented,
    Frozen,
    AgeVerify,
}

fn terms_sorry() -> &'static str {
    tr(keys::TERMS_UPDATE_SORRY)
}
fn terms_delete_warning() -> &'static str {
    tr(keys::Q_LEFTOVERS_TERMS_DELETE_WARNING)
}
fn prevented_warning() -> &'static str {
    tr(keys::UNCONFIRMED_AUTH_DENIED_WARNING)
}

impl QuillApp {
    /// The notice to show, if any.
    pub(crate) fn account_notice(&self) -> Option<AccountNotice> {
        let session = self.session()?;
        if session.settings.notices.terms.terms().is_some() {
            Some(AccountNotice::Terms)
        } else if !session.settings.notices.service.is_empty() {
            Some(AccountNotice::Service)
        } else if matches!(self.account_boxes.notice, OpenNotice::LoginPrevented(_)) {
            Some(AccountNotice::LoginPrevented)
        } else if self.account_boxes.notice == OpenNotice::Frozen && session.sync.freeze.is_some() {
            Some(AccountNotice::Frozen)
        } else if self.account_boxes.notice == OpenNotice::AgeVerify
            && session.sync.age_verification.is_some()
        {
            Some(AccountNotice::AgeVerify)
        } else {
            None
        }
    }

    /// Take the finished new-login review out of the reducer: "Yes" is a
    /// toast, "No" a box (tdesktop `ShowAuthToast`).
    pub(crate) fn drain_account_notices(&mut self) {
        // A notice whose condition cleared (the freeze lifted, the age check
        // done) is closed for good: it must not open again unasked when the
        // condition comes back.
        let condition = self.session().map(|session| {
            (
                session.sync.freeze.is_some(),
                session.sync.age_verification.is_some(),
            )
        });
        let (frozen, age_asked) = condition.unwrap_or_default();
        match self.account_boxes.notice {
            OpenNotice::Frozen if !frozen => self.account_boxes.notice.close(),
            OpenNotice::AgeVerify if !age_asked => self.account_boxes.notice.close(),
            _ => {}
        }
        // Terms accepted (here or on another device): the prompt is over.
        if self.auth_ui.terms_prompt.is_some()
            && self
                .session()
                .is_none_or(|session| session.settings.notices.terms.terms().is_none())
        {
            self.auth_ui.terms_prompt = None;
        }
        let outcome = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.settings.notices.review.take_outcome());
        match outcome {
            Some(LoginReview::Allowed) => {
                self.set_note(StatusNote::silent(tr(
                    keys::Q_OPS_NEW_LOGIN_ALLOWED_YOU_CAN,
                )));
            }
            // box-host: opened by an answer; review_new_login named the window
            Some(LoginReview::Prevented { places }) => {
                self.account_boxes.notice = OpenNotice::LoginPrevented(places);
            }
            None => {}
        }
    }

    /// "Someone just got access to your messages!" strip with the two
    /// answers, above the chat list (tdesktop's top-bar suggestion).
    pub(crate) fn unconfirmed_login_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notices = &self.session()?.settings.notices;
        if notices.unconfirmed_entries().is_empty() {
            return None;
        }
        self.unconfirmed_login_banner_body(cx)
    }

    /// `unconfirmed_login_banner` past its cheap check. A debug build reserves this
    /// builder's whole frame on entry, so frames that show nothing skip
    /// it (docs/decisions/main-thread-stack.md).
    /// The outer function repeats this body's first check; keep the two in step.
    #[inline(never)]
    fn unconfirmed_login_banner_body(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session()?;
        let notices = &session.settings.notices;
        if notices.unconfirmed_entries().is_empty() {
            return None;
        }
        let message = unconfirmed_login_message(notices.unconfirmed_entries());
        let busy = notices.review.busy();
        let error = notices.review.error().map(str::to_string);
        Some(
            div()
                .id("unconfirmed-login-banner")
                .role(Role::Region)
                .aria_label(tr(keys::UNCONFIRMED_AUTH_TITLE))
                .aria_description(message.clone())
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .px_3()
                .py_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().warning.opacity(0.1))
                .child(
                    div()
                        .font_semibold()
                        .text_sm()
                        .child(tr(keys::UNCONFIRMED_AUTH_TITLE)),
                )
                .child(
                    div()
                        .id("unconfirmed-login-message")
                        .role(Role::Label)
                        .aria_label(message.clone())
                        .text_sm()
                        .text_center()
                        .max_w(px(520.))
                        .child(message),
                )
                .when_some(error, |this, error| {
                    this.child(
                        div()
                            .id("unconfirmed-login-error")
                            .role(Role::Alert)
                            .aria_label(error.clone())
                            .a11y_live(Live::Assertive)
                            .text_xs()
                            .text_color(danger())
                            .child(error),
                    )
                })
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            Button::new("unconfirmed-login-yes")
                                .label(tr(keys::UNCONFIRMED_AUTH_CONFIRM))
                                .primary()
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.review_new_login(true, cx);
                                })),
                        )
                        .child(
                            Button::new("unconfirmed-login-no")
                                .label(tr(keys::UNCONFIRMED_AUTH_DENY))
                                .outline()
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.review_new_login(false, cx);
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    fn review_new_login(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        // "No" ends in the prevented-login box, which the answer sets; the
        // box opens only once the request went out, so a refused send does
        // not leave an empty box behind.
        if let Some(live) = self.live.as_mut() {
            let sent = live.driver.review_unconfirmed_sessions(confirmed).is_ok();
            if sent && !confirmed {
                self.open_box(DialogKind::AccountNotice);
            }
        } else if self.demo_session.is_some() {
            if !confirmed {
                self.open_box(DialogKind::AccountNotice);
            }
            if let Some(demo) = self.demo_session.as_mut() {
                demo.settings.notices.unconfirmed = None;
            }
            if !confirmed {
                self.account_boxes.notice =
                    OpenNotice::LoginPrevented(vec![tr(keys::Q_OPS_BERLIN_GERMANY_PIXEL_9).into()]);
            }
        }
        cx.notify();
    }

    /// Esc / backdrop: dismisses the front notice when it can be
    /// dismissed (the others wait for their own button).
    pub(crate) fn dismiss_account_notice(&mut self, cx: &mut Context<Self>) {
        match self.account_notice() {
            Some(AccountNotice::Service) => {
                // A force-logout notice ends in Log out and nothing else:
                // no close, Esc or backdrop pops it.
                let forced = self.session().is_some_and(|session| {
                    session
                        .settings
                        .notices
                        .service
                        .front()
                        .is_some_and(|notice| notice.is_force_logout())
                });
                if !forced && let Some(live) = self.live.as_mut() {
                    live.driver.session.dismiss_service_notice();
                } else if !forced && let Some(demo) = self.demo_session.as_mut() {
                    demo.dismiss_service_notice();
                }
            }
            Some(
                AccountNotice::LoginPrevented | AccountNotice::Frozen | AccountNotice::AgeVerify,
            ) => {
                self.account_boxes.notice.close();
            }
            _ => {}
        }
        cx.notify();
    }

    /// One dialog for the three notices; the front one is shown.
    pub(crate) fn build_account_notice_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::AccountNotice, |this, _, cx| {
                this.dismiss_account_notice(cx)
            });
        app.update(cx, |this, cx| {
            let notice = this.account_notice();
            let (title, body, footer, locked) = match notice {
                Some(AccountNotice::Terms) => this.terms_dialog_parts(cx),
                Some(AccountNotice::Service) => this.service_dialog_parts(cx),
                Some(AccountNotice::LoginPrevented) => this.prevented_dialog_parts(cx),
                Some(AccountNotice::Frozen) => this.frozen_dialog_parts(cx),
                Some(AccountNotice::AgeVerify) => this.age_verify_dialog_parts(cx),
                None => (
                    "".into(),
                    div().into_any_element(),
                    div().into_any_element(),
                    false,
                ),
            };
            let body = Rc::new(Cell::new(Some(body)));
            dialog
                .overlay(true)
                .when(locked, |d| {
                    d.close_button(false)
                        .overlay_closable(false)
                        .keyboard(false)
                })
                .title(crate::ui::shell::dialog_title(title))
                .content(crate::ui::shell::scrollable_dialog_content(
                    move |content, _, _| {
                        let body = body.take().unwrap_or_else(|| div().into_any_element());
                        content.child(body)
                    },
                ))
                .footer(footer)
                .on_close(on_close)
        })
    }

    fn terms_dialog_parts(
        &self,
        cx: &mut Context<Self>,
    ) -> (SharedString, AnyElement, AnyElement, bool) {
        let session = self.session();
        let terms = session
            .as_ref()
            .and_then(|s| s.settings.notices.terms.terms().cloned());
        let Some(terms) = terms else {
            return (
                "".into(),
                div().into_any_element(),
                div().into_any_element(),
                true,
            );
        };
        let in_flight = session
            .as_ref()
            .is_some_and(|s| s.settings.notices.terms.is_accepting());
        let error = session
            .as_ref()
            .and_then(|s| s.settings.notices.terms.error().map(str::to_string));
        let terms_id = terms.id.clone();
        let busy_delete = session.as_ref().is_some_and(|s| s.settings.account_busy());
        let account_error = session
            .as_ref()
            .and_then(|s| s.settings.account_error().map(str::to_string));
        match self.terms_stage(&terms.id) {
            TermsStage::Terms(age) => {
                let min_age = terms.min_user_age;
                let mut body = div().flex().flex_col().gap_3().child(
                    div()
                        .id("terms-text")
                        .text_sm()
                        .max_h(px(320.))
                        .overflow_y_scroll()
                        .child(terms.text.clone()),
                );
                if min_age > 0 {
                    body = body.child(
                        Checkbox::new("terms-age")
                            .label(tr_with(
                                keys::Q_OPS_I_CONFIRM_THAT_I_AM,
                                &[("min_age", &min_age.to_string())],
                            ))
                            .checked(age == AgeLine::Ticked)
                            .on_click({
                                let terms_id = terms_id.clone();
                                cx.listener(move |this, &on: &bool, _, cx| {
                                    this.set_terms_stage(
                                        &terms_id,
                                        TermsStage::Terms(if on {
                                            AgeLine::Ticked
                                        } else {
                                            AgeLine::Unticked
                                        }),
                                    );
                                    cx.notify();
                                })
                            }),
                    );
                    if age == AgeLine::Missing {
                        body = body.child(
                            div()
                                .text_xs()
                                .text_color(danger())
                                .child(tr(keys::Q_OPS_CONFIRM_YOUR_AGE_TO_CONTINUE)),
                        );
                    }
                }
                if let Some(error) = error {
                    body = body.child(div().text_xs().text_color(danger()).child(error));
                }
                let footer = div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("terms-decline")
                            .label(tr(keys::CALL_DECLINE))
                            .ghost()
                            .disabled(in_flight)
                            .on_click({
                                let terms_id = terms_id.clone();
                                cx.listener(move |this, _, _, cx| {
                                    this.set_terms_stage(&terms_id, TermsStage::DeclineSorry);
                                    cx.notify();
                                })
                            }),
                    )
                    .child(
                        Button::new("terms-agree")
                            .label(if in_flight {
                                tr(keys::Q_OPS_WORKING)
                            } else {
                                tr(keys::Q_OPS_AGREE_CONTINUE)
                            })
                            .primary()
                            .disabled(in_flight)
                            .on_click({
                                let terms_id = terms_id.clone();
                                cx.listener(move |this, _, _, cx| {
                                    if min_age > 0 && age != AgeLine::Ticked {
                                        this.set_terms_stage(
                                            &terms_id,
                                            TermsStage::Terms(AgeLine::Missing),
                                        );
                                    } else if let Some(live) = this.live.as_mut() {
                                        // A failed send lands in `terms`,
                                        // which the box draws.
                                        let _ = live.driver.accept_terms();
                                    } else if let Some(demo) = this.demo_session.as_mut() {
                                        demo.settings.notices.terms.dismiss();
                                    }
                                    cx.notify();
                                })
                            }),
                    );
                (
                    tr(keys::Q_OPS_TERMS_OF_SERVICE).into(),
                    body.into_any_element(),
                    footer.into_any_element(),
                    true,
                )
            }
            TermsStage::DeclineSorry => {
                let body = div().text_sm().child(terms_sorry());
                let footer = div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("terms-sorry-back")
                            .label(tr(keys::Q_OPS_BACK))
                            .primary()
                            .on_click({
                                let terms_id = terms_id.clone();
                                cx.listener(move |this, _, _, cx| {
                                    this.set_terms_stage(&terms_id, TermsStage::default());
                                    cx.notify();
                                })
                            }),
                    )
                    .child(
                        Button::new("terms-sorry-delete")
                            .label(tr(keys::Q_OPS_DECLINE_DELETE))
                            .ghost()
                            .on_click({
                                let terms_id = terms_id.clone();
                                cx.listener(move |this, _, _, cx| {
                                    this.set_terms_stage(&terms_id, TermsStage::DeleteWarning);
                                    cx.notify();
                                })
                            }),
                    );
                (
                    tr(keys::Q_OPS_TERMS_OF_SERVICE).into(),
                    body.into_any_element(),
                    footer.into_any_element(),
                    true,
                )
            }
            TermsStage::DeleteWarning => {
                let mut body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_sm().child(terms_delete_warning()));
                if let Some(error) = account_error {
                    body = body.child(div().text_xs().text_color(danger()).child(error));
                }
                let footer = div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("terms-delete-back")
                            .label(tr(keys::Q_OPS_BACK))
                            .primary()
                            .disabled(busy_delete)
                            .on_click({
                                let terms_id = terms_id.clone();
                                cx.listener(move |this, _, _, cx| {
                                    this.set_terms_stage(&terms_id, TermsStage::DeclineSorry);
                                    cx.notify();
                                })
                            }),
                    )
                    .child(
                        Button::new("terms-delete-now")
                            .label(if busy_delete {
                                tr(keys::Q_OPS_DELETING)
                            } else {
                                tr(keys::Q_OPS_DELETE_NOW)
                            })
                            .danger()
                            .disabled(busy_delete)
                            .on_click(cx.listener(|this, _, _, cx| {
                                // TDLib: declined terms must call
                                // `deleteAccount` with this reason.
                                // A send that did not go out says so in the box
                                // (`account_error`), so Delete now can be pressed again.
                                if let Some(live) = this.live.as_mut()
                                    && live
                                        .driver
                                        .delete_account(tr(keys::Q_OPS_DECLINE_TOS_UPDATE), "")
                                        .is_err()
                                {
                                    live.driver.session.settings.account_write =
                                        quill::state::AccountWrite::Refused(
                                            tr(keys::Q_PEOPLE_COULDNT_REACH_TELEGRAM_TRY_AGAIN)
                                                .to_string(),
                                        );
                                }
                                cx.notify();
                            })),
                    );
                (
                    tr(keys::Q_OPS_TERMS_OF_SERVICE).into(),
                    body.into_any_element(),
                    footer.into_any_element(),
                    true,
                )
            }
        }
    }

    fn service_dialog_parts(
        &self,
        cx: &mut Context<Self>,
    ) -> (SharedString, AnyElement, AnyElement, bool) {
        let notice = self
            .session()
            .and_then(|s| s.settings.notices.service.front().cloned());
        let Some(notice) = notice else {
            return (
                "".into(),
                div().into_any_element(),
                div().into_any_element(),
                false,
            );
        };
        let force_logout = notice.is_force_logout();
        let body = div()
            .id("service-notice-text")
            .text_sm()
            .child(notice.text.clone());
        let footer = if force_logout {
            div().flex().justify_end().child(
                Button::new("service-notice-logout")
                    .label(tr(keys::Q_OPS_LOG_OUT))
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| {
                        // The notice goes once the logout is on its way; a
                        // logout that could not be sent leaves it, with the
                        // reason, so the user can press again.
                        // An account that is no longer signed in (already
                        // logging out, closed) has nothing to log out of:
                        // the notice goes, or it could never be dismissed.
                        let sent = this.live.as_mut().map(|live| {
                            if !matches!(
                                live.driver.session.auth,
                                quill::telegram::envelope::AuthorizationState::Ready
                            ) {
                                live.driver.session.dismiss_service_notice();
                                return Ok(());
                            }
                            let sent = live.driver.request_logout().map(|_| ());
                            if sent.is_ok() {
                                live.driver.session.dismiss_service_notice();
                            }
                            sent
                        });
                        if sent.is_some_and(|sent| sent.is_err()) {
                            this.set_note(StatusNote::error(tr(keys::Q_OPS_LOGOUT_FAILED)));
                        }
                        cx.notify();
                    })),
            )
        } else {
            div().flex().justify_end().child(
                Button::new("service-notice-ok")
                    .label(tr(keys::BOX_OK))
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(live) = this.live.as_mut() {
                            live.driver.session.dismiss_service_notice();
                        } else if let Some(demo) = this.demo_session.as_mut() {
                            demo.dismiss_service_notice();
                        }
                        cx.notify();
                    })),
            )
        };
        (
            tr(keys::Q_OPS_TELEGRAM).into(),
            body.into_any_element(),
            footer.into_any_element(),
            force_logout,
        )
    }

    fn prevented_dialog_parts(
        &self,
        cx: &mut Context<Self>,
    ) -> (SharedString, AnyElement, AnyElement, bool) {
        let places = match &self.account_boxes.notice {
            OpenNotice::LoginPrevented(places) => places.clone(),
            _ => Vec::new(),
        };
        let title = if places.len() == 1 {
            tr(keys::Q_OPS_NEW_LOGIN_PREVENTED)
        } else {
            tr(keys::Q_OPS_NEW_LOGINS_PREVENTED)
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_sm().child(prevented_login_message(&places)))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(danger())
                    .child(prevented_warning()),
            );
        let footer = div().flex().justify_end().child(
            Button::new("login-prevented-ok")
                .label(tr(keys::BOX_OK))
                .primary()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.account_boxes.notice.close();
                    cx.notify();
                })),
        );
        (
            title.into(),
            body.into_any_element(),
            footer.into_any_element(),
            false,
        )
    }
}

crate::ui::shell::register_dialogs! {
    /// Batch 4: terms of service, server service popups and the
    /// "New Login Prevented" follow-up.
    AccountNotice => DialogSpec::new(
        // Batch 4: what the server says about the account comes first.
        100,
        |app| app.account_notice().is_some(),
        QuillApp::build_account_notice_dialog,
    )
    .close(|app, _, cx| app.dismiss_account_notice(cx)),
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "account_notices_tests.rs"]
mod tests;
