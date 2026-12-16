#![deny(clippy::indexing_slicing)]
use super::app::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::input::{Input, InputContentType};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::composer::should_send_on_enter;
use quill::lang::{keys, tr};
use quill::state::PasswordRecovery;
use quill::telegram::envelope::AuthorizationState;
use zeroize::Zeroize;
/// Slice A10: 2FA password recovery UI. "Forgot password?" on the auth
/// password screen sends `requestAuthenticationPasswordRecovery` (the code
/// is emailed); the screen switches to recovery-code entry, which submits
/// `recoverAuthenticationPassword`. The code is zeroized after the send and
/// never stored — the A2 rule (auth secrets ride the request JSON only).
///
/// Recovery checks the emailed code first via `checkAuthenticationPasswordRecoveryCode`,
/// then completes recovery with `recoverAuthenticationPassword` (removing 2FA so the
/// user can re-enable it in Settings → Two-Step Verification).
pub(crate) fn subscribe_recovery_input(
    input: &Entity<TextareaState>,
    window: &mut Window,
    cx: &mut Context<QuillApp>,
) {
    cx.subscribe_in(
        input,
        window,
        |this, state, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary, shift } = event {
                let marked = state.update(cx, |input, cx| input.marked_text_range(window, cx));
                if should_send_on_enter(
                    quill::composer::enter_event_from_kit(*shift, *secondary, marked),
                    // Recovery-code form: Enter always submits (not a chat
                    // composer — the send-key setting does not apply).
                    quill::composer::SendKeyMode::Enter,
                ) {
                    if this.recovery_code_verified() {
                        this.submit_recovery_code(window, cx);
                    } else {
                        this.verify_recovery_code(window, cx);
                    }
                }
            }
        },
    )
    .detach();
}

impl QuillApp {
    fn password_recovery_stage(&self) -> PasswordRecovery {
        self.session()
            .map(|session| session.auth_state.password_recovery)
            .unwrap_or_default()
    }

    /// The password screen asks for or has verified the emailed recovery code.
    pub(crate) fn recovery_code_step(&self) -> bool {
        matches!(
            self.password_recovery_stage(),
            PasswordRecovery::CodeSent
                | PasswordRecovery::CheckingCode(_)
                | PasswordRecovery::CodeVerified
        )
    }

    /// Whether `checkAuthenticationPasswordRecoveryCode` already verified the code.
    pub(crate) fn recovery_code_verified(&self) -> bool {
        self.password_recovery_stage() == PasswordRecovery::CodeVerified
    }

    /// Slice A10: start 2FA password recovery. No local cooldown: a
    /// too-early request fails server-side (429) and surfaces via
    /// `last_auth_error`.
    pub(crate) fn request_password_recovery(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if !matches!(
            live.driver.session.auth,
            AuthorizationState::WaitPassword {
                has_recovery_email: true
            }
        ) {
            return;
        }
        let Some(result) = self.send_auth(|driver| driver.request_password_recovery()) else {
            return;
        };
        match result {
            // The code step opens when the server answers `ok`
            // (`PasswordRecovery::CodeSent`); a refusal shows as the auth
            // error on the password step.
            Ok(_) => {
                self.auth_ui
                    .recovery_code_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
            Err(_) => {
                self.set_note(StatusNote::error(tr(
                    keys::Q_MISC_COULD_NOT_REQUEST_A_RECOVERY,
                )));
            }
        }
        cx.notify();
    }

    /// Step 1 of login 2FA recovery: verify the emailed code with TDLib's
    /// `checkAuthenticationPasswordRecoveryCode` before final recovery.
    pub(crate) fn verify_recovery_code(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if !matches!(
            live.driver.session.auth,
            AuthorizationState::WaitPassword { .. }
        ) {
            return;
        }
        let mut code = self
            .screen
            .auth_ui
            .recovery_code_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let result =
            self.send_auth(|driver| driver.check_authentication_password_recovery_code(&code));
        code.zeroize();
        let Some(result) = result else {
            return;
        };
        if result.is_err() {
            self.set_note(StatusNote::error(tr(
                keys::Q_MISC_COULD_NOT_SUBMIT_RECOVERY_CODE,
            )));
        }
        cx.notify();
    }

    /// Slice A10 / Step 2: submit the verified recovery code to `recoverAuthenticationPassword`.
    pub(crate) fn submit_recovery_code(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if !matches!(
            live.driver.session.auth,
            AuthorizationState::WaitPassword { .. }
        ) {
            return;
        }
        let mut code = self
            .screen
            .auth_ui
            .recovery_code_input
            .read(cx)
            .value()
            .to_string();
        let result = self.send_auth(|driver| driver.submit_recovery_code(&code));
        code.zeroize();
        let Some(result) = result else {
            return;
        };
        match result {
            // The field keeps the code until the step is done: a rejected
            // one is corrected, not retyped (`sync_auth_forms` clears it).
            Ok(_) => {
                self.set_note(StatusNote::silent(tr(
                    keys::Q_MISC_RECOVERY_CODE_SUBMITTED_2FA_WILL,
                )));
            }
            Err(_) => {
                self.set_note(StatusNote::error(tr(
                    keys::Q_MISC_COULD_NOT_SUBMIT_RECOVERY_CODE,
                )));
            }
        }
        cx.notify();
    }

    /// Slice A10: leave recovery-code entry, back to password entry.
    pub(crate) fn cancel_password_recovery(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            live.driver.session.cancel_password_recovery();
        }
        cx.notify();
    }

    /// Slice A10: the auth password-screen section — password entry, or
    /// recovery-code entry when `recovery_mode` is set. "Forgot password?"
    /// only appears when the server advertised a recovery email.
    pub(crate) fn auth_password_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let stage = self.password_recovery_stage();
        let recovery_mode = matches!(
            stage,
            PasswordRecovery::CodeSent
                | PasswordRecovery::CheckingCode(_)
                | PasswordRecovery::CodeVerified
        );
        let checking = matches!(stage, PasswordRecovery::CheckingCode(_));
        let verified = stage == PasswordRecovery::CodeVerified;
        let busy = self.auth_submit_busy() || checking;
        let has_recovery_email = matches!(
            self.current_auth(),
            AuthorizationState::WaitPassword {
                has_recovery_email: true
            }
        );
        if recovery_mode {
            let subtitle = if checking {
                tr(keys::Q_MISC_VERIFYING_RECOVERY_CODE)
            } else if verified {
                tr(keys::Q_MISC_RECOVERY_CODE_VERIFIED_ABOUT)
            } else {
                tr(keys::Q_MISC_RECOVERY_CODE_SENT_CHECK_YOUR)
            };
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .mt_2()
                        .font_semibold()
                        .text_sm()
                        .child(tr(keys::Q_MISC_RECOVERY_CODE)),
                )
                .child(
                    Textarea::new(&self.auth_ui.recovery_code_input)
                        .aria_label(tr(keys::Q_MISC_PASSWORD_RECOVERY_CODE))
                        .disabled(verified || checking)
                        .h(px(40.)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(subtitle),
                )
                .when(!verified, |col| {
                    col.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_MISC_SENT_SECURELY_TO_TELEGRAM)),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .when(!verified, |row| {
                            row.child(
                                Button::new("verify-recovery-code")
                                    .label(tr(keys::Q_PREFS_VERIFY_CODE))
                                    .primary()
                                    .disabled(busy)
                                    .loading(checking)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.verify_recovery_code(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("resend-recovery-code")
                                    .label(tr(keys::Q_MISC_RESEND_CODE))
                                    .ghost()
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.request_password_recovery(window, cx);
                                    })),
                            )
                        })
                        .when(verified, |row| {
                            row.child(
                                Button::new("submit-recovery-code")
                                    .label(tr(keys::Q_MISC_COMPLETE_RECOVERY))
                                    .primary()
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_recovery_code(window, cx);
                                    })),
                            )
                        })
                        .child(
                            Button::new("cancel-recovery")
                                .label(tr(keys::Q_MISC_BACK))
                                .ghost()
                                .disabled(checking)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel_password_recovery(cx);
                                })),
                        ),
                )
        } else {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    Input::new(&self.auth_ui.password_input)
                        .aria_label(tr(keys::Q_MISC_TWO_STEP_VERIFICATION_PASSWORD))
                        .content_type(InputContentType::Password)
                        .h(px(40.)),
                )
                .child(
                    Button::new("submit-password")
                        .label(tr(keys::CONTINUE))
                        .primary()
                        .w_full()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.submit_password(window, cx);
                        })),
                )
                .when(has_recovery_email, |this| {
                    this.child(
                        Button::new("forgot-password")
                            .label(tr(keys::Q_MISC_FORGOT_PASSWORD))
                            .ghost()
                            .disabled(busy)
                            .w_full()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.request_password_recovery(window, cx);
                            })),
                    )
                })
        }
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "auth_recovery_tests.rs"]
mod tests;
