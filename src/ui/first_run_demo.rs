//! Screenshot demos of the first-run onboarding: the intro clip, the
//! experimental notice, the highlights and the layout choice.
#![deny(clippy::indexing_slicing)]

use super::connect_ui::ConnectStage;
use super::first_run_state::{CARD_IN, FirstRun};
use super::screenshot_demo::{DemoSpec, register_demos};
use quill::clock::Instant;
use quill::telegram::envelope::AuthorizationState;

fn signed_out() -> (ConnectStage, String) {
    (
        ConnectStage::Shown(AuthorizationState::WaitPhoneNumber),
        "screenshot demo — first run (no live Telegram)".into(),
    )
}

register_demos![
    DemoSpec::signed_out("first-run-intro", signed_out).setup(|app, _, cx| {
        app.first_run = super::first_run_ui::start_intro(cx);
    }),
    DemoSpec::signed_out("first-run-notice", signed_out).setup(|app, _, _| {
        app.first_run = FirstRun::welcome(None, Instant::now());
    }),
    DemoSpec::signed_out("first-run-highlights", signed_out).setup(|app, _, _| {
        let now = Instant::now();
        app.first_run = FirstRun::Highlights {
            since: now.checked_sub(CARD_IN).unwrap_or(now),
        };
    }),
    DemoSpec::signed_out("first-run-style", signed_out).setup(|app, _, _| {
        let now = Instant::now();
        app.first_run = FirstRun::Style {
            since: now.checked_sub(CARD_IN).unwrap_or(now),
        };
    }),
];
