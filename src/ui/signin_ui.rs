//! Sign-in polish (tdesktop `intro_phone.cpp` / `intro_code.cpp` /
//! `country_select_box.cpp`): country picker with search, as-you-type
//! international formatting, resend countdown, "Wrong number?", the
//! banned-number box and flood countdowns. The pure logic lives in
//! `quill::phone` and `quill::signin`.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::signin_clock::{ErrorClock, StepClock, Ticker};
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::auth::AuthView;
use quill::ids::RequestId;
use quill::lang::{keys, tr};
use quill::phone::{self, Country};
use quill::signin;
use quill::state::{Answer, AuthRequestError};
use quill::telegram::envelope::{AuthorizationState, EmailResetState};
use std::time::Duration;

/// The country list under the 380 px sign-in card's button.
const PICKER_WIDTH: f32 = 356.;

/// Where the phone number is, on the phone form and the code step after
/// it: one value, advanced by the answer to `setAuthenticationPhoneNumber`
/// and not by pressing Continue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum PhoneStep {
    /// The phone form, or a code step with no number from here (a session
    /// restored on the code step).
    #[default]
    Entering,
    /// The code was requested for this number.
    CodeSentTo(String),
    /// "Wrong number?": the phone form over the code step. The code stays
    /// requested for `sent_to` until a new number is accepted.
    Editing { sent_to: String },
    /// The number is sent as `request`. Its answer moves to
    /// `CodeSentTo(phone)`; its refusal (or its loss) returns to `back`,
    /// which still holds the old number.
    Sending {
        phone: String,
        back: Box<PhoneStep>,
        request: RequestId,
    },
}

impl PhoneStep {
    /// The phone form shows over the code step.
    pub(super) fn is_editing(&self) -> bool {
        match self {
            Self::Editing { .. } => true,
            Self::Sending { back, .. } => back.is_editing(),
            Self::Entering | Self::CodeSentTo(_) => false,
        }
    }

    /// The step after its `Sending` request ended: accepted names the
    /// number, refused returns to what was before. Other steps stay.
    fn settled(self, accepted: bool) -> Self {
        match self {
            Self::Sending { back, .. } if !accepted => *back,
            Self::Sending { phone, .. } => Self::CodeSentTo(phone),
            other => other,
        }
    }

    /// The number the code step says the code went to.
    pub(super) fn code_phone(&self) -> &str {
        match self {
            Self::Entering => "",
            Self::CodeSentTo(phone) | Self::Editing { sent_to: phone } => phone,
            Self::Sending { phone, back, .. } if !back.is_editing() => phone,
            Self::Sending { back, .. } => back.code_phone(),
        }
    }
}

/// Per-screen UI state for the sign-in steps. Nothing here is a secret:
/// the phone is shown on screen anyway and the code is never kept.
pub(super) struct SignInUi {
    pub(super) search: Entity<InputState>,
    pub(super) picker_open: bool,
    /// The text last written to (or accepted from) the phone field.
    pub(super) phone_text: String,
    /// Inline hint under the phone field after a rejected attempt.
    pub(super) hint: Option<&'static str>,
    /// The number being sent or the code was requested for, and "Wrong
    /// number?" over the code step.
    pub(super) phone_step: PhoneStep,
    /// The user typed or picked a country: the IP-based default stays out.
    pub(super) touched: bool,
    pub(super) step_clock: StepClock,
    pub(super) error_clock: ErrorClock,
    ticker: Ticker,
    /// Demo-only fixtures (no live TDLib to ask).
    pub(super) demo_countries: Vec<Country>,
    pub(super) demo_guess: Option<String>,
    pub(super) demo_error: Option<AuthRequestError>,
}

impl SignInUi {
    pub(super) fn new(window: &mut Window, cx: &mut Context<QuillApp>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr(keys::Q_OPS_SEARCH)));
        cx.subscribe_in(
            &search,
            window,
            |this, state, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => cx.notify(),
                    // Enter picks the first country that matches.
                    InputEvent::PressEnter { .. } => {
                        let query = state.read(cx).value().to_string();
                        let countries = this.signin_countries();
                        let first = phone::search_countries(&countries, &query)
                            .first()
                            .map(|country| country.iso.clone());
                        if let Some(iso) = first {
                            this.signin_pick_country(&iso, window, cx);
                        }
                    }
                    _ => {}
                }
            },
        )
        .detach();
        Self {
            search,
            picker_open: false,
            phone_text: String::new(),
            hint: None,
            phone_step: PhoneStep::Entering,
            touched: false,
            step_clock: StepClock::None,
            error_clock: ErrorClock::None,
            ticker: Ticker::Idle,
            demo_countries: Vec::new(),
            demo_guess: None,
            demo_error: None,
        }
    }
}

/// English fixture rows for the demo captures (no `getCountries` there).
pub(super) fn demo_country_fixtures() -> Vec<Country> {
    let row = |iso: &str, name: &str, flag: &str, code: &str| Country {
        iso: iso.into(),
        name: name.into(),
        english_name: name.into(),
        flag: flag.into(),
        calling_codes: vec![code.into()],
        hidden: false,
    };
    vec![
        row("AU", tr(keys::Q_OPS_AUSTRALIA), "\u{1F1E6}\u{1F1FA}", "61"),
        row("BR", tr(keys::Q_OPS_BRAZIL), "\u{1F1E7}\u{1F1F7}", "55"),
        row("CA", tr(keys::Q_OPS_CANADA), "\u{1F1E8}\u{1F1E6}", "1"),
        row("FR", tr(keys::Q_OPS_FRANCE), "\u{1F1EB}\u{1F1F7}", "33"),
        row("DE", tr(keys::Q_OPS_GERMANY), "\u{1F1E9}\u{1F1EA}", "49"),
        row("IN", tr(keys::Q_OPS_INDIA), "\u{1F1EE}\u{1F1F3}", "91"),
        row("IL", tr(keys::Q_OPS_ISRAEL), "\u{1F1EE}\u{1F1F1}", "972"),
        row("JP", tr(keys::Q_OPS_JAPAN), "\u{1F1EF}\u{1F1F5}", "81"),
        row(
            "NL",
            tr(keys::Q_OPS_NETHERLANDS),
            "\u{1F1F3}\u{1F1F1}",
            "31",
        ),
        row("ES", tr(keys::Q_OPS_SPAIN), "\u{1F1EA}\u{1F1F8}", "34"),
        row("UA", tr(keys::Q_OPS_UKRAINE), "\u{1F1FA}\u{1F1E6}", "380"),
        row(
            "GB",
            tr(keys::Q_OPS_UNITED_KINGDOM),
            "\u{1F1EC}\u{1F1E7}",
            "44",
        ),
        row(
            "US",
            tr(keys::Q_OPS_UNITED_STATES),
            "\u{1F1FA}\u{1F1F8}",
            "1",
        ),
    ]
}

impl QuillApp {
    fn signin_countries(&self) -> Vec<Country> {
        match self.live.as_ref() {
            Some(live) => live
                .driver
                .session
                .auth_state
                .countries
                .data()
                .cloned()
                .unwrap_or_default(),
            None => self.auth_ui.signin.demo_countries.clone(),
        }
    }

    fn signin_guess_iso(&self) -> Option<String> {
        match self.live.as_ref() {
            Some(live) => live
                .driver
                .session
                .auth_state
                .guessed_country_iso()
                .map(str::to_string),
            None => self.auth_ui.signin.demo_guess.clone(),
        }
    }

    /// Per-frame bookkeeping for the sign-in steps: ask TDLib for the
    /// country list and default, keep the countdown clocks in step with the
    /// auth state and prefill the default country code.
    pub(super) fn sync_signin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let auth = self.current_auth();
        // The two phone-screen lookups (country list, IP default) are
        // asked once: each fetch holds its own stage, and a refused send
        // or an error leaves it failed, not idle, so a frame never asks
        // again (the picker's Retry does, for the list).
        if matches!(auth, AuthorizationState::WaitPhoneNumber)
            && let Some(live) = self.live.as_mut()
        {
            let _ = live.driver.fetch_countries();
            let _ = live.driver.fetch_country_code();
        }
        self.auth_ui.signin.step_clock.follow(&auth);
        self.sync_phone_step(&auth);
        self.apply_login_code_link(&auth, window, cx);
        let phone_screen = matches!(auth, AuthorizationState::WaitPhoneNumber)
            || (self.auth_ui.signin.phone_step.is_editing()
                && matches!(auth, AuthorizationState::WaitCode { .. }));
        if phone_screen
            && !self.auth_ui.signin.touched
            && self.auth_ui.signin.phone_text.is_empty()
            && let Some(iso) = self.signin_guess_iso()
        {
            let countries = self.signin_countries();
            if let Some(code) = countries
                .iter()
                .find(|country| country.iso == iso)
                .and_then(|country| country.calling_codes.first())
            {
                let text = format!("+{code}");
                self.auth_ui.signin.phone_text = text.clone();
                self.defer_screen_in(window, cx, move |this, window, cx| {
                    this.auth_ui.phone_input.update(cx, |input, cx| {
                        // Typing goes after the calling code, not before it.
                        let end = text.len();
                        input.set_value(text, window, cx);
                        input.set_selected_range(end..end, cx);
                    });
                });
            }
        }
    }

    /// A `tg://login?code=` link that arrives while the code step is up
    /// fills the field and sends the code once it is complete (tdesktop
    /// `CodeWidget::setHandleLoginCode`). On any other step the link waits;
    /// once signed in it gets the "already signed in" answer.
    fn apply_login_code_link(
        &mut self,
        auth: &AuthorizationState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let AuthorizationState::WaitCode { code_length, .. } = auth else {
            return;
        };
        let Some(code) = self
            .pending_deep_link
            .as_ref()
            .and_then(|queued| quill::deep_link_types::login_code_from_link(&queued.link))
        else {
            return;
        };
        self.pending_deep_link = None;
        let complete = code_length
            .and_then(|len| usize::try_from(len).ok())
            .is_some_and(|len| len == code.len());
        self.defer_screen_in(window, cx, move |this, window, cx| {
            this.auth_ui
                .code_input
                .update(cx, |input, cx| input.set_value(code, window, cx));
            if complete {
                this.submit_code(window, cx);
            }
        });
    }

    /// The phone field changed: re-group the digits, refresh the country.
    pub(super) fn signin_phone_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.auth_ui.phone_input.read(cx).value().to_string();
        if value == self.auth_ui.signin.phone_text {
            return;
        }
        let countries = self.signin_countries();
        let formatted = phone::format_international(&value, &countries);
        self.auth_ui.signin.touched = true;
        self.auth_ui.signin.hint = None;
        self.auth_ui.signin.phone_text = formatted.text.clone();
        if formatted.text != value {
            // `set_value` puts the cursor at the start; without moving it
            // back, the next digit lands in front and the number reads
            // reversed. It goes after the same digits as before.
            self.auth_ui.phone_input.update(cx, |input, cx| {
                let at = phone::cursor_after_format(&value, input.cursor(), &formatted.text);
                input.set_value(formatted.text, window, cx);
                input.set_selected_range(at..at, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn signin_pick_country(
        &mut self,
        iso: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let countries = self.signin_countries();
        let Some(code) = countries
            .iter()
            .find(|country| country.iso == iso)
            .and_then(|country| country.calling_codes.first())
        else {
            return;
        };
        let text = format!("+{code}");
        self.auth_ui.signin.phone_text = text.clone();
        self.auth_ui.signin.touched = true;
        self.auth_ui.signin.hint = None;
        self.auth_ui.signin.picker_open = false;
        self.auth_ui
            .signin
            .search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.auth_ui.phone_input.update(cx, |input, cx| {
            // The cursor after the calling code, ready for the number.
            let end = text.len();
            input.set_value(text, window, cx);
            input.set_selected_range(end..end, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn signin_toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.auth_ui.signin.picker_open.toggle();
        if self.auth_ui.signin.picker_open {
            // A list that failed is asked again when the picker opens.
            self.retry_countries(cx);
            // The popover mounts on the next frame and takes focus then.
            let search = self.auth_ui.signin.search.clone();
            window.defer(cx, move |window, cx| {
                search.update(cx, |input, cx| input.focus(window, cx));
            });
        }
        cx.notify();
    }

    /// Validate what is in the phone field. `Ok` carries the E.164 number
    /// for TDLib and the grouped text for display.
    pub(super) fn signin_checked_phone(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(String, String)> {
        let countries = self.signin_countries();
        let value = self.auth_ui.phone_input.read(cx).value().to_string();
        let formatted = phone::format_international(&value, &countries);
        match phone::e164(&formatted) {
            Some(number) => {
                self.auth_ui.signin.hint = None;
                Some((number, formatted.text))
            }
            None => {
                self.auth_ui.signin.hint = phone::validate(&formatted)
                    .message()
                    .or(Some(tr(keys::BAD_PHONE)));
                cx.notify();
                None
            }
        }
    }

    /// Advance `phone_step` by the answer to its own request: accepted
    /// moves to the code step, a refusal or a request that is gone with no
    /// answer returns to what was before; leaving the code step ends
    /// "Wrong number?".
    fn sync_phone_step(&mut self, auth: &AuthorizationState) {
        if let PhoneStep::Sending { request, .. } = &self.auth_ui.signin.phone_step {
            let request = *request;
            let accepted = match self.live.as_mut() {
                Some(live) => {
                    let session = &mut live.driver.session;
                    match session.acks.take(request) {
                        Some(Answer::Done) => Some(true),
                        Some(Answer::Failed(_)) => Some(false),
                        None if session.requests.get(request).is_some() => None,
                        None => Some(false),
                    }
                }
                None => Some(false),
            };
            let Some(accepted) = accepted else {
                return;
            };
            let step = &mut self.auth_ui.signin.phone_step;
            *step = std::mem::take(step).settled(accepted);
        }
        let step = &mut self.auth_ui.signin.phone_step;
        if !matches!(auth, AuthorizationState::WaitCode { .. })
            && let PhoneStep::Editing { sent_to } = step
        {
            *step = PhoneStep::CodeSentTo(std::mem::take(sent_to));
        }
    }

    /// "Wrong number?" on the code screen.
    fn signin_wrong_number(&mut self, cx: &mut Context<Self>) {
        let sent_to = self.auth_ui.signin.phone_step.code_phone().to_string();
        self.auth_ui.signin.phone_step = PhoneStep::Editing { sent_to };
        self.auth_ui.signin.hint = None;
        cx.notify();
    }

    fn signin_error(&mut self) -> Option<(AuthRequestError, i64)> {
        let err = self
            .session()
            .and_then(|session| session.auth_state.last_auth_error)
            .or(self.auth_ui.signin.demo_error);
        self.auth_ui.signin.error_clock.observe(err)
    }

    /// Re-render once a second while any countdown on screen is running.
    fn arm_signin_tick(&mut self, cx: &mut Context<Self>) {
        if self.auth_ui.signin.ticker.is_armed() {
            return;
        }
        // The task is the armed state: a tick dropped by a switch leaves
        // nothing stuck, the new screen's ticker starts idle.
        let tick = self.spawn_screen(cx, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = this.update(cx, |this, cx| {
                this.auth_ui.signin.ticker = Ticker::Idle;
                cx.notify();
            });
        });
        self.auth_ui.signin.ticker = Ticker::Armed { _task: tick };
    }

    /// Title/body overrides: delivery text on the code step, the phone
    /// prompt while correcting the number.
    pub(super) fn signin_view(&self, auth: &AuthView, state: &AuthorizationState) -> AuthView {
        let mut view = auth.clone();
        match state {
            AuthorizationState::WaitCode { delivery, .. }
                if self.auth_ui.signin.phone_step.is_editing() =>
            {
                let _ = delivery;
                view.title = tr(keys::Q_OPS_YOUR_PHONE_NUMBER);
                view.body = tr(keys::PHONE_DESC).to_string();
            }
            AuthorizationState::WaitCode {
                code_length,
                delivery,
            } => {
                view.title = signin::code_step_title(delivery.kind);
                view.body = signin::code_step_body(
                    delivery,
                    *code_length,
                    self.auth_ui.signin.phone_step.code_phone(),
                );
            }
            AuthorizationState::WaitPhoneNumber => {
                view.body = tr(keys::PHONE_DESC).to_string();
            }
            _ => {}
        }
        view
    }

    pub(super) fn signin_phone_visible(&self, state: &AuthorizationState) -> bool {
        matches!(state, AuthorizationState::WaitPhoneNumber)
            || (self.auth_ui.signin.phone_step.is_editing()
                && matches!(state, AuthorizationState::WaitCode { .. }))
    }

    /// Error line, banned box and flood lock for the current screen.
    /// Returns the elements to append and whether submits are locked.
    pub(super) fn signin_error_elements(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, bool) {
        let mut out = Vec::new();
        let Some((err, elapsed)) = self.signin_error() else {
            return (out, false);
        };
        let locked = signin::flood_remaining(&err, elapsed).is_some_and(|left| left > 0);
        if locked {
            self.arm_signin_tick(cx);
        }
        if err.class == quill::telegram::envelope::ErrorClass::PhoneBanned {
            if !self.auth_ui.signin.error_clock.banner_dismissed() {
                out.push(self.banned_box(cx));
            }
            return (out, locked);
        }
        out.push(
            div()
                .id("auth-error")
                .role(Role::Alert)
                .w_full()
                .text_sm()
                .text_center()
                .text_color(cx.theme().danger)
                .child(signin::auth_error_line(&err, elapsed))
                .into_any_element(),
        );
        (out, locked)
    }

    /// tdesktop's `ShowPhoneBannedError` box: the text, OK, and Help which
    /// opens a prefilled mail to Telegram's login support.
    fn banned_box(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // The number that was refused is still in the phone field.
        let countries = self.signin_countries();
        let value = self.auth_ui.phone_input.read(cx).value().to_string();
        let phone = phone::format_international(&value, &countries).text;
        div()
            .id("phone-banned-box")
            .role(Role::AlertDialog)
            .aria_label(tr(keys::SIGNIN_BANNED_TEXT))
            .w_full()
            .p_4()
            .gap_3()
            .flex()
            .flex_col()
            .items_center()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().danger)
            .bg(cx.theme().secondary)
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr(keys::SIGNIN_BANNED_TEXT)),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("banned-help")
                            .label(tr(keys::SIGNIN_BANNED_HELP))
                            .ghost()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let url = signin::banned_help_mailto(
                                    &phone,
                                    quill::version::APP,
                                    std::env::consts::OS,
                                );
                                this.open_link(&url, cx);
                            })),
                    )
                    .child(
                        Button::new("banned-ok")
                            .label(tr(keys::BOX_OK))
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.auth_ui.signin.error_clock.dismiss_banner();
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    /// Country button, optional picker and the formatted phone field.
    pub(super) fn signin_phone_section(
        &mut self,
        busy: bool,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let countries = self.signin_countries();
        let value = self.auth_ui.phone_input.read(cx).value().to_string();
        let formatted = phone::format_international(&value, &countries);
        let selected = phone::country_for_digits(&formatted.digits, &countries)
            .cloned()
            .or_else(|| {
                if formatted.digits.is_empty() {
                    self.signin_guess_iso()
                        .and_then(|iso| countries.iter().find(|c| c.iso == iso).cloned())
                } else {
                    None
                }
            });
        let label = match &selected {
            Some(country) => format!(
                "{}  {}  {}",
                country.flag,
                country.name,
                country.display_code()
            ),
            None => tr(keys::Q_OPS_SELECT_COUNTRY).to_string(),
        };
        let mut out: Vec<AnyElement> = Vec::new();
        // The country list drops down over the card from a field-shaped
        // button (tdesktop's country field), so opening it does not push
        // the card around.
        let view = cx.entity().downgrade();
        let list_view = view.clone();
        out.push(
            Popover::new("country-select-menu")
                .anchor(Anchor::TopLeft)
                .open(self.auth_ui.signin.picker_open)
                .on_open_change(move |open, window, cx| {
                    let open = *open;
                    let _ = view.update(cx, |this, cx| {
                        if this.auth_ui.signin.picker_open != open {
                            this.signin_toggle_picker(window, cx);
                        }
                    });
                })
                .trigger(
                    Button::new("country-select")
                        .label(label)
                        .outline()
                        .w_full()
                        .h(px(40.))
                        .dropdown_caret(true),
                )
                .content(move |_, _, cx| {
                    list_view
                        .update(cx, |this, cx| {
                            let countries = this.signin_countries();
                            this.country_picker(&countries, cx)
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                })
                .into_any_element(),
        );
        out.push(
            Textarea::new(&self.auth_ui.phone_input)
                .aria_label(tr(keys::Q_OPS_PHONE_NUMBER))
                .h(px(40.))
                .into_any_element(),
        );
        if let Some(hint) = self.auth_ui.signin.hint {
            out.push(
                div()
                    .id("phone-hint")
                    .role(Role::Alert)
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(hint)
                    .into_any_element(),
            );
        }
        out.push(
            Button::new("submit-phone")
                .label(tr(keys::CONTINUE))
                .primary()
                .w_full()
                .loading(busy)
                .disabled(busy || locked)
                .on_click(cx.listener(|this, _, window, cx| this.submit_phone(window, cx)))
                .into_any_element(),
        );
        if let PhoneStep::Editing { sent_to } = &self.auth_ui.signin.phone_step {
            let sent_to = sent_to.clone();
            out.push(
                Button::new("phone-edit-back")
                    .label(tr(keys::Q_OPS_BACK))
                    .ghost()
                    .w_full()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.auth_ui.signin.phone_step = PhoneStep::CodeSentTo(sent_to.clone());
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        out
    }

    fn country_picker(&mut self, countries: &[Country], cx: &mut Context<Self>) -> AnyElement {
        let query = self.auth_ui.signin.search.read(cx).value().to_string();
        let hits = phone::search_countries(countries, &query);
        let muted = cx.theme().muted_foreground;
        let hover = cx.theme().secondary;
        let mut list = div()
            .id("country-list")
            .w_full()
            .max_h(px(240.))
            .overflow_y_scroll()
            .with_scrollbar()
            .flex()
            .flex_col();
        if hits.is_empty() && self.countries_failed() {
            list = list.child(self.countries_failed_row("signin", cx));
        } else if hits.is_empty() {
            list = list.child(
                div()
                    .p_3()
                    .text_sm()
                    .text_color(muted)
                    .child(tr(keys::Q_OPS_COUNTRY_NOT_FOUND)),
            );
        }
        for (index, country) in hits.iter().enumerate() {
            let iso = country.iso.clone();
            list = list.child(
                div()
                    .id(("country-row", index))
                    .w_full()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.signin_pick_country(&iso, window, cx);
                    }))
                    .child(div().w(px(24.)).child(country.flag.clone()))
                    .child(div().flex_1().text_sm().child(country.name.clone()))
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(country.display_code()),
                    ),
            );
        }
        div()
            .id("country-picker")
            .w(px(PICKER_WIDTH))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                Input::new(&self.auth_ui.signin.search)
                    .aria_label(tr(keys::Q_OPS_SEARCH_COUNTRIES)),
            )
            .child(list)
            .into_any_element()
    }

    /// Code entry, resend countdown, "Wrong number?" and the email reset.
    pub(super) fn signin_code_section(
        &mut self,
        busy: bool,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = vec![
            Textarea::new(&self.auth_ui.code_input)
                .aria_label(tr(keys::Q_OPS_SIGN_IN_CODE))
                .h(px(40.))
                .into_any_element(),
            Button::new("submit-code")
                .label(tr(keys::CONTINUE))
                .primary()
                .w_full()
                .loading(busy)
                .disabled(busy || locked)
                .on_click(cx.listener(|this, _, window, cx| this.submit_code(window, cx)))
                .into_any_element(),
        ];
        let auth = self.current_auth();
        let mut ticking = false;
        match &auth {
            AuthorizationState::WaitCode { delivery, .. } => {
                let elapsed = self.auth_ui.signin.step_clock.code_elapsed();
                if let Some(url) = signin::fragment_url(delivery) {
                    let url = url.to_string();
                    out.insert(
                        0,
                        Button::new("open-fragment")
                            .label(tr(keys::Q_OPS_OPEN_FRAGMENT))
                            .primary()
                            .w_full()
                            .on_click(cx.listener(move |this, _, _, cx| this.open_link(&url, cx)))
                            .into_any_element(),
                    );
                }
                if let Some(option) = signin::resend_option(delivery, elapsed) {
                    ticking |= !option.ready;
                    out.push(
                        Button::new("resend-code")
                            .label(option.label)
                            .ghost()
                            .w_full()
                            .disabled(!option.ready || busy)
                            .on_click(cx.listener(|this, _, _, cx| this.resend_code(cx)))
                            .into_any_element(),
                    );
                }
                out.push(
                    Button::new("wrong-number")
                        .label(tr(keys::Q_OPS_WRONG_NUMBER))
                        .ghost()
                        .w_full()
                        .on_click(cx.listener(|this, _, _, cx| this.signin_wrong_number(cx)))
                        .into_any_element(),
                );
            }
            AuthorizationState::WaitEmailCode { reset, .. } => {
                out.push(
                    Button::new("resend-code")
                        .label(tr(keys::Q_OPS_SEND_THE_CODE_AGAIN))
                        .ghost()
                        .w_full()
                        .on_click(cx.listener(|this, _, _, cx| this.resend_code(cx)))
                        .into_any_element(),
                );
                let elapsed = self.auth_ui.signin.step_clock.email_elapsed();
                if let Some(label) = signin::email_reset_label(*reset, elapsed) {
                    match reset {
                        EmailResetState::Available { .. } => out.push(
                            Button::new("reset-login-email")
                                .label(label)
                                .ghost()
                                .w_full()
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| this.reset_login_email(cx)))
                                .into_any_element(),
                        ),
                        _ => {
                            ticking = true;
                            out.push(
                                div()
                                    .id("email-reset-pending")
                                    .text_sm()
                                    .text_center()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(label)
                                    .into_any_element(),
                            );
                        }
                    }
                }
            }
            _ => {}
        }
        if ticking {
            self.arm_signin_tick(cx);
        }
        out
    }

    /// `resetAuthenticationEmailAddress` from the email-code step.
    fn reset_login_email(&mut self, cx: &mut Context<Self>) {
        if self.live.is_none() {
            return;
        }
        let Some(result) = self.send_auth(|driver| driver.reset_login_email()) else {
            return;
        };
        self.screen.connection.set_note_for(
            &self.screen.windows,
            match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_OPS_EMAIL_RESET_REQUESTED_WAITING_FOR)),
                Err(_) => StatusNote::error(tr(keys::Q_OPS_COULD_NOT_RESET_THE_EMAIL)),
            },
        );
        cx.notify();
    }
}

#[cfg(test)]
mod phone_step_tests {
    use super::PhoneStep;
    use quill::ids::RequestId;

    /// A number TDLib rejects leaves the old number on the code step.
    #[test]
    fn a_rejected_number_returns_to_the_form_with_the_old_number() {
        let editing = PhoneStep::Editing {
            sent_to: "+1 555 0100".into(),
        };
        let sending = PhoneStep::Sending {
            request: RequestId(1),
            phone: "+1 555 0199".into(),
            back: Box::new(editing.clone()),
        };
        assert!(sending.is_editing(), "the phone form stays up while sent");
        assert_eq!(sending.code_phone(), "+1 555 0100");
    }

    /// The answer to the request decides: accepted names the number, a
    /// refusal or a lost request returns to the old step.
    #[test]
    fn the_answer_to_the_sent_number_moves_the_step() {
        let sending = || PhoneStep::Sending {
            phone: "+1 555 0199".into(),
            back: Box::new(PhoneStep::CodeSentTo("+1 555 0100".into())),
            request: RequestId(3),
        };
        assert_eq!(
            sending().settled(true),
            PhoneStep::CodeSentTo("+1 555 0199".into())
        );
        assert_eq!(
            sending().settled(false),
            PhoneStep::CodeSentTo("+1 555 0100".into())
        );
        assert_eq!(PhoneStep::Entering.settled(true), PhoneStep::Entering);
    }

    /// From the phone form the code step names the number as it is sent.
    #[test]
    fn the_code_step_names_the_number_it_was_sent_to() {
        let first = PhoneStep::Sending {
            request: RequestId(2),
            phone: "+1 555 0100".into(),
            back: Box::new(PhoneStep::Entering),
        };
        assert!(!first.is_editing());
        assert_eq!(first.code_phone(), "+1 555 0100");
        assert_eq!(PhoneStep::Entering.code_phone(), "");
        assert_eq!(
            PhoneStep::CodeSentTo("+1 555 0100".into()).code_phone(),
            "+1 555 0100"
        );
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "signin_phone_typing_tests.rs"]
mod phone_typing_tests;
