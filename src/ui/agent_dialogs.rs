//! The dialogs of Agent access: the request an agent files with
//! `request_access`, the consent for "All other chats" in Settings, and
//! "Reset the agent token?". The request is derived from
//! `quill::agent::prompts::current`, the consent and the reset
//! from `AgentUi::shown`.
#![deny(clippy::indexing_slicing)]

use super::agent_state::{AgentBox, AllChatsConsent, is_secret_chat_id};
use super::app::QuillApp;
use super::shell::{DialogKind, QuillShell};
use crate::ui::scroll_bar::ScrollBarred as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::agent::grants::Scope;
use quill::agent::prompts::{Ask, Prompt, Risk};
use quill::lang::{keys, tr, tr_with};
use std::cell::Cell;
use std::rc::Rc;

/// A warning with readable text: the kit's amber text on its pale amber
/// fill misses WCAG AA in the light theme, so the text takes the
/// foreground color and the fill and border keep the warning tint.
fn warning(id: &'static str, text: &'static str, cx: &App) -> Alert {
    Alert::warning(id, text).text_color(cx.theme().foreground)
}

/// Agent-supplied text is shown, never trusted: cap what a title or a
/// quote can take.
fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut clipped: String = text.chars().take(max).collect();
    clipped.push('…');
    clipped
}

fn agent_name(prompt: &Prompt) -> String {
    let name = clip(&prompt.agent, 40);
    if name.is_empty() {
        tr(keys::Q_AGENT_REQUEST_UNKNOWN_AGENT).to_string()
    } else {
        name
    }
}

/// `Claude Code wants to read "Ann Lee"`, per ask and scope.
fn request_title(prompt: &Prompt) -> String {
    let agent = agent_name(prompt);
    let write = |scope: Scope| scope == Scope::ReadWrite;
    match &prompt.ask {
        Ask::Chat { title, scope, .. } => {
            let key = if write(*scope) {
                keys::Q_AGENT_REQUEST_WRITE_CHAT
            } else {
                keys::Q_AGENT_REQUEST_READ_CHAT
            };
            tr_with(key, &[("agent", &agent), ("chat", &clip(title, 60))])
        }
        Ask::AllChats { scope } => {
            let key = if write(*scope) {
                keys::Q_AGENT_REQUEST_WRITE_ALL
            } else {
                keys::Q_AGENT_REQUEST_READ_ALL
            };
            tr_with(key, &[("agent", &agent)])
        }
        Ask::Contacts => tr_with(keys::Q_AGENT_REQUEST_CONTACTS, &[("agent", &agent)]),
        Ask::Write { title, kind, .. } => tr_with(
            super::agent_labels::confirm_title_key(kind),
            &[("agent", &agent), ("chat", &clip(title, 60))],
        ),
        Ask::Raw { method, .. } => tr_with(
            keys::Q_AGENT_REQUEST_RAW,
            &[("agent", &agent), ("method", &clip(method, 60))],
        ),
    }
}

/// Opens a dialog's body and footer closures from elements built once.
fn dialog_with(
    dialog: Dialog,
    title: String,
    body: AnyElement,
    footer: impl IntoElement,
) -> Dialog {
    let body = Rc::new(Cell::new(Some(body)));
    dialog
        .overlay(true)
        .title(div().pr_6().child(super::shell::dialog_heading(title)))
        .content(super::shell::scrollable_dialog_content(
            move |content, _, _| {
                let body = body.take().unwrap_or_else(|| div().into_any_element());
                content.child(body)
            },
        ))
        .footer(footer)
}

fn footer_row() -> Div {
    div().flex().justify_end().gap_2()
}

impl QuillApp {
    /// A request from an agent is waiting for the active account.
    pub(super) fn agent_request_open(&self) -> bool {
        self.agent_request().is_some()
    }

    /// The consent for "All other chats" is open (never with access off).
    pub(super) fn agent_consent_open(&self) -> bool {
        self.agent_ui.consent().is_some() && quill::agent::access::enabled()
    }

    /// "Reset the agent token?" is open (never with access off).
    fn agent_reset_open(&self) -> bool {
        self.agent_ui.reset_open() && quill::agent::access::enabled()
    }

    /// The master switch was turned off: the consent and the token reset
    /// question end with it (the checks above only hide them meanwhile), so turning it on again does not bring back a question
    /// asked before (the consent would widen grants the user saw earlier).
    pub(in crate::ui) fn close_agent_boxes_for_access_off(&mut self, cx: &mut Context<Self>) {
        if self.agent_ui.consent().is_some() {
            self.cancel_all_chats(cx);
        }
        self.agent_ui.shown = AgentBox::None;
    }

    pub(super) fn build_agent_request_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let Some(prompt) = app.read(cx).agent_request() else {
            return dialog.overlay(true);
        };
        let on_close = {
            let prompt = prompt.clone();
            QuillShell::on_close_kind(app, shell, DialogKind::AgentRequest, move |this, _, cx| {
                this.answer_agent_request(&prompt, false, cx);
            })
        };
        let muted = cx.theme().muted_foreground;
        let quote_bg = cx.theme().muted;
        let radius = cx.theme().radius;
        let mut body = div().id("agent-request").flex().flex_col().gap_3();
        let reason = clip(&prompt.reason, 600);
        if !reason.is_empty() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().text_color(muted).child(tr_with(
                        keys::Q_AGENT_REQUEST_REASON,
                        &[("agent", &agent_name(&prompt))],
                    )))
                    .child(
                        div()
                            .id("agent-request-reason")
                            .px_3()
                            .py_2()
                            .rounded(radius)
                            .bg(quote_bg)
                            .text_sm()
                            .child(format!("\"{reason}\"")),
                    ),
            );
        }
        match &prompt.ask {
            Ask::Chat {
                chat_id, secret, ..
            } if *secret || is_secret_chat_id(*chat_id) => {
                body = body.child(warning(
                    "agent-request-secret",
                    tr(keys::Q_AGENT_REQUEST_SECRET),
                    cx,
                ));
            }
            Ask::AllChats { .. } => {
                body = body.child(warning(
                    "agent-request-all",
                    tr(keys::Q_AGENT_REQUEST_ALL_CHATS),
                    cx,
                ));
            }
            Ask::Contacts => {
                body = body.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(tr(keys::Q_AGENT_REQUEST_CONTACTS_HINT)),
                );
            }
            Ask::Write { preview, kind, .. } => {
                // A raw request shows whole: what it does may sit in any field.
                let raw = kind == "td_call";
                let preview = clip(preview, if raw { 6000 } else { 600 });
                if !preview.is_empty() {
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(tr(super::agent_labels::confirm_preview_key(kind))),
                            )
                            .child({
                                let preview_box = div()
                                    .id("agent-request-preview")
                                    .debug_selector(|| "agent-request-preview".to_string())
                                    .px_3()
                                    .py_2()
                                    .rounded(radius)
                                    .bg(quote_bg)
                                    .text_sm()
                                    .when(!raw, |this| this.line_clamp(4))
                                    .when(raw, |this| this.max_h(px(240.)).overflow_y_scroll())
                                    .child(if raw {
                                        preview
                                    } else {
                                        format!("\"{preview}\"")
                                    });
                                if raw {
                                    preview_box.with_scrollbar().into_any_element()
                                } else {
                                    preview_box.into_any_element()
                                }
                            }),
                    );
                }
            }
            Ask::Raw { risk, preview, .. } => {
                let (id, text) = match risk {
                    Risk::Account => (
                        "agent-request-raw-account",
                        tr(keys::Q_AGENT_REQUEST_RAW_ACCOUNT),
                    ),
                    Risk::Money => (
                        "agent-request-raw-money",
                        tr(keys::Q_AGENT_REQUEST_RAW_MONEY),
                    ),
                };
                body = body.child(warning(id, text, cx)).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(tr(keys::Q_AGENT_REQUEST_RAW_PREVIEW)),
                        )
                        .child(
                            div()
                                .id("agent-request-raw")
                                .debug_selector(|| "agent-request-raw".to_string())
                                .px_3()
                                .py_2()
                                .rounded(radius)
                                .bg(quote_bg)
                                .text_xs()
                                .font_family(super::message_text::MONO_FONT)
                                .max_h(px(240.))
                                .overflow_y_scroll()
                                .with_scrollbar()
                                .child(clip(preview, 6000)),
                        ),
                );
            }
            Ask::Chat { .. } => {}
        }
        let later = match prompt.ask {
            Ask::Write { .. } => keys::Q_AGENT_REQUEST_WRITE_LATER,
            Ask::Raw { .. } => keys::Q_AGENT_REQUEST_RAW_LATER,
            _ => keys::Q_AGENT_REQUEST_LATER,
        };
        body = body.child(div().text_xs().text_color(muted).child(tr(later)));
        let title = request_title(&prompt);
        let footer = app.update(cx, |_, cx| {
            let answer = |allow: bool, prompt: Prompt, shell: Entity<QuillShell>| {
                cx.listener(move |this, _, window, cx| {
                    this.answer_agent_request(&prompt, allow, cx);
                    // The next request, if any, gets a dialog of its own.
                    if let Some(id) = shell
                        .read(cx)
                        .open_dialog
                        .take_kind(DialogKind::AgentRequest)
                    {
                        window.close_dialog_by_id(id, cx);
                    }
                })
            };
            footer_row()
                .child(
                    Button::new("agent-request-deny")
                        .label(tr(keys::Q_AGENT_REQUEST_DENY))
                        .ghost()
                        .on_click(answer(false, prompt.clone(), shell.clone())),
                )
                .child(
                    Button::new("agent-request-allow")
                        .label(tr(keys::Q_AGENT_REQUEST_ALLOW))
                        .primary()
                        .on_click(answer(true, prompt.clone(), shell.clone())),
                )
        });
        dialog_with(dialog, title, body.into_any_element(), footer).on_close(on_close)
    }

    pub(super) fn build_agent_consent_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let scope = app
            .read(cx)
            .agent_ui
            .consent()
            .map_or(Scope::Read, |AllChatsConsent { scope, .. }| *scope);
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::AgentConsent, |this, _, cx| {
                this.cancel_all_chats(cx);
            });
        let muted = cx.theme().muted_foreground;
        let what = if scope == Scope::ReadWrite {
            keys::Q_AGENT_CONSENT_READ_WRITE
        } else {
            keys::Q_AGENT_CONSENT_READ
        };
        let body = div()
            .id("agent-consent")
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_sm().child(tr(what)))
            .child(warning(
                "agent-consent-terms",
                tr(keys::Q_AGENT_CONSENT_TERMS),
                cx,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr(keys::Q_AGENT_CONSENT_OFF)),
            )
            .into_any_element();
        let footer = app.update(cx, |_, cx| {
            footer_row()
                .child(
                    Button::new("agent-consent-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.cancel_all_chats(cx);
                            this.close_kit_dialog_if_done(DialogKind::AgentConsent, window, cx);
                        })),
                )
                .child(
                    Button::new("agent-consent-allow")
                        .label(tr(keys::Q_AGENT_CONSENT_ALLOW))
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm_all_chats(cx);
                            this.close_kit_dialog_if_done(DialogKind::AgentConsent, window, cx);
                        })),
                )
        });
        dialog_with(
            dialog,
            tr(keys::Q_AGENT_CONSENT_TITLE).to_string(),
            body,
            footer,
        )
        .on_close(on_close)
    }

    pub(super) fn build_agent_reset_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::AgentResetToken, |this, _, cx| {
                this.agent_ui.close_reset();
                cx.notify();
            });
        let body = div()
            .id("agent-reset-dialog")
            .text_sm()
            .child(tr(keys::Q_AGENT_PAGE_RESET_BODY))
            .into_any_element();
        let footer = app.update(cx, |_, cx| {
            footer_row()
                .child(
                    Button::new("agent-reset-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.agent_ui.close_reset();
                            this.close_kit_dialog_if_done(DialogKind::AgentResetToken, window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("agent-reset-confirm")
                        .label(tr(keys::Q_AGENT_PAGE_RESET))
                        .danger()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm_agent_token_reset(cx);
                            this.close_kit_dialog_if_done(DialogKind::AgentResetToken, window, cx);
                        })),
                )
        });
        dialog_with(
            dialog,
            tr(keys::Q_AGENT_PAGE_RESET_TITLE).to_string(),
            body,
            footer,
        )
        .on_close(on_close)
    }
}

crate::ui::shell::register_dialogs! {
    /// An agent asks for a chat, all chats or the contacts.
    AgentRequest => DialogSpec::new(
        1055,
        |app| app.agent_request_open(),
        QuillApp::build_agent_request_dialog,
    ),

    /// Settings: the user is about to give agents all chats.
    AgentConsent => DialogSpec::new(
        1056,
        |app| app.agent_consent_open(),
        QuillApp::build_agent_consent_dialog,
    )
    .close(|app, _, cx| app.cancel_all_chats(cx)),

    /// Settings: "Reset token" asks first.
    AgentResetToken => DialogSpec::new(
        1057,
        |app| app.agent_reset_open(),
        QuillApp::build_agent_reset_dialog,
    )
    .close(|app, _, cx| {
        app.agent_ui.close_reset();
        cx.notify();
    }),
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "agent_dialogs_tests.rs"]
mod tests;
