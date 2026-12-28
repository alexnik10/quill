//! Stop Poll and Close Secret Chat confirmations as boxes
//! over the window, the way tdesktop asks (`Ui::MakeConfirmBox`). They used to be red banners squeezed in above
//! the composer. Enter confirms and Escape cancels, as in tdesktop.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::shell::{DialogKind, QuillShell};
use gpui_base::Disableable;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr};

/// tdesktop `boxWidth`.
const BOX_WIDTH: f32 = 380.;

pub(super) type Step = fn(&mut QuillApp, &mut Context<QuillApp>);

/// What a confirm box asks: its title, the line under it and the button.
pub(super) struct Ask {
    pub(super) title: SharedString,
    pub(super) text: SharedString,
    pub(super) confirm: SharedString,
}

/// Shared body copy for confirmation dialogs: exposed as `Role::Label` with
/// `aria_value` (AccessKit computes `Role::Label`'s accessible name from
/// `value`, not `label`, on Windows/macOS/Linux) so screen readers announce and
/// let users review the question text.
fn confirm_box_body(text: SharedString) -> Div {
    div().flex().flex_col().gap_3().child(
        div()
            .id("confirm-box-message")
            .when(!text.is_empty(), |this| {
                this.role(Role::Label).aria_value(text.clone())
            })
            .text_sm()
            .child(text),
    )
}

/// The shared shape: title, text, Cancel and a red confirm button; Enter
/// confirms, Escape and ✕ cancel. The open flag clears in `confirm` or
/// `cancel`, and the shell closes the box from it.
pub(super) fn confirm_box(
    app: &Entity<QuillApp>,
    shell: &Entity<QuillShell>,
    dialog: Dialog,
    kind: DialogKind,
    ask: Ask,
    steps: (Step, Step),
    cx: &mut App,
) -> Dialog {
    confirm_box_sending(app, shell, dialog, kind, ask, steps, false, cx)
}

/// [`confirm_box`] with the confirmed request out: the red button shows
/// its spinner and waits for the answer; Cancel stays live.
#[allow(clippy::too_many_arguments)]
pub(super) fn confirm_box_sending(
    app: &Entity<QuillApp>,
    shell: &Entity<QuillShell>,
    dialog: Dialog,
    kind: DialogKind,
    ask: Ask,
    (cancel, confirm): (Step, Step),
    sending: bool,
    cx: &mut App,
) -> Dialog {
    let dismiss = tr(keys::CANCEL).into();
    confirm_box_labelled(
        app,
        shell,
        dialog,
        kind,
        ask,
        (cancel, confirm),
        sending,
        dismiss,
        cx,
    )
}

/// [`confirm_box_sending`] with its own word for the button that dismisses
/// (a question about cancelling cannot say "Cancel" there).
#[allow(clippy::too_many_arguments)]
fn confirm_box_labelled(
    app: &Entity<QuillApp>,
    shell: &Entity<QuillShell>,
    dialog: Dialog,
    kind: DialogKind,
    ask: Ask,
    (cancel, confirm): (Step, Step),
    sending: bool,
    dismiss: SharedString,
    cx: &mut App,
) -> Dialog {
    let on_close = QuillShell::on_close_kind(app, shell, kind, move |this, _, cx| cancel(this, cx));
    let footer = app.update(cx, |_, cx| {
        div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("confirm-box-cancel")
                    .label(dismiss)
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| cancel(this, cx))),
            )
            .child(
                Button::new("confirm-box-ok")
                    .label(ask.confirm)
                    .danger()
                    .loading(sending)
                    .disabled(sending)
                    .on_click(cx.listener(move |this, _, _, cx| confirm(this, cx))),
            )
    });
    let ok_app = app.clone();
    let text = ask.text;
    dialog
        .overlay(true)
        .w(px(BOX_WIDTH))
        .title(crate::ui::shell::dialog_title(ask.title))
        // Enter confirms; returning false leaves the closing to the shell,
        // so `on_close` (which cancels) never runs after a confirm.
        .on_ok(move |_, _, cx| {
            ok_app.update(cx, confirm);
            false
        })
        .content(move |content, _, _| content.child(confirm_box_body(text.clone())))
        .footer(footer)
        .on_close(on_close)
}

impl QuillApp {
    /// TGX `StopPollWarn` / `StopQuizWarn`: nobody can vote afterwards.
    fn build_stop_poll_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let is_quiz = app
            .read(cx)
            .chat_ui
            .pending_stop_poll
            .is_some_and(|(_, _, is_quiz)| is_quiz);
        let ask = if is_quiz {
            Ask {
                title: tr(keys::Q_MEDIA_STOP_THIS_QUIZ).into(),
                text: tr(keys::Q_MEDIA_IF_YOU_STOP_THIS_QUIZ).into(),
                confirm: tr(keys::Q_MEDIA_STOP_QUIZ).into(),
            }
        } else {
            Ask {
                title: tr(keys::Q_MEDIA_STOP_THIS_POLL).into(),
                text: tr(keys::POLLS_STOP_WARNING).into(),
                confirm: tr(keys::POLLS_STOP).into(),
            }
        };
        confirm_box(
            app,
            shell,
            dialog,
            DialogKind::StopPollConfirm,
            ask,
            (Self::cancel_stop_poll, Self::confirm_stop_poll),
            cx,
        )
    }

    /// tdesktop `cancelUploadLayer` (`lng_selected_cancel_sure_this`).
    fn build_cancel_upload_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let ask = Ask {
            title: tr(keys::Q_CHAT_CANCEL_UPLOAD).into(),
            text: tr(keys::SELECTED_CANCEL_SURE_THIS).into(),
            confirm: tr(keys::BOX_YES).into(),
        };
        confirm_box_labelled(
            app,
            shell,
            dialog,
            DialogKind::CancelUpload,
            ask,
            (Self::keep_uploading, Self::confirm_cancel_upload),
            false,
            tr(keys::BOX_NO).into(),
            cx,
        )
    }

    /// TGX `DeleteSecretChat{Pending,Closed,}Confirm`, keyed on the secret
    /// chat's state.
    fn build_close_secret_chat_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let (title, text, confirm) = app.read(cx).secret_close_copy();
        let ask = Ask {
            title: title.into(),
            text: text.into(),
            confirm: confirm.into(),
        };
        confirm_box(
            app,
            shell,
            dialog,
            DialogKind::CloseSecretChat,
            ask,
            (
                Self::cancel_close_secret_chat,
                Self::confirm_close_secret_chat,
            ),
            cx,
        )
    }

    /// Destructive or paid global-search confirmation (tdesktop
    /// `lng_recent_clear_sure` / `lng_recent_hide_sure` / Stars post search)
    /// hosted as a modal kit `Dialog` so focus is trapped and restored cleanly.
    fn build_search_confirm_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        use quill::lang::tr_with;
        use quill::state::SearchConfirm;

        let confirm = {
            let app = app.read(cx);
            app.session()
                .and_then(|s| s.search.search.confirm.clone())
                .or_else(|| app.search_ui.last_confirm.clone())
        };
        let is_paid = matches!(confirm, Some(SearchConfirm::PaidPostSearch { .. }));
        let (title, text, action): (SharedString, SharedString, SharedString) = match confirm {
            Some(SearchConfirm::PaidPostSearch {
                price: paid_price, ..
            }) => (
                tr(keys::Q_CHAT_SEARCH_PUBLIC_POSTS_WITH_STARS).into(),
                tr_with(
                    keys::Q_CHAT_SEARCH_PUBLIC_POSTS_FOR_THE,
                    &[("paid_price", &paid_price.to_string())],
                )
                .into(),
                tr_with(
                    keys::Q_CHAT_SEARCH_FOR,
                    &[("paid_price", &paid_price.to_string())],
                )
                .into(),
            ),
            Some(SearchConfirm::ClearRecents) => (
                tr(keys::Q_CHAT_RECENT).into(),
                tr(keys::RECENT_CLEAR_SURE).into(),
                tr(keys::Q_CHAT_CLEAR_ALL).into(),
            ),
            Some(SearchConfirm::DisableTopChats) => (
                tr(keys::Q_CHAT_FREQUENT_CONTACTS).into(),
                tr(keys::Q_CHAT_CLEAR_AND_DISABLE_THE_FREQUENT).into(),
                tr(keys::Q_CHAT_HIDE).into(),
            ),
            None => (
                tr(keys::Q_CHAT_RECENT).into(),
                SharedString::default(),
                tr(keys::Q_CHAT_CLEAR_ALL).into(),
            ),
        };
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::SearchConfirm, |this, _, cx| {
                this.dismiss_search_confirm(cx);
            });
        let finish_confirm =
            |this: &mut QuillApp, window: &mut Window, cx: &mut Context<QuillApp>| {
                this.accept_search_confirm(cx);
                this.close_kit_dialog_if_done(DialogKind::SearchConfirm, window, cx);
                if this.search_is_open() {
                    // Accepting ClearRecents, DisableTopChats, or PaidPostSearch
                    // unmounts the triggering section/button, so return focus
                    // cleanly to the search input instead of dropping it.
                    this.chat_list.keys.clear_search();
                    this.search_ui
                        .input
                        .update(cx, |input, cx| input.focus(window, cx));
                    this.notify_sidebar(cx);
                }
            };
        let footer = app.update(cx, |_, cx| {
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("confirm-box-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dismiss_search_confirm(cx);
                            this.close_kit_dialog_if_done(DialogKind::SearchConfirm, window, cx);
                        })),
                )
                .child(
                    Button::new("confirm-box-ok")
                        .label(action)
                        .danger()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            finish_confirm(this, window, cx);
                        })),
                )
        });
        let ok_app = app.clone();
        dialog
            .overlay(true)
            .close_button(false)
            .w(px(BOX_WIDTH))
            .title(crate::ui::shell::dialog_title(title))
            // Paid post searches require explicit activation of the pay button
            // rather than an unfocused dialog-level Enter.
            .on_ok(move |_, window, cx| {
                if !is_paid {
                    ok_app.update(cx, |this, cx| finish_confirm(this, window, cx));
                }
                false
            })
            .content(move |content, _, _| content.child(confirm_box_body(text.clone())))
            .footer(footer)
            .on_close(on_close)
    }
}

crate::ui::shell::register_dialogs! {
    StopPollConfirm => DialogSpec::new(
        2944,
        |app| app.chat_ui.pending_stop_poll.is_some(),
        QuillApp::build_stop_poll_dialog,
    )
    .per_window()
    .close(|app, _, cx| app.cancel_stop_poll(cx)),
    CancelUpload => DialogSpec::new(
        2952,
        |app| app.cancel_upload_asked(),
        QuillApp::build_cancel_upload_dialog,
    )
    .per_window()
    .close(|app, _, cx| app.keep_uploading(cx)),
    CloseSecretChat => DialogSpec::new(
        2945,
        |app| app.chat_list.pending_close_secret_chat.is_some(),
        QuillApp::build_close_secret_chat_dialog,
    )
    .close(|app, _, cx| app.cancel_close_secret_chat(cx)),
    SearchConfirm => DialogSpec::new(
        2954,
        |app| app.session().is_some_and(|s| s.search.search.confirm.is_some()),
        QuillApp::build_search_confirm_dialog,
    )
    .close(|app, _, cx| app.dismiss_search_confirm(cx)),
}
