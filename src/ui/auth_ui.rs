//! auth screens (phone/code/password/QR).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::signin_ui::PhoneStep;
use crate::ui::connect_ui::ConnectStage;
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::telegram::envelope::AuthorizationState;
use smallvec::SmallVec;
use std::sync::Arc;
use zeroize::Zeroize;
impl QuillApp {
    /// A sign-in request through the driver, unless a submit is out
    /// already (`None`, nothing sent); a send that went out holds the
    /// submit busy until its answer.
    pub(super) fn send_auth<E>(
        &mut self,
        send: impl FnOnce(
            &mut quill::connect::ConnectDriver<quill::connect::LiveSender>,
        ) -> Result<quill::ids::RequestId, E>,
    ) -> Option<Result<quill::ids::RequestId, E>> {
        let live = self.live.as_mut()?;
        let screen = self.screen.epoch;
        let busy = self
            .screen
            .auth_ui
            .submit
            .is_out(&live.driver.session.requests, screen);
        self.screen
            .auth_ui
            .submit
            .send(busy, screen, || send(&mut live.driver))
    }

    /// A sign-in submit is out: Enter in a field must not send a second one
    /// (the buttons are disabled by the same answer).
    pub(super) fn auth_submit_busy(&self) -> bool {
        self.live.as_ref().is_some_and(|live| {
            self.auth_ui
                .submit
                .is_out(&live.driver.session.requests, self.screen.epoch)
        })
    }

    pub(super) fn cycle_auth(&mut self, cx: &mut Context<Self>) {
        if self.live.is_some() {
            return;
        }
        self.auth_demo.stage = ConnectStage::Shown(match &self.auth_demo.stage.auth() {
            AuthorizationState::WaitPhoneNumber => AuthorizationState::WaitCode {
                code_length: Some(5),
                delivery: Default::default(),
            },
            AuthorizationState::WaitCode { .. } => AuthorizationState::WaitPassword {
                has_recovery_email: true,
            },
            AuthorizationState::WaitPassword { .. } => AuthorizationState::WaitPremiumPurchase {
                premium_day_count: 0,
                support_email_address: String::new(),
                support_email_subject: String::new(),
            },
            AuthorizationState::WaitPremiumPurchase { .. } => AuthorizationState::Ready,
            AuthorizationState::Ready => AuthorizationState::WaitPhoneNumber,
            other => other.clone(),
        });
        cx.notify();
    }

    pub(super) fn submit_email(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auth_submit_busy() {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let mut email = self.screen.auth_ui.email_input.read(cx).value().to_string();
        let result = live.driver.submit_email(&email);
        self.screen.auth_ui.submit.sent(&result, self.screen.epoch);
        email.zeroize();
        // The field keeps the address until the step is done: a rejected
        // one is corrected, not retyped (`sync_auth_forms` clears it).
        self.set_note(match result {
            Ok(_) => StatusNote::silent(tr(keys::Q_NOTES_EMAIL_SUBMITTED)),
            Err(_) => StatusNote::error(tr(keys::Q_NOTES_COULDNT_SUBMIT_THE_EMAIL)),
        });
        let _ = window;
        cx.notify();
    }

    /// Per frame: a form whose step is over is emptied. The values stay
    /// while the step does, so a rejected send does not cost the user what
    /// they typed.
    pub(super) fn sync_auth_forms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let auth = self.current_auth();
        self.screen.auth_ui.submit.settle(
            self.live.as_ref().map(|live| &live.driver.session.requests),
            self.screen.epoch,
        );
        let ui = &self.screen.auth_ui;
        if !matches!(auth, AuthorizationState::WaitEmailAddress) {
            let email = ui.email_input.clone();
            if !email.read(cx).value().is_empty() {
                email.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        if !matches!(
            auth,
            AuthorizationState::WaitCode { .. } | AuthorizationState::WaitEmailCode { .. }
        ) {
            let code = ui.code_input.clone();
            if !code.read(cx).value().is_empty() {
                code.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        let recovering = self.recovery_code_step();
        if !recovering {
            let code = ui.recovery_code_input.clone();
            if !code.read(cx).value().is_empty() {
                code.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        let ui = &self.screen.auth_ui;
        if !matches!(auth, AuthorizationState::WaitRegistration { .. }) {
            for input in [
                ui.registration_first_input.clone(),
                ui.registration_last_input.clone(),
            ] {
                if !input.read(cx).value().is_empty() {
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            }
        }
    }

    pub(super) fn submit_phone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auth_submit_busy() {
            return;
        }
        let Some(live) = self.live.as_ref() else {
            return;
        };
        let allowed = match live.driver.session.auth {
            AuthorizationState::WaitPhoneNumber => true,
            // "Wrong number?" re-sends from the code step.
            AuthorizationState::WaitCode { .. } => {
                matches!(self.auth_ui.signin.phone_step, PhoneStep::Editing { .. })
            }
            _ => false,
        };
        if !allowed || matches!(self.auth_ui.signin.phone_step, PhoneStep::Sending { .. }) {
            return;
        }
        let Some((number, shown)) = self.signin_checked_phone(cx) else {
            return;
        };
        // #1591: an account already signed in gets no code.
        if self.switch_if_phone_signed_in(&number, window, cx) {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let result = live.driver.submit_phone(&number);
        self.screen.auth_ui.submit.sent(&result, self.screen.epoch);
        match result {
            Ok(request) => {
                live.driver.session.acks.expect(request);
                // The field keeps the number so "Wrong number?" can edit it.
                // The code step names it only once TDLib accepted it.
                let back = std::mem::take(&mut self.auth_ui.signin.phone_step);
                self.auth_ui.signin.phone_step = PhoneStep::Sending {
                    phone: shown,
                    back: Box::new(back),
                    request,
                };
                self.auth_ui.signin.step_clock.restart_code();
                self.auth_ui.signin.error_clock.clear();
                self.set_note(StatusNote::silent(tr(keys::Q_NOTES_PHONE_SUBMITTED)));
            }
            Err(_) => {
                self.set_note(StatusNote::error(tr(
                    keys::Q_NOTES_COULDNT_SUBMIT_THE_PHONE_NUMBER,
                )));
            }
        }
        let _ = window;
        cx.notify();
    }

    pub(super) fn submit_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auth_submit_busy() {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if !matches!(
            live.driver.session.auth,
            AuthorizationState::WaitCode { .. } | AuthorizationState::WaitEmailCode { .. }
        ) {
            return;
        }
        let mut code = self.screen.auth_ui.code_input.read(cx).value().to_string();
        let result = live.driver.submit_code(&code);
        self.screen.auth_ui.submit.sent(&result, self.screen.epoch);
        code.zeroize();
        match result {
            // The field keeps the code until the step is done: a rejected
            // one is corrected, not retyped (`sync_auth_forms` clears it).
            Ok(_) => {
                self.set_note(StatusNote::silent(tr(keys::Q_NOTES_CODE_SUBMITTED)));
            }
            Err(_) => {
                self.set_note(StatusNote::error(tr(keys::Q_NOTES_COULDNT_SUBMIT_THE_CODE)));
            }
        }
        let _ = window;
        cx.notify();
    }

    pub(super) fn submit_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auth_submit_busy() {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if !matches!(
            live.driver.session.auth,
            AuthorizationState::WaitPassword { .. }
        ) {
            return;
        }
        let mut password = self
            .screen
            .auth_ui
            .password_input
            .read(cx)
            .value()
            .to_string();
        let result = live.driver.submit_password(&password);
        self.screen.auth_ui.submit.sent(&result, self.screen.epoch);
        password.zeroize();
        match result {
            Ok(_) => {
                self.auth_ui
                    .password_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.set_note(StatusNote::silent(tr(keys::Q_NOTES_PASSWORD_SUBMITTED)));
            }
            Err(_) => {
                self.set_note(StatusNote::error(tr(
                    keys::Q_NOTES_COULDNT_SUBMIT_THE_PASSWORD,
                )));
            }
        }
        cx.notify();
    }

    /// Resend the login code by the next delivery type. The button is only
    /// enabled once the server-specified timeout (shown as a countdown)
    /// has passed; a too-early call still surfaces via `last_auth_error`.
    pub(super) fn resend_code(&mut self, cx: &mut Context<Self>) {
        if self.auth_submit_busy() {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if !matches!(
            live.driver.session.auth,
            AuthorizationState::WaitCode { .. } | AuthorizationState::WaitEmailCode { .. }
        ) {
            return;
        }
        let result = live.driver.resend_code();
        self.screen.auth_ui.submit.sent(&result, self.screen.epoch);
        match result {
            Ok(_) => {
                self.auth_ui.signin.step_clock.restart_code();
                self.set_note(StatusNote::silent(tr(keys::Q_NOTES_CODE_RESENT)));
            }
            Err(_) => {
                self.set_note(StatusNote::error(tr(keys::Q_NOTES_COULDNT_RESEND_THE_CODE)));
            }
        }
        cx.notify();
    }

    /// Slice A1: start QR-code login. TDLib moves auth to
    /// `WaitOtherDeviceConfirmation` carrying the QR link.
    pub(super) fn request_qr_login(&mut self, cx: &mut Context<Self>) {
        if self.auth_submit_busy() {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let result = live.driver.request_qr_login();
        self.screen.auth_ui.submit.sent(&result, self.screen.epoch);
        match result {
            Ok(_) => {
                self.set_note(StatusNote::silent(tr(keys::Q_NOTES_QR_LOGIN_REQUESTED)));
            }
            Err(_) => {
                self.set_note(StatusNote::error(tr(keys::Q_NOTES_COULDNT_START_QR_LOGIN)));
            }
        }
        cx.notify();
    }

    /// Slice A1: render the QR-login link as a bitmap, cached by link and
    /// rebuilt only when the link changes. `None` for an empty or
    /// unencodable link (the caller shows honest fallback text). The link
    /// is rendered, never logged.
    pub(super) fn qr_login_image(&mut self, link: &str) -> Option<Arc<RenderImage>> {
        if link.is_empty() {
            return None;
        }
        if let Some((cached_link, image)) = &self.auth_ui.qr_login_cache
            && cached_link == link
        {
            return Some(Arc::clone(image));
        }
        let rendered = render_qr_image(link)?;
        self.auth_ui.qr_login_cache = Some((link.to_string(), Arc::clone(&rendered).into()));
        Some(rendered)
    }
}

/// Render `link` as a QR bitmap with a quiet zone. `None` for text the
/// QR format can't hold.
pub(super) fn render_qr_image(link: &str) -> Option<Arc<RenderImage>> {
    let code = qrcode::QrCode::new(link.as_bytes()).ok()?;
    // Grayscale is unchanged by the R<->B swap GPUI images need for
    // color pictures, so no channel fixup is needed.
    let luma = code
        .render::<image::Luma<u8>>()
        .quiet_zone(true)
        .module_dimensions(6, 6)
        .build();
    let rgba = image::DynamicImage::ImageLuma8(luma).into_rgba8();
    Some(Arc::new(RenderImage::new(SmallVec::from_buf([
        image::Frame::new(rgba),
    ]))))
}
