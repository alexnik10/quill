//! Connect driver: phone auth and two-step verification.
use super::*;
use crate::ids::RequestId;
use crate::state::AuthPurpose;
use crate::state::{
    LoginEmailRequirement, PasswordOp, PasswordRecovery, RequestPurpose, is_auth_submit,
};
use crate::telegram::envelope::{AuthorizationState, EmailResetState};
use crate::telegram::requests::{
    cancel_password_reset, cancel_recovery_email_address_verification, check_authentication_code,
    check_authentication_email_code, check_authentication_password,
    check_authentication_password_recovery_code, check_login_email_address_code,
    check_password_recovery_code, check_phone_number_code, check_recovery_email_address_code,
    get_countries, get_country_code, get_password_state, is_login_email_address_required,
    recover_authentication_password, recover_password, request_authentication_password_recovery,
    request_password_recovery, request_qr_code_authentication, resend_authentication_code,
    resend_login_email_address_code, resend_phone_number_code, resend_recovery_email_address_code,
    reset_authentication_email_address, reset_password, send_phone_number_code,
    set_authentication_email_address, set_authentication_phone_number, set_login_email_address,
    set_password, set_recovery_email_address,
};

impl<S: JsonSender> ConnectDriver<S> {
    /// Slice A8: send `sendPhoneNumberCode` with
    /// `phoneNumberCodeTypeChange` (schema 1.8.67, line 14877) — the
    /// while-authorized change-number flow, NOT the auth flow. Guarded on
    /// the authorized chats path; one change-number op at a time (the
    /// server aborts the previous verification anyway). The phone number
    /// and any later code ride the request JSON only — never stored on
    /// the session or diagnostics (the A2 rule; the target number lives
    /// in `change_number` because the code-entry UI needs it).
    pub fn send_phone_number_code(
        &mut self,
        phone_number: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || !self.session.auth_state.change_number.can_send() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::SendPhoneNumberCode, None);
        self.session.auth_state.change_number.begin_send(extra);
        match self
            .sender
            .send_json(&send_phone_number_code(extra, phone_number))
        {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.auth_state.change_number.abort(extra);
                Err(err)
            }
        }
    }

    /// Slice A8: send `resendPhoneNumberCode` (schema 1.8.67, line
    /// 14888). Requires a code already sent (the timeout in
    /// `change_number.timeout()` gates the UI); one change-number op at a
    /// time.
    pub fn resend_phone_number_code(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || !self.session.auth_state.change_number.can_resend() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::ResendPhoneNumberCode, None);
        self.session.auth_state.change_number.begin_resend(extra);
        match self.sender.send_json(&resend_phone_number_code(extra)) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.auth_state.change_number.abort(extra);
                Err(err)
            }
        }
    }

    /// Slice A8: send `checkPhoneNumberCode` (schema 1.8.67, line 14891).
    /// Requires a code already sent; one check at a time. The code rides
    /// the request JSON only — never stored on the session or
    /// diagnostics (the A2 rule).
    pub fn check_phone_number_code(&mut self, code: &str) -> Result<RequestId, ConnectSendError> {
        // Intentional asymmetry with the send guard: a check may run during a
        // send/resend because resend is number-stable, a fresh send aborts the
        // previous verification server-side (a stale check gets an honest
        // server refusal), and a user may verify an already-received code
        // while a resend round-trips.
        if !self.chats_path_active() || !self.session.auth_state.change_number.can_check() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::CheckPhoneNumberCode, None);
        self.session.auth_state.change_number.begin_check(extra);
        match self.sender.send_json(&check_phone_number_code(extra, code)) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.auth_state.change_number.abort(extra);
                Err(err)
            }
        }
    }

    /// Fetch the sign-in country list once (works before authorization).
    /// Safe to call every frame: after a failure it waits for
    /// [`Self::retry_countries`].
    pub fn fetch_countries(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.session.auth_state.countries.is_idle() {
            return Ok(None);
        }
        self.ask_countries()
    }

    /// The list again after it failed: for a user action (opening a country
    /// box, "Retry"), never for a frame.
    pub fn retry_countries(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.session.auth_state.countries.can_ask() {
            return Ok(None);
        }
        self.ask_countries()
    }

    fn ask_countries(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let extra = self.session.request(RequestPurpose::GetCountries, None);
        self.session.auth_state.countries.begin_with(extra);
        if let Err(err) = self.sender.send_json(&get_countries(extra)) {
            self.session.requests.take(extra);
            self.session
                .auth_state
                .countries
                .failed(Some(extra), err.stage_line(), false);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Fetch the IP-based default country once.
    pub fn fetch_country_code(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.session.auth_state.guessed_country.is_idle() {
            return Ok(None);
        }
        let extra = self.session.request(RequestPurpose::GetCountryCode, None);
        self.session.auth_state.guessed_country.begin_with(extra);
        if let Err(err) = self.sender.send_json(&get_country_code(extra)) {
            self.session.requests.take(extra);
            self.session
                .auth_state
                .guessed_country
                .failed(Some(extra), err.stage_line(), false);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// `resetAuthenticationEmailAddress`, only where TDLib offers it.
    pub fn reset_login_email(&mut self) -> Result<RequestId, ConnectSendError> {
        if !matches!(
            self.session.auth,
            AuthorizationState::WaitEmailCode {
                reset: EmailResetState::Available { .. },
                ..
            }
        ) {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.login_request(
            RequestPurpose::ResetAuthenticationEmail,
            reset_authentication_email_address,
        )
    }

    /// Send `setAuthenticationPhoneNumber`. TDLib accepts it on the phone
    /// screen and, with no query in flight, on the later login steps — that
    /// is how "Wrong number?" re-enters a number from the code screen.
    /// Phone value is never stored on the session or diagnostics.
    pub fn submit_phone(&mut self, phone: &str) -> Result<RequestId, ConnectSendError> {
        if !matches!(
            self.session.auth,
            AuthorizationState::WaitPhoneNumber | AuthorizationState::WaitCode { .. }
        ) || self.auth_submit_out()
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let phone = phone.trim();
        if phone.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.auth_state.last_auth_error = None;
        let extra = self.session.request(RequestPurpose::SetPhoneNumber, None);
        if let Err(err) = self
            .sender
            .send_json(&set_authentication_phone_number(extra, phone))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.asked.sent(
            &self.session.requests,
            RequestPurpose::SetPhoneNumber,
            extra,
        );
        Ok(extra)
    }

    /// Explicit email submission, only when requested by TDLib.
    pub fn submit_email(&mut self, email: &str) -> Result<RequestId, ConnectSendError> {
        if !matches!(self.session.auth, AuthorizationState::WaitEmailAddress) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let email = email.trim();
        let valid = email.split_once('@').is_some_and(|(local, host)| {
            !local.is_empty() && !host.is_empty() && !host.contains('@')
        });
        if !valid || email.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.login_request(RequestPurpose::SetAuthenticationEmail, |id| {
            set_authentication_email_address(id, email)
        })
    }

    /// Shared phone/email code entry; never retains the submitted code.
    pub fn submit_code(&mut self, code: &str) -> Result<RequestId, ConnectSendError> {
        let purpose = match self.session.auth {
            AuthorizationState::WaitCode { .. } => RequestPurpose::CheckAuthenticationCode,
            AuthorizationState::WaitEmailCode { .. } => {
                RequestPurpose::CheckAuthenticationEmailCode
            }
            _ => return Err(ConnectSendError::InvalidRequest),
        };
        let code = code.trim();
        if code.is_empty() || code.chars().any(char::is_control) {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.login_request(purpose, |id| {
            if purpose == RequestPurpose::CheckAuthenticationEmailCode {
                check_authentication_email_code(id, code)
            } else {
                check_authentication_code(id, code)
            }
        })
    }

    pub fn resend_code(&mut self) -> Result<RequestId, ConnectSendError> {
        if !matches!(
            self.session.auth,
            AuthorizationState::WaitCode { .. } | AuthorizationState::WaitEmailCode { .. }
        ) {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.login_request(
            RequestPurpose::ResendAuthenticationCode,
            resend_authentication_code,
        )
    }

    /// User-triggered registration; acceptance must match the current terms exactly.
    pub fn register_user(
        &mut self,
        first: &str,
        last: &str,
        accepted_terms: Option<&crate::telegram::envelope::RegistrationTerms>,
        notify_contacts: bool,
    ) -> Result<RequestId, ConnectSendError> {
        let AuthorizationState::WaitRegistration { terms } = &self.session.auth else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if terms.as_ref() != accepted_terms {
            return Err(ConnectSendError::InvalidRequest);
        }
        let first = first.trim();
        let last = last.trim();
        if first.is_empty()
            || first.chars().count() > 64
            || last.chars().count() > 64
            || first.chars().chain(last.chars()).any(char::is_control)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.login_request(RequestPurpose::RegisterUser, |id| {
            crate::telegram::requests::register_user(id, first, last, !notify_contacts)
        })
    }

    fn login_request(
        &mut self,
        purpose: RequestPurpose,
        build: impl FnOnce(RequestId) -> String,
    ) -> Result<RequestId, ConnectSendError> {
        if self.asked.is_out(&self.session.requests, purpose) {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.auth_state.last_auth_error = None;
        let extra = self.session.request(purpose, None);
        if let Err(err) = self.sender.send_json(&build(extra)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.asked.sent(&self.session.requests, purpose, extra);
        Ok(extra)
    }

    /// A sign-in submit this driver sent is waiting for its answer.
    fn auth_submit_out(&self) -> bool {
        self.asked.any_out(&self.session.requests, is_auth_submit)
    }

    /// Switch to QR login only in supported states with no authentication query in flight.
    pub fn request_qr_login(&mut self) -> Result<RequestId, ConnectSendError> {
        if !crate::auth::can_request_qr_login(&self.session.auth) || self.auth_submit_out() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.login_request(
            RequestPurpose::RequestQrCodeAuthentication,
            request_qr_code_authentication,
        )
    }

    /// Slice A2: shared send path for every 2FA management request. All
    /// five answer `passwordState`; one request is in flight at a time
    /// so double-clicks can't double-send a password change. Passwords
    /// are never stored on the session or diagnostics — they ride the
    /// request JSON only.
    pub(super) fn password_op_send(
        &mut self,
        op: PasswordOp,
        build: impl FnOnce(RequestId) -> String,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.auth_state.password_state_loading() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Auth(AuthPurpose::PasswordStateOp { op }),
            None,
        );
        self.session.auth_state.password_op = crate::state::PasswordFlight::InFlight(extra);
        match self.sender.send_json(&build(extra)) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.auth_state.settle_password_op(Some(extra));
                Err(err)
            }
        }
    }

    /// Slice A2: send `getPasswordState` (schema 1.8.67, line 11426).
    /// Cached state is reused and an in-flight fetch is never
    /// duplicated; `password_op_send` enforces the connection gate.
    /// `Ok(None)` = no request needed.
    pub fn fetch_password_state(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if self.session.auth_state.password_state.get().is_some()
            || self.session.auth_state.password_state_loading()
        {
            return Ok(None);
        }
        self.password_op_send(PasswordOp::Fetch, get_password_state)
            .map(Some)
    }

    /// Slice A2: send `setPassword` (schema 1.8.67, line 11434) — enable
    /// (empty `old_password`, the TGX MODE_NEW convention), change, or
    /// disable (empty `new_password`). `recovery_email` is sent in the
    /// same call on first-time enable, like TGX's password controller;
    /// otherwise `None`. Not trimmed: spaces can be significant.
    pub fn set_two_step_password(
        &mut self,
        old_password: &str,
        new_password: &str,
        new_hint: &str,
        recovery_email: Option<&str>,
    ) -> Result<RequestId, ConnectSendError> {
        let op = if new_password.is_empty() {
            PasswordOp::DisablePassword
        } else {
            PasswordOp::SetPassword
        };
        // Change/disable need the current password. A doomed request is
        // rejected before it leaves; TDLib validates the rest honestly.
        if new_password.is_empty() && old_password.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(op, |extra| {
            set_password(extra, old_password, new_password, new_hint, recovery_email)
        })
    }

    /// Slice A2: send `setRecoveryEmailAddress` (schema 1.8.67, line
    /// 11458). Requires the current two-step password; the change is
    /// not applied until the new address is confirmed.
    pub fn set_recovery_email(
        &mut self,
        password: &str,
        email: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if password.is_empty() || email.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(PasswordOp::SetRecoveryEmail, |extra| {
            set_recovery_email_address(extra, password, email)
        })
    }

    /// Slice A2: send `resendRecoveryEmailAddressCode` (schema 1.8.67,
    /// line 11464). Only meaningful while an email confirmation is
    /// pending; TDLib enforces its own server-side cooldown (429 on
    /// too-early resend), so no local countdown is invented.
    pub fn resend_recovery_email_code(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self
            .session
            .auth_state
            .password_state
            .get()
            .is_some_and(|s| s.pending_email.is_some())
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(PasswordOp::ResendCode, resend_recovery_email_address_code)
    }

    /// Slice A2: send `cancelRecoveryEmailAddressVerification` (schema
    /// 1.8.67, line 11467). Only meaningful while an email confirmation
    /// is pending.
    pub fn cancel_recovery_email_setup(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self
            .session
            .auth_state
            .password_state
            .get()
            .is_some_and(|s| s.pending_email.is_some())
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(
            PasswordOp::AbortEmailSetup,
            cancel_recovery_email_address_verification,
        )
    }

    /// Batch 6: re-fetch `getPasswordState` even though a cached state
    /// exists — after a reset, a cancelled reset or a login-email change.
    pub fn refresh_password_state(&mut self) -> Result<RequestId, ConnectSendError> {
        self.password_op_send(PasswordOp::Fetch, get_password_state)
    }

    /// Batch 6: send `checkRecoveryEmailAddressCode` (schema 1.8.67, line
    /// 11461) — confirm the pending recovery email with the emailed code.
    /// The code rides the request JSON only.
    pub fn check_recovery_email_code(&mut self, code: &str) -> Result<RequestId, ConnectSendError> {
        if code.is_empty()
            || !self
                .session
                .auth_state
                .password_state
                .get()
                .is_some_and(|s| s.pending_email.is_some())
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(PasswordOp::CheckEmailCode, |extra| {
            check_recovery_email_address_code(extra, code)
        })
    }

    /// Batch 6: "Forgot password?" while signed in — `requestPasswordRecovery`
    /// (schema 1.8.67, line 11470). Needs a recovery email on the account.
    pub fn request_twofa_recovery_code(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self
            .session
            .auth_state
            .password_state
            .get()
            .is_some_and(|s| s.has_password && s.has_recovery_email_address)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let sent =
            self.password_op_send(PasswordOp::RequestRecoveryCode, request_password_recovery)?;
        // Only a request that went out drops the "code sent to" step: a
        // refused one leaves the emailed code's dialog where it was.
        self.session.auth_state.twofa_flow.end_recovery();
        Ok(sent)
    }

    /// Verify the emailed 2FA password recovery code with TDLib's
    /// `checkPasswordRecoveryCode` before showing the new-password form.
    pub fn check_twofa_recovery_code(&mut self, code: &str) -> Result<RequestId, ConnectSendError> {
        if code.is_empty() || self.session.auth_state.twofa_flow.recovery().is_none() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(PasswordOp::CheckRecoveryCode, |extra| {
            check_password_recovery_code(extra, code)
        })
    }

    /// Ask TDLib whether this account is required to set a login email
    /// (`isLoginEmailAddressRequired`: `Ok` = required, `Error` = not required).
    pub fn check_login_email_required(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if matches!(
            self.session.auth_state.login_email_requirement,
            LoginEmailRequirement::Checking(_)
        ) {
            return Ok(None);
        }
        let extra = self.session.request(
            RequestPurpose::Auth(AuthPurpose::IsLoginEmailAddressRequired),
            None,
        );
        self.session.auth_state.login_email_requirement = LoginEmailRequirement::Checking(extra);
        if let Err(err) = self
            .sender
            .send_json(&is_login_email_address_required(extra))
        {
            self.session.requests.take(extra);
            self.session.auth_state.login_email_requirement = LoginEmailRequirement::Unknown;
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Batch 6: `recoverPassword` (schema 1.8.67, line 11479) with the
    /// emailed code. An empty `new_password` removes the password
    /// (tdesktop's "Disable cloud password" on the recovery screen).
    pub fn recover_twofa_password(
        &mut self,
        code: &str,
        new_password: &str,
        new_hint: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if code.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(PasswordOp::RecoverPassword, |extra| {
            recover_password(extra, code, new_password, new_hint)
        })
    }

    /// Batch 6: `resetPassword` (schema 1.8.67, line 11482) — remove the
    /// password without the old one; TDLib enforces the 7-day wait.
    pub fn reset_twofa_password(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self
            .session
            .auth_state
            .password_state
            .get()
            .is_some_and(|s| s.has_password)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(PasswordOp::ResetPassword, reset_password)
    }

    /// Batch 6: `cancelPasswordReset` (schema 1.8.67, line 11485); valid
    /// while `pending_reset_date` is set.
    pub fn cancel_twofa_password_reset(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self
            .session
            .auth_state
            .password_state
            .get()
            .is_some_and(|s| s.pending_reset_date > 0)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(PasswordOp::CancelPasswordReset, cancel_password_reset)
    }

    /// Batch 6: `setLoginEmailAddress` (schema 1.8.67, line 11443) — the
    /// new address gets a code, confirmed with
    /// [`Self::check_login_email_code`].
    pub fn set_login_email(&mut self, email: &str) -> Result<RequestId, ConnectSendError> {
        if email.trim().is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let sent = self.password_op_send(PasswordOp::SetLoginEmail, |extra| {
            set_login_email_address(extra, email.trim())
        })?;
        self.session.auth_state.twofa_flow.end_login_email();
        Ok(sent)
    }

    /// Batch 6: `resendLoginEmailAddressCode` (schema 1.8.67, line 11446).
    pub fn resend_login_email_code(&mut self) -> Result<RequestId, ConnectSendError> {
        if self.session.auth_state.twofa_flow.login_email().is_none() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(PasswordOp::SetLoginEmail, resend_login_email_address_code)
    }

    /// Batch 6: `checkLoginEmailAddressCode` (schema 1.8.67, line 11449).
    pub fn check_login_email_code(&mut self, code: &str) -> Result<RequestId, ConnectSendError> {
        if code.is_empty() || self.session.auth_state.twofa_flow.login_email().is_none() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.password_op_send(PasswordOp::CheckLoginEmailCode, |extra| {
            check_login_email_address_code(extra, code)
        })
    }

    /// Send `checkAuthenticationPassword` when auth is WaitPassword.
    /// The password is never stored on the session or diagnostics. Not trimmed
    /// (leading/trailing spaces can be significant).
    pub fn submit_password(&mut self, password: &str) -> Result<RequestId, ConnectSendError> {
        if !matches!(self.session.auth, AuthorizationState::WaitPassword { .. }) {
            return Err(ConnectSendError::InvalidRequest);
        }
        if password.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.login_request(RequestPurpose::CheckAuthenticationPassword, |extra| {
            check_authentication_password(extra, password)
        })
    }

    /// Slice A10: send `requestAuthenticationPasswordRecovery` when auth
    /// is WaitPassword and the server advertised a recovery email. The
    /// resend path re-issues this same call — TDLib enforces the
    /// server-side cooldown (429 surfaces via `last_auth_error`), so no
    /// local countdown is invented.
    pub fn request_password_recovery(&mut self) -> Result<RequestId, ConnectSendError> {
        if !matches!(
            self.session.auth,
            AuthorizationState::WaitPassword {
                has_recovery_email: true
            }
        ) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.login_request(
            RequestPurpose::RequestAuthenticationPasswordRecovery,
            request_authentication_password_recovery,
        )?;
        // A resend from the code step stays on it; its refusal shows as the
        // auth error.
        if self.session.auth_state.password_recovery == PasswordRecovery::Idle {
            self.session.auth_state.password_recovery = PasswordRecovery::Requested(extra);
        }
        Ok(extra)
    }

    /// Verify the emailed recovery code during login via
    /// `checkAuthenticationPasswordRecoveryCode` before `recoverAuthenticationPassword`.
    pub fn check_authentication_password_recovery_code(
        &mut self,
        code: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if !matches!(self.session.auth, AuthorizationState::WaitPassword { .. }) {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !matches!(
            self.session.auth_state.password_recovery,
            PasswordRecovery::CodeSent | PasswordRecovery::CodeVerified
        ) {
            return Err(ConnectSendError::InvalidRequest);
        }
        if code.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.login_request(
            RequestPurpose::CheckAuthenticationPasswordRecoveryCode,
            |extra| check_authentication_password_recovery_code(extra, code),
        )?;
        self.session.auth_state.password_recovery = PasswordRecovery::CheckingCode(extra);
        Ok(extra)
    }

    /// Slice A10: send `recoverAuthenticationPassword` with the emailed
    /// recovery code. The code rides the request JSON only — it is never
    /// stored on the session or diagnostics (the A2 rule); the caller
    /// zeroizes its copy after the send.
    pub fn submit_recovery_code(&mut self, code: &str) -> Result<RequestId, ConnectSendError> {
        if !matches!(self.session.auth, AuthorizationState::WaitPassword { .. }) {
            return Err(ConnectSendError::InvalidRequest);
        }
        if code.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.login_request(RequestPurpose::RecoverAuthenticationPassword, |extra| {
            recover_authentication_password(extra, code)
        })
    }
}
