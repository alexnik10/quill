//! "Cancel editing?" (tdesktop `ComposeControls::maybeCancelEditMessage`,
//! `lng_cancel_edit_post_sure`): Escape in an edit whose text changed asks
//! first; the header's X and an unchanged edit cancel at once.

use super::*;
use crate::ui::shell::{DialogKind, QuillShell};
use gpui_kit::component::dialog::Dialog;
use quill::composer::edit_text_changed;

impl QuillApp {
    /// Whether the field differs from the message being edited.
    fn edit_text_is_changed(&self, cx: &App) -> bool {
        let Some(edit) = self.chat_ui.pending_edit() else {
            return false;
        };
        let Some(original) = self
            .session()
            .and_then(|session| session.edit_target_text(edit))
        else {
            return false;
        };
        edit_text_changed(&original, self.composer_formatted(cx))
    }

    /// Escape in the composer while editing: cancel, or confirm first when
    /// the text changed.
    pub(in crate::ui) fn request_cancel_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Sent already: the answer decides, so there is nothing to cancel.
        if self.chat_ui.edit_sending().is_some() || self.chat_ui.save_waits_for().is_some() {
            return;
        }
        if self.edit_text_is_changed(cx) {
            self.chat_ui.set_cancel_edit_confirm(true);
            cx.notify();
        } else {
            self.clear_edit(window, cx);
        }
    }

    fn close_cancel_edit_confirm(&mut self, cx: &mut Context<Self>) {
        self.chat_ui.set_cancel_edit_confirm(false);
        cx.notify();
    }

    pub(in crate::ui) fn build_cancel_edit_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::CancelEditConfirm, |this, _, cx| {
                this.close_cancel_edit_confirm(cx);
            });
        app.update(cx, |_, cx| {
            let body = div()
                .text_sm()
                .child(tr(keys::CANCEL_EDIT_POST_SURE))
                .into_any_element();
            let footer = div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("cancel-edit-no")
                        .label(tr(keys::CANCEL_EDIT_POST_NO))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_cancel_edit_confirm(cx);
                            this.close_kit_dialog_if_done(
                                DialogKind::CancelEditConfirm,
                                window,
                                cx,
                            );
                        })),
                )
                .child(
                    Button::new("cancel-edit-yes")
                        .label(tr(keys::CANCEL_EDIT_POST_YES))
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| {
                            // No edit, nothing to discard: the box only closes.
                            let editing = this.chat_ui.is_editing();
                            this.close_cancel_edit_confirm(cx);
                            if editing {
                                this.clear_edit(window, cx);
                            }
                            this.close_kit_dialog_if_done(
                                DialogKind::CancelEditConfirm,
                                window,
                                cx,
                            );
                        })),
                );
            dialog
                .overlay(true)
                .content(crate::ui::shell::one_shot_dialog_content(body))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

crate::ui::shell::register_dialogs! {
    /// tdesktop's "Cancel editing?" box.
    CancelEditConfirm => DialogSpec::new(
        7625,
        |app| app.chat_ui.cancel_edit_confirm_open(),
        QuillApp::build_cancel_edit_dialog,
    )
    .per_window()
    .close(|app, _, cx| app.close_cancel_edit_confirm(cx)),
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "bars_tests.rs"]
mod bars_tests;
