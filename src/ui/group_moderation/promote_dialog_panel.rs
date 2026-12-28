//! Methods moved out of `group_moderation.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::scroll_bar::ScrollBarred as _;
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    /// Phase D3b: the promote member picker — search field, member rows
    /// (click to select; already-admin members are excluded), rights
    /// checkboxes, Promote / Cancel.
    pub(in crate::ui) fn promote_dialog_panel(
        &self,
        chat_id: ChatId,
        search_input: &Entity<TextareaState>,
        searched: &str,
        rights: &ChatAdminRights,
        selected_user: Option<i64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let admin_ids: std::collections::HashSet<i64> = self
            .session()
            .and_then(|session| session.groups.admin_lists.get(&chat_id.0))
            .and_then(|fetch| match fetch {
                AdminListFetch::Loaded(list) => Some(list),
                _ => None,
            })
            .map(|list| list.iter().map(|entry| entry.user_id).collect())
            .unwrap_or_default();
        let basic = self.chat_is_basic_group(chat_id);
        let members = self.session().and_then(|session| {
            if basic {
                return session.groups.basic_group_members.get(&chat_id.0).cloned();
            }
            // Slice G1: the promote picker browses Recent / Search
            // pages; show the page of the query last sent, not the text
            // being typed (round-7's member dialog rule).
            let filter = if searched.is_empty() {
                MemberListFilter::Recent
            } else {
                MemberListFilter::Search
            };
            // Only the page asked with this query: an older search's
            // rows never show under the new text.
            (session.groups.member_query((chat_id.0, filter)) == searched)
                .then(|| session.groups.member_fetch((chat_id.0, filter)).cloned())
                .flatten()
        });
        let mut panel = div()
            .id("admin-promote-dialog")
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            Textarea::new(search_input)
                                .aria_label(tr(keys::Q_PEOPLE_SEARCH))
                                .h(px(40.)),
                        ),
                    )
                    .child(
                        Button::new("admin-promote-search")
                            .label(tr(keys::Q_PEOPLE_SEARCH))
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.search_promote_members(cx);
                            })),
                    ),
            );
        match members {
            None
            | Some(SupergroupMembersFetch::Loading { .. } | SupergroupMembersFetch::Stale { .. }) =>
            {
                panel = panel.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(keys::Q_PEOPLE_LOADING_MEMBERS)),
                );
            }
            Some(
                SupergroupMembersFetch::Failed(message) | SupergroupMembersFetch::NotSent(message),
            ) => {
                panel = panel.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(message),
                        )
                        .child(
                            Button::new("admin-promote-retry")
                                .label(tr(keys::Q_PEOPLE_RETRY))
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.search_promote_members(cx);
                                })),
                        ),
                );
            }
            Some(SupergroupMembersFetch::Loaded { members, .. }) => {
                // Phase 6: kit RadioGroup (was: buttons with a ●/○ prefix).
                // Controlled: the chosen index writes the value.
                let mut ids: Vec<i64> = members
                    .iter()
                    .filter_map(|member| match member.member_id {
                        MessageSender::User { user_id } => Some(user_id),
                        _ => None,
                    })
                    .filter(|user_id| !basic || self.user_matches(*user_id, searched))
                    .collect();
                // The person the box was opened for is on the list even
                // when this page does not hold them: Promote acts on them.
                if let Some(chosen) = selected_user
                    && !ids.contains(&chosen)
                {
                    ids.insert(0, chosen);
                }
                let candidates: Vec<(i64, String)> = ids
                    .into_iter()
                    .filter(|user_id| !admin_ids.contains(user_id))
                    .map(|user_id| {
                        let name = self
                            .session()
                            .and_then(|session| session.user(user_id))
                            .map(|user| user.display_name())
                            .unwrap_or_else(|| {
                                tr_with(keys::Q_PEOPLE_USER, &[("user_id", &user_id.to_string())])
                            });
                        (user_id, name)
                    })
                    .collect();
                if candidates.is_empty() {
                    panel = panel.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PEOPLE_NO_MEMBERS_FOUND)),
                    );
                } else {
                    let selected_ix = candidates
                        .iter()
                        .position(|(user_id, _)| selected_user == Some(*user_id));
                    // Its own scroll: a long list leaves the rights in reach.
                    let list = div()
                        .id("admin-promote-list")
                        .max_h(px(200.))
                        .overflow_y_scroll()
                        .with_scrollbar();
                    panel = panel.child(
                        list.child(
                            RadioGroup::vertical("admin-promote-member")
                                .selected_index(selected_ix)
                                .children(candidates.iter().map(|(user_id, name)| {
                                    Radio::new(format!("admin-promote-member-{user_id}"))
                                        .label(name.clone())
                                }))
                                .on_click(cx.listener(move |this, &ix: &usize, _, cx| {
                                    let Some(user_id) =
                                        candidates.get(ix).map(|candidate| candidate.0)
                                    else {
                                        return;
                                    };
                                    if let Some(dialog) = this.admin.admin_dialog.as_mut()
                                        && let AdminDialogKind::Promote { selected_user, .. } =
                                            &mut dialog.kind
                                    {
                                        *selected_user = Some(user_id);
                                    }
                                    cx.notify();
                                })),
                        ),
                    );
                }
            }
        }
        // A basic group has administrators or not: TDLib takes no rights
        // there (`setChatMemberStatus`).
        if basic {
            return panel.into_any_element();
        }
        let summary = admin_rights_summary(rights);
        panel = panel
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr_with(
                        keys::Q_PEOPLE_RIGHTS,
                        &[("summary", &summary.to_string())],
                    )),
            )
            .child(self.rights_checkboxes(chat_id, rights, "admin-right", cx));
        panel.into_any_element()
    }

    /// Phase D3b: the rights editor for one administrator. While the
    /// `getChatMember` lookup is in flight the dialog shows a loading
    /// row; once rights land (cached or staged in the dialog) the 18
    /// checkboxes bind to the dialog's staged copy and Save sends
    /// `setChatMemberStatus`.
    pub(in crate::ui) fn rights_editor_panel(
        &self,
        chat_id: ChatId,
        user_id: i64,
        staged: Option<ChatAdminRights>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fetch = self
            .session()
            .and_then(|session| session.groups.admin_rights.get(&(chat_id.0, user_id)));
        let cached = fetch.and_then(|fetch| match fetch {
            AdminRightsFetch::Loaded(rights) => Some(*rights),
            _ => None,
        });
        // A failed fetch says so (reopening the editor asks again); it is
        // not drawn as still loading.
        let failed = matches!(fetch, Some(AdminRightsFetch::Failed(_)));
        let rights = staged.or(cached);
        let basic = self.chat_is_basic_group(chat_id);
        let mut panel = div().id("admin-rights-dialog").flex().flex_col().gap_3();
        match rights {
            None if failed => {
                panel = panel.child(
                    div()
                        .id("admin-rights-failed")
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(tr(keys::Q_PEOPLE_COULD_NOT_LOAD_ADMIN_RIGHTS)),
                );
                panel = panel.child(
                    Button::new("admin-rights-retry")
                        .label(tr(keys::Q_PEOPLE_RETRY))
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.retry_admin_rights(chat_id, user_id, cx);
                        })),
                );
            }
            None => {
                panel = panel.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(keys::Q_PEOPLE_LOADING_RIGHTS)),
                );
            }
            // Nothing to choose in a basic group (see the promote box).
            Some(_) if basic => {}
            Some(rights) => {
                panel = panel
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(admin_rights_summary(&rights)),
                    )
                    .child(self.rights_checkboxes(chat_id, &rights, "admin-edit-right", cx));
            }
        }
        panel.into_any_element()
    }
}
