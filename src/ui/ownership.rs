//! Transfer ownership and "owner leaves" dialogs. Mirrors tdesktop's
//! `boxes/select_future_owner_box.cpp` (leaving as owner: who inherits,
//! appoint someone else) and `boxes/peers/channel_ownership_transfer.cpp`
//! (security check, then the 2-step verification password). The password is
//! typed into a masked field and sent only to TDLib; it is cleared from the
//! field as soon as it is sent and never stored or logged.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::dialogs::{OwnershipDialog, OwnershipStage};
use super::shell::{DialogKind, QuillShell};
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::{Input, InputContentType};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::moderation::{GroupFlavor, OwnerCandidate, owner_choices};
use quill::state::{MemberListFilter, OwnerLookup, SupergroupMembersFetch, transfer_block_reason};
use quill::telegram::envelope::{CanTransferOwnershipResult, MessageSender, ParsedChatMember};
use std::cell::Cell;
use std::rc::Rc;

/// Where the member lists the Pick step draws from stand, read from the
/// session each frame (nothing stores it).
enum PoolView {
    Ready,
    Loading,
    Failed(String),
}

impl QuillApp {
    /// Chats the transfer applies to: basic groups, supergroups and
    /// channels the viewer owns.
    fn can_offer_ownership(&self, chat_id: ChatId) -> bool {
        self.group_flavor(chat_id).is_some()
            && self.session().is_some_and(|s| s.chat_is_owner(chat_id))
    }

    /// Group info "Transfer ownership": pick the new owner, then confirm
    /// with the password.
    pub(super) fn open_transfer_ownership(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_offer_ownership(chat_id) {
            return;
        }
        self.open_ownership_dialog(
            chat_id,
            OwnershipStage::Pick { leave_after: false },
            window,
            cx,
        );
    }

    /// "Leave group" as the owner: tdesktop shows who inherits first.
    /// Returns false when the viewer is not an owner, so the plain leave
    /// confirmation applies.
    pub(super) fn open_owner_leave(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_offer_ownership(chat_id) {
            return false;
        }
        self.open_ownership_dialog(chat_id, OwnershipStage::Leave, window, cx);
        true
    }

    fn open_ownership_dialog(
        &mut self,
        chat_id: ChatId,
        stage: OwnershipStage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.admin.ownership_dialog = Some(OwnershipDialog::new(window, cx, chat_id, stage));
        self.open_box(DialogKind::Ownership);
        if let Some(live) = self.live.as_mut() {
            // A request that cannot be sent leaves its stage `Failed`: the
            // box draws it with Retry.
            live.driver.open_ownership(chat_id);
        }
        cx.notify();
    }

    pub(super) fn close_ownership_dialog(&mut self, cx: &mut Context<Self>) {
        self.admin.ownership_dialog = None;
        cx.notify();
    }

    /// Where the member lists the new owner is picked from stand: loading
    /// while one is out and none has people yet, the first failure when
    /// there is nobody to show.
    fn ownership_pool_state(&self, chat_id: ChatId) -> PoolView {
        let Some(session) = self.session() else {
            return PoolView::Ready;
        };
        let groups = &session.groups;
        let lists = [
            groups.member_fetch((chat_id.0, MemberListFilter::Administrators)),
            groups.member_fetch((chat_id.0, MemberListFilter::Recent)),
            groups.basic_group_members.get(&chat_id.0),
        ];
        let has_people = lists.iter().any(|list| {
            matches!(list, Some(SupergroupMembersFetch::Loaded { members, .. }) if !members.is_empty())
        });
        if has_people {
            return PoolView::Ready;
        }
        if lists.iter().any(|list| {
            matches!(
                list,
                Some(SupergroupMembersFetch::Loading { .. } | SupergroupMembersFetch::Stale { .. })
            )
        }) {
            return PoolView::Loading;
        }
        lists
            .iter()
            .find_map(|list| match list {
                Some(SupergroupMembersFetch::Failed(error)) => {
                    Some(PoolView::Failed(error.clone()))
                }
                _ => None,
            })
            .unwrap_or(PoolView::Ready)
    }

    /// The people the new owner may be: admins, then members.
    fn ownership_candidates(&self, chat_id: ChatId) -> Vec<(i64, bool)> {
        let Some(session) = self.session() else {
            return Vec::new();
        };
        let mut pool: Vec<ParsedChatMember> = Vec::new();
        for filter in [MemberListFilter::Administrators, MemberListFilter::Recent] {
            if let Some(SupergroupMembersFetch::Loaded { members, .. }) =
                session.groups.member_fetch((chat_id.0, filter))
            {
                pool.extend(members.iter().cloned());
            }
        }
        if let Some(SupergroupMembersFetch::Loaded { members, .. }) =
            session.groups.basic_group_members.get(&chat_id.0)
        {
            pool.extend(members.iter().cloned());
        }
        let candidates: Vec<OwnerCandidate> = pool
            .iter()
            .filter_map(|member| match member.member_id {
                MessageSender::User { user_id } => Some(OwnerCandidate {
                    user_id,
                    status: member.status(),
                    is_bot: session.is_bot_user(user_id),
                }),
                MessageSender::Chat { .. } => None,
            })
            .collect();
        owner_choices(&candidates, session.my_user_id)
    }

    fn set_ownership_stage(&mut self, stage: OwnershipStage, cx: &mut Context<Self>) {
        if let Some(dialog) = self.admin.ownership_dialog.as_mut() {
            dialog.stage = stage;
        }
        if let Some(live) = self.live.as_mut() {
            live.driver
                .session
                .groups
                .ownership
                .transfer
                .forget_settled();
        }
        cx.notify();
    }

    /// "Change owner": send the password with the transfer. The field is
    /// emptied the moment the request is handed to TDLib.
    fn submit_ownership_transfer(
        &mut self,
        user_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((chat_id, input, leave_after)) = self.admin.ownership_dialog.as_ref().map(|d| {
            (
                d.chat_id,
                d.password_input.clone(),
                matches!(
                    d.stage,
                    OwnershipStage::Confirm {
                        leave_after: true,
                        ..
                    }
                ),
            )
        }) else {
            return;
        };
        let password = input.read(cx).value().to_string();
        let missing_password = password.is_empty();
        let sent = self.live.as_mut().map(|live| {
            live.driver
                .transfer_chat_ownership(chat_id, user_id, &password, leave_after)
        });
        drop(password);
        // The field is emptied only when the password went to TDLib: a
        // refused call keeps what was typed.
        if matches!(sent, Some(Ok(Some(_)))) {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.set_note(match sent {
            Some(Ok(Some(_))) => StatusNote::silent(tr(keys::Q_OPS_TRANSFERRING_OWNERSHIP)),
            Some(_) if missing_password => {
                StatusNote::error(tr(keys::Q_OPS_PLEASE_ENTER_YOUR_TWO_STEP))
            }
            Some(_) => StatusNote::error(tr(keys::Q_OPS_OWNERSHIP_CANT_BE_TRANSFERRED_RIGHT)),
            None => StatusNote::info(tr(keys::Q_OPS_TRANSFERRING_OWNERSHIP_NEEDS_A_LIVE)),
        });
        cx.notify();
    }

    /// Leave after appointing someone, or the plain "Leave" of the owner
    /// box (the future owner takes over per TDLib's own rule).
    fn leave_after_ownership(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_channel(chat_id, cx);
        self.close_ownership_dialog(cx);
        self.close_kit_dialog_if_done(DialogKind::Ownership, window, cx);
    }

    /// Drained from the poll loop: a finished transfer closes the dialog
    /// and, for "appoint and leave", leaves the chat.
    pub(super) fn finish_ownership_transfer_ui(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(done) = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.groups.ownership.transfer.take_done())
        else {
            return false;
        };
        // The dialog answers only for its own chat: another chat's box,
        // opened after this transfer was sent, is left as it is.
        let for_this_dialog = self
            .admin
            .ownership_dialog
            .as_ref()
            .is_some_and(|d| d.chat_id.0 == done.chat_id);
        let leave_after = done.leave_after;
        let name = self.contact_display_name(done.user_id);
        let is_channel = self.group_flavor(ChatId(done.chat_id)) == Some(GroupFlavor::Channel);
        self.set_note(StatusNote::silent(tr_with(
            if is_channel {
                keys::Q_OPS_IS_NOW_THE_OWNER_OF_CHANNEL
            } else {
                keys::Q_OPS_IS_NOW_THE_OWNER_OF_GROUP
            },
            &[("name", &name.to_string())],
        )));
        if for_this_dialog {
            self.admin.ownership_dialog = None;
        }
        if leave_after {
            self.leave_channel(ChatId(done.chat_id), cx);
        }
        cx.notify();
        true
    }

    pub(super) fn build_ownership_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::Ownership, |this, _, cx| {
                this.close_ownership_dialog(cx);
            });
        app.update(cx, |this, cx| {
            let dialog = dialog.overlay(true);
            let Some((chat_id, stage, password_input)) = this
                .admin
                .ownership_dialog
                .as_ref()
                .map(|d| (d.chat_id, d.stage, d.password_input.clone()))
            else {
                return dialog
                    .title(crate::ui::shell::dialog_title(tr(
                        keys::Q_OPS_TRANSFER_OWNERSHIP,
                    )))
                    .on_close(on_close);
            };
            let flavor = this
                .group_flavor(chat_id)
                .unwrap_or(GroupFlavor::Supergroup);
            let (is_channel, legacy) = match flavor {
                GroupFlavor::Channel => (true, false),
                GroupFlavor::Supergroup => (false, false),
                GroupFlavor::BasicGroup => (false, true),
            };
            let chat_title = this
                .session()
                .and_then(|s| s.chats.get(&chat_id.0))
                .map(|c| c.title.clone())
                .unwrap_or_default();
            let ownership = this
                .session()
                .map(|s| s.groups.ownership.clone())
                .unwrap_or_default();
            let muted = cx.theme().muted_foreground;
            let mut body = div().flex().flex_col().gap_3();
            let mut footer = div().flex().justify_end().gap_2();
            let title: String;
            match stage {
                OwnershipStage::Leave => {
                    title = tr(if is_channel {
                        keys::Q_OPS_LEAVE_CHANNEL_TITLE
                    } else {
                        keys::Q_OPS_LEAVE_GROUP_TITLE
                    })
                    .to_string();
                    let line = match ownership.owner_after_leaving.get(&chat_id.0) {
                        Some(OwnerLookup::Loaded(user_id)) => {
                            let name = this.contact_display_name(*user_id);
                            let when = if legacy {
                                tr(keys::Q_OPS_OWNER_IMMEDIATELY)
                            } else {
                                tr(keys::Q_OPS_IN_1_WEEK)
                            };
                            tr_with(
                                keys::Q_OPS_OWNER_LEAVE_SUCCESSION,
                                &[("name", &name), ("chat_title", &chat_title), ("when", when)],
                            )
                        }
                        Some(OwnerLookup::Failed(message)) => message.clone(),
                        _ => tr(keys::Q_OPS_FINDING_OUT_WHO_BECOMES_THE).to_string(),
                    };
                    let lookup_failed = matches!(
                        ownership.owner_after_leaving.get(&chat_id.0),
                        Some(OwnerLookup::Failed(_))
                    );
                    body = body.child(div().text_sm().text_color(muted).child(line));
                    if lookup_failed {
                        body = body.child(
                            div().flex().child(
                                Button::new("own-lookup-retry")
                                    .label(tr(keys::Q_PEOPLE_RETRY))
                                    .ghost()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(live) = this.live.as_mut() {
                                            let _ =
                                                live.driver.fetch_chat_owner_after_leaving(chat_id);
                                        }
                                        cx.notify();
                                    })),
                            ),
                        );
                    }
                    footer = footer
                        .child(
                            Button::new("own-cancel")
                                .label(tr(keys::CANCEL))
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_ownership_dialog(cx);
                                    this.close_kit_dialog_if_done(
                                        DialogKind::Ownership,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new("own-appoint")
                                .label(tr(keys::Q_OPS_APPOINT_ANOTHER_OWNER))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.set_ownership_stage(
                                        OwnershipStage::Pick { leave_after: true },
                                        cx,
                                    );
                                    this.close_kit_dialog_if_done(
                                        DialogKind::Ownership,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new("own-leave")
                                .label(tr(if is_channel {
                                    keys::Q_OPS_LEAVE_CHANNEL
                                } else {
                                    keys::Q_OPS_LEAVE_GROUP
                                }))
                                .danger()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.leave_after_ownership(chat_id, window, cx);
                                })),
                        );
                }
                OwnershipStage::Pick { leave_after } => {
                    title = if leave_after {
                        tr(keys::Q_OPS_APPOINT_NEW_OWNER).to_string()
                    } else {
                        tr(if is_channel {
                            keys::Q_OPS_TRANSFER_OWNERSHIP_CHANNEL
                        } else {
                            keys::Q_OPS_TRANSFER_OWNERSHIP_GROUP
                        })
                        .to_string()
                    };
                    let choices = this.ownership_candidates(chat_id);
                    let mut list = div()
                        .id("own-candidates")
                        .flex()
                        .flex_col()
                        .gap_1()
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .with_scrollbar();
                    if choices.is_empty() {
                        list = match this.ownership_pool_state(chat_id) {
                            PoolView::Loading => list.child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(tr(keys::Q_OPS_CHECKING)),
                            ),
                            PoolView::Failed(error) => list.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_sm()
                                            .text_color(cx.theme().danger)
                                            .child(error),
                                    )
                                    .child(
                                        Button::new("own-candidates-retry")
                                            .label(tr(keys::Q_PEOPLE_RETRY))
                                            .ghost()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(live) = this.live.as_mut() {
                                                    live.driver
                                                        .request_ownership_candidates(chat_id);
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            ),
                            PoolView::Ready => list.child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(tr(keys::SELECT_NEXT_OWNER_BOX_EMPTY_LIST)),
                            ),
                        };
                    }
                    for (user_id, is_admin) in choices.into_iter().take(100) {
                        let name = this.contact_display_name(user_id);
                        list = list.child(
                            div()
                                .id(("own-candidate", user_id as u64))
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|style| style.bg(cx.theme().accent))
                                .child(div().flex_1().text_sm().child(name))
                                .child(div().text_xs().text_color(muted).child(tr(if is_admin {
                                    keys::Q_OPS_OWNER_CANDIDATE_ADMIN
                                } else {
                                    keys::Q_OPS_OWNER_CANDIDATE_MEMBER
                                })))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_ownership_stage(
                                        OwnershipStage::Confirm {
                                            user_id,
                                            leave_after,
                                        },
                                        cx,
                                    );
                                    this.close_kit_dialog_if_done(
                                        DialogKind::Ownership,
                                        window,
                                        cx,
                                    );
                                })),
                        );
                    }
                    body = body.child(list);
                    footer = footer.child(
                        Button::new("own-cancel")
                            .label(tr(keys::CANCEL))
                            .ghost()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_ownership_dialog(cx);
                                this.close_kit_dialog_if_done(DialogKind::Ownership, window, cx);
                            })),
                    );
                }
                OwnershipStage::Confirm {
                    user_id,
                    leave_after,
                } => {
                    title = tr(keys::Q_OPS_CHANGE_OWNER).to_string();
                    let name = this.contact_display_name(user_id);
                    let back = OwnershipStage::Pick { leave_after };
                    let blocked = ownership
                        .check
                        .data()
                        .copied()
                        .and_then(transfer_block_reason)
                        .or_else(|| ownership.check.error().map(str::to_string));
                    let check_failed = ownership.check.error().is_some();
                    let ready = ownership.check.data() == Some(&CanTransferOwnershipResult::Ok);
                    let in_flight = ownership.transfer.sending().is_some();
                    if let Some(reason) = blocked {
                        body = body
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(tr(keys::Q_OPS_SECURITY_CHECK)),
                            )
                            .child(div().text_sm().text_color(muted).child(tr_with(
                                if is_channel {
                                    keys::Q_OPS_OWNER_TRANSFER_REQUIREMENTS_CHANNEL
                                } else {
                                    keys::Q_OPS_OWNER_TRANSFER_REQUIREMENTS_GROUP
                                },
                                &[("name", &name)],
                            )))
                            .child(div().text_sm().text_color(cx.theme().danger).child(reason));
                        if check_failed {
                            body = body.child(
                                div().flex().child(
                                    Button::new("own-check-retry")
                                        .label(tr(keys::Q_PEOPLE_RETRY))
                                        .ghost()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(live) = this.live.as_mut() {
                                                let _ = live.driver.check_can_transfer_ownership();
                                            }
                                            cx.notify();
                                        })),
                                ),
                            );
                        }
                    } else if !ready {
                        // `Idle` (nothing asked yet) is drawn as checking too:
                        // the box asks when it opens and on Retry.
                        body = body.child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(tr(keys::Q_OPS_CHECKING)),
                        );
                    } else {
                        body = body
                            .child(div().text_sm().text_color(muted).child(tr_with(
                                keys::Q_OPS_OWNER_TRANSFER_CONFIRM,
                                &[("chat_title", &chat_title), ("name", &name)],
                            )))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(tr(keys::Q_OPS_PLEASE_ENTER_YOUR_TWO_STEP)),
                            )
                            .child(
                                Input::new(&password_input)
                                    .aria_label(tr(keys::Q_OPS_TWO_STEP_VERIFICATION_PASSWORD))
                                    .content_type(InputContentType::Password),
                            );
                    }
                    if let Some(error) = ownership.transfer.error().map(str::to_string) {
                        body =
                            body.child(div().text_sm().text_color(cx.theme().danger).child(error));
                    }
                    footer = footer
                        .child(
                            Button::new("own-back")
                                .label(tr(keys::Q_OPS_BACK))
                                .ghost()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_ownership_stage(back, cx);
                                    this.close_kit_dialog_if_done(
                                        DialogKind::Ownership,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .when(ready, |footer| {
                            footer.child(
                                Button::new("own-submit")
                                    .label(if in_flight {
                                        tr(keys::Q_OPS_TRANSFERRING)
                                    } else {
                                        tr(keys::Q_OPS_CHANGE_OWNER)
                                    })
                                    .danger()
                                    .disabled(in_flight)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.submit_ownership_transfer(user_id, window, cx);
                                        this.close_kit_dialog_if_done(
                                            DialogKind::Ownership,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                        });
                }
            }
            let body = body.into_any_element();
            dialog
                .title(crate::ui::shell::dialog_title(title))
                .content(crate::ui::shell::scrollable_dialog_content({
                    // `content` needs an `Fn` closure, but the body is built once
                    // per dialog render — hand it over through a one-shot cell.
                    let body = Rc::new(Cell::new(Some(body)));
                    move |content, _, _| {
                        let body = body.take().unwrap_or_else(|| div().into_any_element());
                        content.child(body)
                    }
                }))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

crate::ui::shell::register_dialogs! {
    /// Transfer ownership / the owner's leave box.
    Ownership => DialogSpec::new(
        4700,
        |app| app.admin.ownership_dialog.is_some(),
        QuillApp::build_ownership_dialog,
    )
    .close(|app, _, cx| app.close_ownership_dialog(cx)),
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "ownership_tests.rs"]
mod tests;
