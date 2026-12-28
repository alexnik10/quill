//! Methods moved out of `folder_share.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::dialogs::InviteStage;
use quill::lang::{keys, tr, tr_with, trn};

impl QuillApp {
    pub(in crate::ui) fn build_folder_invite_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::FolderInvite, |this, _, cx| {
                this.close_folder_invite(cx);
            });
        app.update(cx, |this, cx| {
            let Some(state) = this.folders.invite.as_ref() else {
                return dialog
                    .overlay(true)
                    .title(crate::ui::shell::dialog_title(tr(
                        keys::FILTERS_BY_LINK_TITLE,
                    )))
                    .on_close(on_close.clone());
            };
            let muted = cx.theme().muted_foreground;
            // The stage says it all: a failed check is the line with Close,
            // a failed add is the line over the folder it tried to add.
            let info = state.info().cloned();
            let error = match &state.stage {
                InviteStage::Failed(line) => Some(line.clone()),
                InviteStage::Ready { error, .. } => error.clone(),
                InviteStage::Checking(_) | InviteStage::Adding { .. } => None,
            };
            let close_btn = |label: &'static str, cx: &mut Context<QuillApp>| {
                Button::new("folder-invite-close")
                    .label(label)
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_folder_invite(cx);
                        this.close_kit_dialog_if_done(DialogKind::FolderInvite, window, cx);
                    }))
            };
            let mut body = div().flex().flex_col().gap_3();
            let Some(info) = info else {
                if let Some(error) = error.clone() {
                    body = body.child(
                        div()
                            .id("folder-invite-error")
                            .text_sm()
                            .text_color(danger_dark())
                            .child(tr_with(
                                keys::Q_LEFTOVERS_FOLDER_LINK_INVALID,
                                &[("error", &error.to_string())],
                            )),
                    );
                } else {
                    body = body.child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(tr(keys::Q_CHATLIST_CHECKING_LINK)),
                    );
                }
                let footer = div()
                    .flex()
                    .justify_end()
                    .child(close_btn(tr(keys::CLOSE), cx))
                    .into_any_element();
                return finish_dialog(
                    dialog,
                    tr(keys::FILTERS_BY_LINK_TITLE).into(),
                    body.into_any_element(),
                    Some(footer),
                    on_close,
                );
            };
            let folder_name = info.folder.name.clone();
            let exists = info.folder.id != 0;
            let nothing_new = info.missing_chat_ids.is_empty();
            let title = if exists && nothing_new {
                tr(keys::FILTERS_BY_LINK_ALREADY).to_string()
            } else if exists {
                tr(keys::FILTERS_BY_LINK_MORE).to_string()
            } else {
                tr(keys::FILTERS_BY_LINK_TITLE).to_string()
            };
            let intro = if exists && nothing_new {
                tr_with(
                    keys::FILTERS_BY_LINK_ALREADY_ABOUT,
                    &[("folder", &folder_name.to_string())],
                )
            } else if exists {
                tr_with(
                    keys::FILTERS_BY_LINK_MORE_SURE,
                    &[("folder", &folder_name.to_string())],
                )
            } else {
                tr_with(
                    keys::FILTERS_BY_LINK_SURE,
                    &[("folder", &folder_name.to_string())],
                )
            };
            if let Some(error) = error.clone() {
                body = body.child(
                    div()
                        .id("folder-invite-error")
                        .text_sm()
                        .text_color(danger_dark())
                        .child(tr_with(
                            keys::Q_CHATLIST_COULDN_T_ADD_THE_FOLDER,
                            &[("error", &error.to_string())],
                        )),
                );
            }
            body = body.child(div().text_sm().child(intro));
            let missing = info.missing_chat_ids.clone();
            if !nothing_new {
                let all_selected = missing.iter().all(|id| state.selected.contains(id));
                let select_ids = missing.clone();
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(muted)
                                .child(trn(keys::FILTERS_BY_LINK_JOIN, missing.len())),
                        )
                        .child(
                            Button::new("folder-invite-select-all")
                                .label(if all_selected {
                                    tr(keys::FILTERS_BY_LINK_DESELECT)
                                } else {
                                    tr(keys::FILTERS_BY_LINK_SELECT)
                                })
                                .ghost()
                                .small()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(dialog) = this.folders.invite.as_mut() {
                                        if select_ids.iter().all(|id| dialog.selected.contains(id))
                                        {
                                            dialog.selected.clear();
                                        } else {
                                            dialog.selected = select_ids.iter().copied().collect();
                                        }
                                    }
                                    cx.notify();
                                })),
                        ),
                );
                let mut list = div()
                    .id("folder-invite-chats")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .with_scrollbar();
                for chat_id in missing.iter().copied() {
                    let checked = state.selected.contains(&chat_id);
                    list = list.child(
                        Checkbox::new(("folder-invite-chat", chat_id as u64))
                            .checked(checked)
                            .label(chat_title(this.session(), chat_id))
                            .on_click(cx.listener(move |this, &on, _, cx| {
                                if let Some(dialog) = this.folders.invite.as_mut() {
                                    if on {
                                        dialog.selected.insert(chat_id);
                                    } else {
                                        dialog.selected.remove(&chat_id);
                                    }
                                }
                                cx.notify();
                            })),
                    );
                }
                body = body.child(list).child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::FILTERS_BY_LINK_ABOUT)),
                );
            }
            if !info.added_chat_ids.is_empty() {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(trn(keys::FILTERS_BY_LINK_IN, info.added_chat_ids.len())),
                );
            }
            let selected = state.selected.len();
            let adding = matches!(state.stage, InviteStage::Adding { .. });
            let action_label = if exists {
                trn(keys::FILTERS_BY_LINK_AND_JOIN_BUTTON, selected)
            } else {
                tr_with(
                    keys::FILTERS_BY_LINK_ADD_BUTTON,
                    &[("folder", &folder_name.to_string())],
                )
            };
            let can_confirm = !(exists && (nothing_new || selected == 0));
            let footer = div()
                .flex()
                .justify_end()
                .gap_2()
                .child(close_btn(
                    if exists && nothing_new {
                        tr(keys::CLOSE)
                    } else {
                        tr(keys::CANCEL)
                    },
                    cx,
                ))
                .when(can_confirm, |footer| {
                    footer.child(
                        Button::new("folder-invite-add")
                            .label(action_label)
                            .loading(adding)
                            .disabled(adding)
                            .on_click(cx.listener(|this, _, _, cx| this.confirm_folder_invite(cx))),
                    )
                })
                .into_any_element();
            finish_dialog(
                dialog,
                title,
                body.into_any_element(),
                Some(footer),
                on_close,
            )
        })
    }
}
