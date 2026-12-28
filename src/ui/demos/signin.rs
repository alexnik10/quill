//! Screenshot demos: sign-in and connection screens (injected auth states,
//! no live Telegram).
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::connect_ui::ConnectStage;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use quill::auth::StartupFailure;
use quill::telegram::envelope::{AuthorizationState, ConnectionState};

register_demos![
    DemoSpec::signed_out("need-tdjson", || {
        (
            ConnectStage::Blocked(StartupFailure::Library),
            String::new(),
        )
    })
    .auth_inputs(false),
    DemoSpec::signed_out("wait-code", || {
        (
            ConnectStage::Shown(AuthorizationState::WaitCode {
                code_length: Some(5),
                delivery: Default::default(),
            }),
            "screenshot demo — WaitCode (injected auth, no live Telegram)".into(),
        )
    }),
    DemoSpec::signed_out("wait-password", || {
        (
            ConnectStage::Shown(AuthorizationState::WaitPassword {
                has_recovery_email: true,
            }),
            "screenshot demo — WaitPassword (injected auth, no live Telegram)".into(),
        )
    }),
    // #1590: the password step of an account being added, with the Back
    // to the account it was added from.
    DemoSpec::signed_out("wait-password-adding", || {
        (
            ConnectStage::Shown(AuthorizationState::WaitPassword {
                has_recovery_email: true,
            }),
            "screenshot demo — WaitPassword while adding an account".into(),
        )
    })
    .setup(|app, _, _| app.demo_adding_account()),
    DemoSpec::signed_out("wait-phone", || {
        (
            ConnectStage::Shown(AuthorizationState::WaitPhoneNumber),
            "screenshot demo — WaitPhoneNumber (injected auth, no live Telegram)".into(),
        )
    })
    .setup(|app, _, _| app.demo_phone_countries()),
    // The phone step while connecting through a proxy: the connection
    // pill shows its "Proxy settings" link.
    DemoSpec::signed_out("wait-phone-proxy", || {
        (
            ConnectStage::Shown(AuthorizationState::WaitPhoneNumber),
            "screenshot demo — WaitPhoneNumber via proxy (injected auth, no live Telegram)".into(),
        )
    })
    .setup(|app, _, _| {
        app.demo_phone_countries();
        // The pill reads the session's connection, which a signed-out
        // demo has none of.
        let mut session = quill::state::Session::new(
            quill::ids::AccountKey::primary(),
            std::sync::Arc::new(quill::diagnostics::MemorySink::new()),
        );
        session.auth = AuthorizationState::WaitPhoneNumber;
        session.connection = ConnectionState::ConnectingToProxy;
        app.demo_session = Some(Box::new(session));
    })
    // Past the quiet start, when the pill shows.
    .timing(4500, 6500),
    DemoSpec::signed_out("wait-premium", || {
        (
            ConnectStage::Shown(AuthorizationState::WaitPremiumPurchase {
                premium_day_count: 365,
                support_email_address: "premium-support@example.invalid".into(),
                support_email_subject: "Premium sign-in".into(),
            }),
            "screenshot demo — WaitPremiumPurchase (injected auth, no live Telegram)".into(),
        )
    }),
    DemoSpec::signed_out("wait-password-recovery-verified", || {
        (
            ConnectStage::Shown(AuthorizationState::WaitPassword {
                has_recovery_email: true,
            }),
            "screenshot demo — login 2FA recovery verified step".into(),
        )
    })
    .setup(|app, window, cx| {
        let mut session = quill::state::Session::new(
            quill::ids::AccountKey::primary(),
            std::sync::Arc::new(quill::diagnostics::MemorySink::new()),
        );
        session.auth = AuthorizationState::WaitPassword {
            has_recovery_email: true,
        };
        session.auth_state.password_recovery = quill::state::PasswordRecovery::CodeVerified;
        app.demo_session = Some(Box::new(session));
        app.screen
            .auth_ui
            .recovery_code_input
            .update(cx, |input, cx| input.set_value("482910", window, cx));
    }),
];

impl QuillApp {
    /// A second account added from "Primary" and on screen, not signed in.
    fn demo_adding_account(&mut self) {
        let Some(root) = self.accounts_root() else {
            return;
        };
        let primary = quill::ids::AccountKey::primary();
        let Ok(added) = quill::settings::add_account_to_sign_in(&root, "Second", &primary) else {
            return;
        };
        let _ = quill::settings::set_active_account(&root, &added);
        let mut session = quill::state::Session::new(
            added,
            std::sync::Arc::new(quill::diagnostics::MemorySink::new()),
        );
        session.auth = AuthorizationState::WaitPassword {
            has_recovery_email: true,
        };
        self.demo_session = Some(Box::new(session));
    }

    /// The phone step's country list and IP guess, as fixtures.
    fn demo_phone_countries(&mut self) {
        self.auth_ui.signin.demo_countries = crate::ui::signin_ui::demo_country_fixtures();
        self.auth_ui.signin.demo_guess = Some("US".into());
    }
}
