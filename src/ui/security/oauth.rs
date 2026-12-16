//! Telegram OAuth login approval modal (`DialogKind::OauthApproval`).
//!
//! Strict non-TON policy: Quill never offers TON Wallet / TON Connect binding.
//! Requests asking for TON wallet access show an explicit unsupported notice and
//! allow non-TON sign-in only (or link to official Telegram apps).
#![deny(clippy::indexing_slicing)]

use super::passkeys::once;
use crate::ui::app::QuillApp;
use crate::ui::shell::{DialogKind, QuillShell, dialog_title, scrollable_dialog_content};
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};
use quill::oauth::{OauthAction, OauthLinkInfo, OauthOutcome, OauthStage, validate_redirect_url};
use quill::ton_wallet::OFFICIAL_APPS_URL;

/// Renders inline `**bold**` runs from translated `lng_url_auth_*` copy cleanly
/// without leaving literal markdown asterisks or orphaned wrap punctuation.
fn render_bold_text(text: &str, cx: &App) -> Div {
    let (plain, bold) = quill::lang::format::split_bold(text);
    let style = HighlightStyle {
        font_weight: Some(FontWeight::SEMIBOLD),
        color: Some(cx.theme().foreground),
        ..Default::default()
    };
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(StyledText::new(plain).with_highlights(bold.into_iter().map(|range| (range, style))))
}

fn oauth_header_icon(icon: IconName, cx: &App) -> Div {
    div().w_full().flex().justify_center().pt_1().child(
        div()
            .size(px(48.))
            .rounded_full()
            .bg(cx.theme().primary.opacity(0.12))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(icon).size(px(24.)).text_color(cx.theme().primary)),
    )
}

fn meta_row(label: &'static str, value: String, cx: &App) -> Div {
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap_3()
        .text_xs()
        .child(
            div()
                .flex_none()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            div()
                .min_w_0()
                .text_right()
                .font_medium()
                .text_color(cx.theme().foreground)
                .child(value),
        )
}

fn outcome_toast_text(domain: &str, phone_requested: bool, phone_shared: bool) -> String {
    if phone_requested && !phone_shared {
        tr_with(
            keys::URL_AUTH_PHONE_TOAST_GOOD_NO_PHONE,
            &[("domain", domain)],
        )
    } else {
        tr_with(keys::URL_AUTH_PHONE_TOAST_GOOD, &[("domain", domain)])
    }
}

impl QuillApp {
    /// Entry point from `internalLinkTypeOauth` external deep links.
    pub(in crate::ui) fn open_oauth_url(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut()
            && live.driver.open_oauth_link(url, "", "").is_ok()
        {
            self.open_box(DialogKind::OauthApproval);
        }
        cx.notify();
    }

    /// Decline or clear when the OAuth dialog closes (Esc, backdrop, X, Farewell).
    pub(in crate::ui) fn close_oauth_dialog(&mut self) {
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.decline_oauth_request();
        } else if let Some(demo) = self.demo_session.as_mut() {
            demo.auth_state.oauth.clear();
        }
    }

    /// Consumes completed OAuth outcomes (opening verified `http://`/`https://`
    /// redirect URLs or surfacing toast notifications).
    pub(in crate::ui) fn drain_oauth(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(outcome) = self
            .session_mut()
            .and_then(|session| session.auth_state.oauth.take_outcome())
        else {
            return false;
        };
        match outcome {
            OauthOutcome::AcceptedOpenUrl {
                url,
                domain,
                phone_requested,
                phone_shared,
            } => {
                if let Some(safe) = validate_redirect_url(&url) {
                    self.open_web_link(safe, tr(keys::Q_CHAT_COULD_NOT_OPEN_LINK), cx);
                    self.set_note(StatusNote::info(outcome_toast_text(
                        &domain,
                        phone_requested,
                        phone_shared,
                    )));
                } else {
                    self.set_note(StatusNote::error(tr(keys::Q_OAUTH_REDIRECT_BLOCKED)));
                }
            }
            OauthOutcome::AcceptedBlockedRedirect { .. } => {
                self.set_note(StatusNote::error(tr(keys::Q_OAUTH_REDIRECT_BLOCKED)));
            }
            OauthOutcome::AcceptedToast {
                domain,
                phone_requested,
                phone_shared,
            } => {
                self.set_note(StatusNote::info(outcome_toast_text(
                    &domain,
                    phone_requested,
                    phone_shared,
                )));
            }
            OauthOutcome::Declined => {
                self.set_note(StatusNote::silent(tr(keys::Q_OAUTH_DECLINED)));
            }
        }
        true
    }

    fn oauth_bot_name(&self, info: &OauthLinkInfo) -> String {
        if info.bot_user_id <= 0 {
            return info.display_target();
        }
        self.session()
            .and_then(|s| s.user(info.bot_user_id))
            .map(|u| u.display_name())
            .unwrap_or_else(|| {
                tr_with(
                    keys::Q_OAUTH_UNKNOWN_BOT,
                    &[("id", &info.bot_user_id.to_string())],
                )
            })
    }

    fn own_oauth_identity(&self, info: &OauthLinkInfo) -> (Option<String>, Option<String>) {
        let Some(session) = self.session() else {
            return (None, None);
        };
        let target_id = if info.user_id > 0 {
            Some(info.user_id)
        } else {
            session.my_user_id
        };
        let user = target_id
            .and_then(|id| session.user(id))
            .or_else(|| session.my_user_id.and_then(|id| session.user(id)));
        let name = user.map(|u| u.display_name()).filter(|s| !s.is_empty());
        let phone = user
            .map(|u| crate::ui::group_panels::format_phone(&u.phone_number))
            .filter(|s| !s.is_empty());
        (name, phone)
    }

    fn oauth_stage(&self) -> OauthStage {
        self.session()
            .map(|s| s.auth_state.oauth.stage.clone())
            .unwrap_or_default()
    }

    fn build_oauth_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::OauthApproval, |this, _, cx| {
                this.close_oauth_dialog();
                cx.notify();
            });
        app.update(cx, |this, cx| {
            let stage = this.oauth_stage();
            let theme = cx.theme();
            let muted = theme.muted_foreground;
            let border = theme.border;
            let danger_color = theme.danger;
            let (body, footer): (AnyElement, AnyElement) = match stage {
                OauthStage::Idle => (div().into_any_element(), div().into_any_element()),
                OauthStage::Loading {
                    domain_hint,
                    location_hint,
                    ..
                } => {
                    let body = div()
                        .id("oauth-loading")
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .py_4()
                        .child(oauth_header_icon(IconName::UserCheck, cx))
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child(tr(keys::Q_OAUTH_LOADING)),
                        )
                        .when(!domain_hint.is_empty(), |col| {
                            col.child(div().text_xs().text_color(muted).child(tr_with(
                                keys::Q_OAUTH_FROM_BROWSER_HINT,
                                &[("domain", &domain_hint)],
                            )))
                        })
                        .when(!location_hint.is_empty(), |col| {
                            col.child(div().text_xs().text_color(muted).child(location_hint))
                        })
                        .into_any_element();
                    let footer = div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .child(
                            Button::new("oauth-cancel-loading")
                                .label(tr(keys::CANCEL))
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_oauth_dialog();
                                    cx.notify();
                                })),
                        )
                        .into_any_element();
                    (body, footer)
                }
                OauthStage::MatchCode { info } => this.oauth_match_code_view(&info, None, cx),
                OauthStage::CheckingMatchCode {
                    info, match_code, ..
                } => this.oauth_match_code_view(&info, Some(&match_code), cx),
                OauthStage::Confirming {
                    info,
                    selected_match_code,
                    allow_write_access,
                    allow_phone_number_access,
                    ..
                } => this.oauth_confirm_view(
                    &info,
                    selected_match_code.as_deref(),
                    allow_write_access,
                    allow_phone_number_access,
                    None,
                    cx,
                ),
                OauthStage::Submitting { domain, action, .. } => {
                    let msg = match action {
                        OauthAction::Approve => keys::Q_OAUTH_SUBMITTING,
                        OauthAction::Decline => keys::Q_OAUTH_DECLINING,
                    };
                    let body = div()
                        .id("oauth-submitting")
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .py_4()
                        .child(oauth_header_icon(IconName::UserCheck, cx))
                        .child(
                            div()
                                .text_base()
                                .font_semibold()
                                .child(tr_with(keys::URL_AUTH_LOGIN_TITLE, &[("domain", &domain)])),
                        )
                        .child(div().text_sm().text_color(muted).child(tr(msg)))
                        .into_any_element();
                    let footer = div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .child(
                            Button::new("oauth-submitting-busy")
                                .label(tr(msg))
                                .primary()
                                .disabled(true)
                                .loading(true),
                        )
                        .into_any_element();
                    (body, footer)
                }
                OauthStage::Failed {
                    url,
                    domain_hint,
                    error,
                    retryable,
                } => {
                    let body = div()
                        .id("oauth-failed")
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(oauth_header_icon(IconName::TriangleAlert, cx))
                        .when(!domain_hint.is_empty(), |col| {
                            col.child(div().text_base().font_semibold().text_center().child(
                                tr_with(keys::URL_AUTH_LOGIN_TITLE, &[("domain", &domain_hint)]),
                            ))
                            .child(
                                div()
                                    .text_sm()
                                    .text_center()
                                    .text_color(muted)
                                    .child(tr_with(
                                        keys::URL_AUTH_PHONE_TOAST_BAD,
                                        &[("domain", &domain_hint)],
                                    )),
                            )
                        })
                        .child(
                            div()
                                .id("oauth-error")
                                .test_support()
                                .role(Role::Alert)
                                .aria_label(error.clone())
                                .rounded_md()
                                .border_1()
                                .border_color(border)
                                .bg(danger_color.opacity(0.08))
                                .p_3()
                                .text_sm()
                                .text_color(danger_color)
                                .child(error),
                        )
                        .into_any_element();
                    let footer = div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .when(retryable && !url.is_empty(), |row| {
                            row.child(
                                Button::new("oauth-retry")
                                    .label(tr(keys::Q_PREFS_RETRY))
                                    .primary()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_oauth_url(&url, cx);
                                    })),
                            )
                        })
                        .child(
                            Button::new("oauth-close")
                                .label(tr(keys::CLOSE))
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_oauth_dialog();
                                    cx.notify();
                                })),
                        )
                        .into_any_element();
                    (body, footer)
                }
            };
            dialog
                .overlay(true)
                .title(dialog_title(tr(keys::Q_OAUTH_DIALOG_TITLE)))
                .width(px(440.))
                .content(scrollable_dialog_content(once(body)))
                .footer(footer)
                .on_close(on_close)
        })
    }

    fn oauth_match_code_view(
        &self,
        info: &OauthLinkInfo,
        checking_code: Option<&str>,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let muted = cx.theme().muted_foreground;
        let domain = info.display_target();
        let checking = checking_code.is_some();
        let mut codes_row = div()
            .id("oauth-match-codes")
            .flex()
            .flex_wrap()
            .justify_center()
            .gap_3()
            .py_2();
        for (idx, code) in info.match_codes.iter().enumerate() {
            let value = code.clone();
            let selected = checking_code == Some(value.as_str());
            codes_row = codes_row.child(
                Button::new(SharedString::from(format!("oauth-match-code-{idx}")))
                    .label(value.clone())
                    .large()
                    .outline()
                    .disabled(checking)
                    .loading(selected)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(live) = this.live.as_mut() {
                            let _ = live.driver.check_oauth_match_code(&value);
                        } else if let Some(demo) = this.demo_session.as_mut() {
                            let req = quill::ids::RequestId(1);
                            demo.auth_state
                                .oauth
                                .begin_check_match_code(value.clone(), req);
                            demo.auth_state.oauth.match_code_ok(req);
                        }
                        cx.notify();
                    })),
            );
        }
        let body = div()
            .id("oauth-match-code-stage")
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .child(oauth_header_icon(IconName::Shield, cx))
            .child(
                div()
                    .id("oauth-target-heading")
                    .role(Role::Heading)
                    .text_base()
                    .font_semibold()
                    .text_center()
                    .child(tr_with(keys::URL_AUTH_LOGIN_TITLE, &[("domain", &domain)])),
            )
            .child(
                div()
                    .text_sm()
                    .text_center()
                    .text_color(muted)
                    .child(tr(keys::URL_AUTH_MATCH_CODE_TITLE)),
            )
            .child(codes_row)
            .when(checking, |col| {
                col.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::Q_OAUTH_VERIFYING_CODE)),
                )
            })
            .into_any_element();
        let footer = div()
            .w_full()
            .flex()
            .justify_end()
            .child(
                Button::new("oauth-decline")
                    .label(tr(keys::COMMUNITY_REQUEST_DECLINE))
                    .ghost()
                    .disabled(checking)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_oauth_dialog();
                        cx.notify();
                    })),
            )
            .into_any_element();
        (body, footer)
    }

    fn oauth_confirm_view(
        &self,
        info: &OauthLinkInfo,
        selected_inline_code: Option<&str>,
        allow_write: bool,
        allow_phone: bool,
        _submitting: Option<OauthAction>,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let danger_color = theme.danger;
        let domain = info.display_target();
        let bot_name = self.oauth_bot_name(info);
        let (own_name, own_phone) = self.own_oauth_identity(info);
        let access_copy = if info.from_app {
            tr(keys::URL_AUTH_APP_ACCESS)
        } else {
            tr(keys::URL_AUTH_SITE_ACCESS)
        };
        let device = info.device_line();
        let need_inline_code = !info.match_code_first && !info.match_codes.is_empty();
        let can_accept = !need_inline_code || selected_inline_code.is_some();

        let mut meta = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .rounded_md()
            .border_1()
            .border_color(border)
            .p_3();
        if !device.is_empty() {
            meta = meta.child(meta_row(tr(keys::URL_AUTH_DEVICE_LABEL), device, cx));
        }
        if !info.ip_address.is_empty() {
            meta = meta.child(meta_row(
                tr(keys::URL_AUTH_IP_LABEL),
                info.ip_address.clone(),
                cx,
            ));
        }
        if !info.location.is_empty() {
            meta = meta.child(meta_row(
                tr(keys::SESSIONS_LOCATION),
                info.location.clone(),
                cx,
            ));
        }
        if info.bot_user_id > 0 {
            meta = meta.child(meta_row(tr(keys::Q_OAUTH_BOT_LABEL), bot_name.clone(), cx));
        }
        meta = meta.child(
            div()
                .pt_1()
                .text_xs()
                .text_color(muted)
                .child(tr(keys::URL_AUTH_LOGIN_ATTEMPT)),
        );

        let mut body = div()
            .id("oauth-dialog-body")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .child(oauth_header_icon(IconName::UserCheck, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("oauth-target-heading")
                            .test_support()
                            .role(Role::Heading)
                            .text_base()
                            .font_semibold()
                            .text_center()
                            .child(tr_with(keys::URL_AUTH_LOGIN_TITLE, &[("domain", &domain)])),
                    )
                    .when_some(own_name, |col, user| {
                        col.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(tr_with(keys::Q_OAUTH_AS_USER, &[("user", &user)])),
                        )
                    }),
            )
            .child(render_bold_text(access_copy, cx))
            .child(meta);

        if need_inline_code {
            let mut row = div()
                .id("oauth-inline-codes")
                .flex()
                .flex_wrap()
                .gap_2()
                .pt_1();
            for (idx, code) in info.match_codes.iter().enumerate() {
                let value = code.clone();
                let picked = selected_inline_code == Some(value.as_str());
                let btn = Button::new(SharedString::from(format!("oauth-inline-code-{idx}")))
                    .label(value.clone())
                    .small();
                let btn = if picked { btn.primary() } else { btn.outline() };
                row = row.child(btn.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(session) = this.session_mut() {
                        session
                            .auth_state
                            .oauth
                            .select_inline_match_code(value.clone());
                    }
                    cx.notify();
                })));
            }
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .p_3()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .child(tr(keys::URL_AUTH_MATCH_CODE_TITLE)),
                    )
                    .child(row),
            );
        }

        if info.request_write_access {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        Checkbox::new("oauth-write-access")
                            .label(tr(keys::URL_AUTH_ALLOW_MESSAGES_LABEL))
                            .checked(allow_write)
                            .on_click(cx.listener(|this, &on: &bool, _, cx| {
                                if let Some(session) = this.session_mut() {
                                    session.auth_state.oauth.set_allow_write(on);
                                }
                                cx.notify();
                            })),
                    )
                    .child(div().pl_6().text_xs().text_color(muted).child(tr_with(
                        keys::URL_AUTH_ALLOW_MESSAGES_ABOUT,
                        &[("bot", &bot_name)],
                    ))),
            );
        }

        if info.request_phone_number_access {
            let label = match own_phone.as_deref() {
                Some(phone) => tr_with(keys::Q_OAUTH_SHARE_PHONE, &[("phone", phone)]),
                None => tr(keys::Q_OAUTH_PHONE_NOT_SET).to_string(),
            };
            body = body
                .child(
                    Checkbox::new("oauth-phone-access")
                        .label(label)
                        .checked(allow_phone)
                        .on_click(cx.listener(|this, &on: &bool, _, cx| {
                            if let Some(session) = this.session_mut() {
                                session.auth_state.oauth.set_allow_phone(on);
                            }
                            cx.notify();
                        })),
                )
                .when(allow_phone, |col| {
                    let phone_display = own_phone.as_deref().unwrap_or("—");
                    let sure = tr_with(
                        keys::URL_AUTH_PHONE_SURE_TEXT,
                        &[("domain", &domain), ("phone", phone_display)],
                    )
                    .replace("\n\n", " ");
                    col.child(div().pl_6().child(render_bold_text(&sure, cx)))
                });
        }

        if info.request_ton_wallet_access {
            body = body.child(
                div()
                    .id("oauth-ton-unsupported-banner")
                    .test_support()
                    .role(Role::Alert)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .rounded_md()
                    .border_1()
                    .border_color(danger_color.opacity(0.4))
                    .bg(danger_color.opacity(0.08))
                    .p_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_semibold()
                            .text_color(danger_color)
                            .child(Icon::new(IconName::TriangleAlert).size(px(14.)))
                            .child(tr(keys::URL_AUTH_WALLET_LABEL)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.foreground)
                            .child(tr(keys::Q_OAUTH_TON_UNSUPPORTED)),
                    )
                    .child(
                        div().flex().child(
                            Button::new("oauth-official-apps")
                                .label(tr(keys::Q_OAUTH_OPEN_OFFICIAL_APPS))
                                .link()
                                .xsmall()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_web_link(
                                        OFFICIAL_APPS_URL,
                                        tr(keys::Q_CHAT_COULD_NOT_OPEN_LINK),
                                        cx,
                                    );
                                })),
                        ),
                    ),
            );
        }

        let footer = div()
            .w_full()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("oauth-decline")
                    .label(tr(keys::COMMUNITY_REQUEST_DECLINE))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_oauth_dialog();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("oauth-accept")
                    .label(tr(keys::URL_AUTH_LOGIN_BUTTON))
                    .primary()
                    .disabled(!can_accept)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(live) = this.live.as_mut() {
                            let _ = live.driver.accept_oauth_request();
                        } else if let Some(demo) = this.demo_session.as_mut() {
                            let req = quill::ids::RequestId(2);
                            demo.auth_state
                                .oauth
                                .begin_submit(OauthAction::Approve, req);
                            demo.auth_state.oauth.accept_ok(req, String::new());
                        }
                        cx.notify();
                    })),
            )
            .into_any_element();
        (body.into_any_element(), footer)
    }
}

crate::ui::shell::register_dialogs! {
    OauthApproval => DialogSpec::new(
        2450,
        |app| app.session().is_some_and(|s| s.auth_state.oauth.is_open()),
        QuillApp::build_oauth_dialog,
    )
    .close(|app, _, cx| {
        app.close_oauth_dialog();
        cx.notify();
    }),
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "oauth_tests.rs"]
mod tests;
