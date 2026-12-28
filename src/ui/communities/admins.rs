//! Community administrators UI (TDLib 1.8.72): administrators list,
//! Add Administrator user picker + promotion confirmation, and Admin
//! Rights editor with Dismiss Admin (after tdesktop `community_box.cpp`
//! and `edit_participants_box.cpp`).
#![deny(clippy::indexing_slicing)]

use super::boxes::once;
use super::*;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::shell::{DialogKind, QuillShell};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::{Input, InputEvent};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use quill::state::AdminRightsChange;
use quill::telegram::envelope::{CommunityAdminRights, ParsedCommunityAdmin};
use std::collections::HashSet;

const BOX_WIDTH: f32 = 380.;

/// Concise summary of an administrator's role or granted rights.
pub(crate) fn admin_rights_summary(admin: &ParsedCommunityAdmin) -> String {
    if admin.is_creator {
        return tr(keys::CHANNEL_ADMIN_STATUS_CREATOR).to_string();
    }
    let mut parts: Vec<&'static str> = Vec::new();
    if admin.rights.can_change_info {
        parts.push(tr(keys::RIGHTS_COMMUNITY_INFO));
    }
    if admin.rights.can_edit_chat_list {
        parts.push(tr(keys::RIGHTS_COMMUNITY_LINKED));
    }
    if admin.rights.can_ban_members {
        parts.push(tr(keys::RIGHTS_COMMUNITY_BAN));
    }
    if admin.rights.can_promote_members {
        parts.push(tr(keys::RIGHTS_ADD_ADMINS));
    }
    if parts.is_empty() {
        tr(keys::CHANNEL_ADMINS).to_string()
    } else {
        parts.join(", ")
    }
}

/// Ordered list of administrators: creator first, then remaining admins by user_id.
pub(crate) fn ordered_admins(admins: &[ParsedCommunityAdmin]) -> Vec<ParsedCommunityAdmin> {
    let mut list = admins.to_vec();
    list.sort_by_key(|a| (!a.is_creator, a.user_id));
    list
}

/// Filterable user candidates for promoting to community administrator.
pub(crate) fn admin_candidates(
    session: &quill::state::Session,
    community_id: i64,
    query: &str,
) -> Vec<(i64, String)> {
    let existing: HashSet<i64> = session
        .communities
        .administrators(community_id)
        .data()
        .map(|list| list.iter().map(|a| a.user_id).collect())
        .unwrap_or_default();
    let me_id = session.my_user_id;
    let query = query.trim().to_lowercase();
    let mut rows: Vec<(i64, String)> = session
        .users
        .values()
        .filter(|user| !user.is_bot && Some(user.id) != me_id && !existing.contains(&user.id))
        .filter(|user| {
            if query.is_empty() {
                return true;
            }
            user.display_name().to_lowercase().contains(&query)
                || user.username.to_lowercase().contains(&query)
        })
        .map(|user| (user.id, user.display_name()))
        .collect();
    rows.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    rows
}

impl QuillApp {
    /// Open the community administrators list and fetch fresh entries.
    pub(in crate::ui) fn open_community_administrators(
        &mut self,
        community_id: i64,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut()
            && let Err(err) = live.driver.fetch_community_administrators(community_id)
        {
            self.set_note(StatusNote::error(user_error(&err)));
        }
        self.show_community_box(CommunityBox::Admins { community_id }, cx);
    }

    fn caller_community_admin_rights(&self, community_id: i64) -> CommunityAdminRights {
        let Some(community) = self
            .session()
            .and_then(|s| s.groups.communities.get(&community_id))
        else {
            return CommunityAdminRights::default();
        };
        if community.is_owner {
            CommunityAdminRights::ALL
        } else {
            CommunityAdminRights {
                can_change_info: community.can_change_info,
                can_edit_chat_list: community.can_edit_chat_list,
                can_promote_members: community.can_promote_members,
                can_ban_members: community.can_ban_members,
            }
        }
    }

    fn open_pick_community_admin(
        &mut self,
        community_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder(tr(keys::Q_COMMUNITY_SEARCH_USERS)));
        let typed = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.show_community_box(
            CommunityBox::PickAdmin {
                community_id,
                search,
                _typed: typed,
            },
            cx,
        );
    }

    pub(super) fn open_promote_community_admin_rights(
        &mut self,
        community_id: i64,
        user_id: i64,
        cx: &mut Context<Self>,
    ) {
        let caller = self.caller_community_admin_rights(community_id);
        let default_rights = CommunityAdminRights {
            can_promote_members: false,
            ..caller
        };
        let initial = if default_rights.any() {
            default_rights
        } else {
            caller
        };
        self.show_community_box(
            CommunityBox::EditAdminRights {
                community_id,
                user_id,
                rights: initial,
                can_be_edited: true,
                is_new: true,
                ask: Ask::Idle,
            },
            cx,
        );
    }

    fn save_community_admin_rights(&mut self, cx: &mut Context<Self>) {
        let Some(CommunityBox::EditAdminRights {
            community_id,
            user_id,
            rights,
            can_be_edited: true,
            is_new,
            ask,
        }) = self.admin.community.flow.open
        else {
            return;
        };
        if ask.busy(self.session()) || (is_new && !rights.any()) {
            return;
        }
        let change = if is_new {
            AdminRightsChange::Promote
        } else if !rights.any() {
            AdminRightsChange::Dismiss
        } else {
            AdminRightsChange::Edit
        };
        if let Some(live) = self.live.as_mut() {
            let sent =
                live.driver
                    .set_community_admin_rights(community_id, user_id, rights, change);
            if let Ok(Some(request)) = sent {
                self.hold_community_ask(request);
            }
            self.community_step_went(Some(community_id), sent);
        }
        cx.notify();
    }

    pub(super) fn send_dismiss_community_admin(
        &mut self,
        community_id: i64,
        user_id: i64,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let sent = live.driver.set_community_admin_rights(
                community_id,
                user_id,
                CommunityAdminRights::default(),
                AdminRightsChange::Dismiss,
            );
            if let Ok(Some(request)) = sent {
                self.hold_community_ask(request);
            }
            self.community_step_went(Some(community_id), sent);
        }
        cx.notify();
    }

    fn build_community_admins_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::CommunityAdmins, |this, _, cx| {
                this.flush_and_close_community_box(cx)
            });
        app.update(cx, |this, cx| {
            let dialog = dialog.overlay(true).w(px(BOX_WIDTH));
            let Some(CommunityBox::Admins { community_id }) = this.admin.community.flow.open else {
                return dialog.on_close(on_close);
            };
            let can_promote = this
                .session()
                .and_then(|s| s.groups.communities.get(&community_id))
                .is_some_and(|c| c.can_promote_members);
            let fetch = this
                .session()
                .map(|s| s.communities.administrators(community_id).clone())
                .unwrap_or_default();
            let admins = fetch.data().map(|list| ordered_admins(list));
            let loading = fetch.is_loading();
            let error = fetch.error().map(str::to_string);
            let muted = cx.theme().muted_foreground;

            let mut list = div()
                .id("community-admins-list")
                .flex()
                .flex_col()
                .gap_1()
                .max_h(px(360.))
                .overflow_y_scroll()
                .with_scrollbar();

            if let Some(admins) = admins {
                for admin in admins {
                    let user_id = admin.user_id;
                    let name = this.community_member_name(CommunityMember::User(user_id));
                    let subtitle = admin_rights_summary(&admin);
                    let is_creator = admin.is_creator;
                    let rights = admin.rights;
                    let can_be_edited = admin.can_be_edited;
                    let row = div()
                        .id(("community-admin-row", user_id as u64))
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_2()
                        .py_1p5()
                        .rounded_md()
                        .child(this.community_user_avatar(user_id, &name, 36.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_sm().font_semibold().truncate().child(name))
                                .child(
                                    div().text_xs().text_color(muted).truncate().child(subtitle),
                                ),
                        );
                    let row = if is_creator {
                        row
                    } else {
                        row.cursor_pointer()
                            .role(Role::Button)
                            .hover(|r| r.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.show_community_box(
                                    CommunityBox::EditAdminRights {
                                        community_id,
                                        user_id,
                                        rights,
                                        can_be_edited,
                                        is_new: false,
                                        ask: Ask::Idle,
                                    },
                                    cx,
                                );
                            }))
                    };
                    list = list.child(row);
                }
            } else if loading {
                list = list.child(
                    div()
                        .py_4()
                        .text_sm()
                        .text_color(muted)
                        .child(tr(keys::COMMUNITY_CHAT_LOADING)),
                );
            } else if let Some(error) = error {
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .py_4()
                        .child(div().text_sm().text_color(cx.theme().danger).child(error))
                        .child(
                            Button::new("community-admins-retry")
                                .label(tr(keys::Q_PEOPLE_RETRY))
                                .outline()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(live) = this.live.as_mut()
                                        && let Err(err) =
                                            live.driver.fetch_community_administrators(community_id)
                                    {
                                        this.set_note(StatusNote::error(user_error(&err)));
                                    }
                                    cx.notify();
                                })),
                        ),
                );
            }

            let footer = div()
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .gap_2()
                .child(div().when(can_promote, |slot| {
                    slot.child(
                        Button::new("community-admins-add")
                            .label(tr(keys::CHANNEL_ADD_ADMIN))
                            .icon(IconName::UserPlus)
                            .primary()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_pick_community_admin(community_id, window, cx);
                            })),
                    )
                }))
                .child(
                    Button::new("community-admins-close")
                        .label(tr(keys::CLOSE))
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.flush_and_close_community_box(cx);
                        })),
                );

            dialog
                .title(crate::ui::shell::dialog_title(tr(keys::CHANNEL_ADMINS)))
                .content(once(list.into_any_element()))
                .footer(footer)
                .on_close(on_close)
        })
    }

    fn build_community_pick_admin_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::CommunityPickAdmin, |this, _, cx| {
                this.flush_and_close_community_box(cx)
            });
        app.update(cx, |this, cx| {
            let dialog = dialog.overlay(true).w(px(BOX_WIDTH));
            let Some(CommunityBox::PickAdmin {
                community_id,
                search,
                ..
            }) = &this.admin.community.flow.open
            else {
                return dialog.on_close(on_close);
            };
            let community_id = *community_id;
            let search = search.clone();
            let query = search.read(cx).value().to_string();
            let candidates = this
                .session()
                .map(|s| admin_candidates(s, community_id, &query))
                .unwrap_or_default();
            let muted = cx.theme().muted_foreground;

            let mut list = div()
                .id("community-pick-admin-list")
                .flex()
                .flex_col()
                .gap_1()
                .max_h(px(300.))
                .overflow_y_scroll()
                .with_scrollbar();

            if candidates.is_empty() {
                list = list.child(
                    div()
                        .py_4()
                        .text_sm()
                        .text_color(muted)
                        .child(tr(keys::BLOCKED_LIST_NOT_FOUND)),
                );
            } else {
                for (user_id, name) in candidates.into_iter().take(100) {
                    list = list.child(
                        div()
                            .id(("community-pick-admin-row", user_id as u64))
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_2()
                            .py_1p5()
                            .rounded_md()
                            .cursor_pointer()
                            .role(Role::Button)
                            .aria_label(name.clone())
                            .hover(|r| r.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.show_community_box(
                                    CommunityBox::ConfirmPromoteAdmin {
                                        community_id,
                                        user_id,
                                    },
                                    cx,
                                );
                            }))
                            .child(this.community_user_avatar(user_id, &name, 36.))
                            .child(div().text_sm().truncate().child(name)),
                    );
                }
            }

            let body = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Input::new(&search).cleanable(true))
                .child(list);

            let footer = div().flex().justify_end().child(
                Button::new("community-pick-admin-cancel")
                    .label(tr(keys::CANCEL))
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_community_box(CommunityBox::Admins { community_id }, cx);
                    })),
            );

            dialog
                .title(crate::ui::shell::dialog_title(tr(keys::CHANNEL_ADD_ADMIN)))
                .content(once(body.into_any_element()))
                .footer(footer)
                .on_close(on_close)
        })
    }

    fn build_community_admin_rights_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close = QuillShell::on_close_kind(
            app,
            shell,
            DialogKind::CommunityAdminRights,
            |this, _, cx| this.flush_and_close_community_box(cx),
        );
        app.update(cx, |this, cx| {
            let dialog = dialog.overlay(true).w(px(BOX_WIDTH));
            let Some(CommunityBox::EditAdminRights {
                community_id,
                user_id,
                rights,
                can_be_edited,
                is_new,
                ask,
            }) = this.admin.community.flow.open
            else {
                return dialog.on_close(on_close);
            };
            let caller = this.caller_community_admin_rights(community_id);
            let busy = ask.busy(this.session());
            let name = this.community_member_name(CommunityMember::User(user_id));
            let muted = cx.theme().muted_foreground;

            let right_row =
                |id: &'static str,
                 label: &'static str,
                 checked: bool,
                 allowed: bool,
                 toggle: fn(&mut CommunityAdminRights, bool)| {
                    let enabled = can_be_edited && allowed && !busy;
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .py_1()
                        .child(div().min_w_0().text_sm().child(label))
                        .child(
                            Switch::new(id)
                                .checked(checked)
                                .disabled(!enabled)
                                .accessibility_label(label)
                                .on_click(cx.listener(move |this, &on, _, cx| {
                                    if let Some(CommunityBox::EditAdminRights { rights, .. }) =
                                        this.admin.community.flow.open.as_mut()
                                    {
                                        toggle(rights, on);
                                        cx.notify();
                                    }
                                })),
                        )
                };

            let mut body = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .pb_2()
                        .child(this.community_user_avatar(user_id, &name, 40.))
                        .child(div().text_sm().font_semibold().truncate().child(name)),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().accent_foreground)
                        .child(tr(keys::RIGHTS_EDIT_ADMIN_HEADER)),
                )
                .child(right_row(
                    "community-right-change-info",
                    tr(keys::RIGHTS_COMMUNITY_INFO),
                    rights.can_change_info,
                    caller.can_change_info,
                    |r, on| r.can_change_info = on,
                ))
                .child(right_row(
                    "community-right-edit-chat-list",
                    tr(keys::RIGHTS_COMMUNITY_LINKED),
                    rights.can_edit_chat_list,
                    caller.can_edit_chat_list,
                    |r, on| r.can_edit_chat_list = on,
                ))
                .child(right_row(
                    "community-right-ban-members",
                    tr(keys::RIGHTS_COMMUNITY_BAN),
                    rights.can_ban_members,
                    caller.can_ban_members,
                    |r, on| r.can_ban_members = on,
                ))
                .child(right_row(
                    "community-right-promote-members",
                    tr(keys::RIGHTS_ADD_ADMINS),
                    rights.can_promote_members,
                    caller.can_promote_members,
                    |r, on| r.can_promote_members = on,
                ))
                .child(div().text_xs().text_color(muted).child(tr(
                    if rights.can_promote_members {
                        keys::RIGHTS_ABOUT_ADD_ADMINS_YES
                    } else {
                        keys::RIGHTS_ABOUT_ADD_ADMINS_NO
                    },
                )));

            if !can_be_edited {
                body = body.child(
                    div()
                        .pt_1()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::RIGHTS_ABOUT_ADMIN_CANT_EDIT)),
                );
            } else if !is_new {
                body = body.child(
                    div().pt_2().child(
                        Button::new("community-admin-dismiss")
                            .label(tr(keys::RIGHTS_DISMISS_ADMIN))
                            .danger()
                            .ghost()
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.show_community_box(
                                    CommunityBox::ConfirmDismissAdmin {
                                        community_id,
                                        user_id,
                                        ask: Ask::Idle,
                                    },
                                    cx,
                                );
                            })),
                    ),
                );
            }

            let can_save = can_be_edited && (!is_new || rights.any());
            let footer = div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("community-admin-rights-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show_community_box(CommunityBox::Admins { community_id }, cx);
                        })),
                )
                .when(can_be_edited, |footer| {
                    footer.child(
                        Button::new("community-admin-rights-save")
                            .label(tr(keys::SETTINGS_SAVE))
                            .primary()
                            .loading(busy)
                            .disabled(busy || !can_save)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_community_admin_rights(cx);
                            })),
                    )
                });

            dialog
                .title(crate::ui::shell::dialog_title(tr(keys::RIGHTS_EDIT_ADMIN)))
                .content(once(body.into_any_element()))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

crate::ui::shell::register_dialogs! {
    /// Community administrators list.
    CommunityAdmins => DialogSpec::new(
        5421,
        |app| matches!(app.admin.community.flow.open, Some(CommunityBox::Admins { .. })),
        QuillApp::build_community_admins_dialog,
    )
    .close(|app, _, cx| app.flush_and_close_community_box(cx)),
    /// Pick a user to promote to community administrator.
    CommunityPickAdmin => DialogSpec::new(
        5422,
        |app| matches!(app.admin.community.flow.open, Some(CommunityBox::PickAdmin { .. })),
        QuillApp::build_community_pick_admin_dialog,
    )
    .close(|app, _, cx| app.flush_and_close_community_box(cx)),
    /// Edit a community administrator's rights.
    CommunityAdminRights => DialogSpec::new(
        5423,
        |app| matches!(
            app.admin.community.flow.open,
            Some(CommunityBox::EditAdminRights { .. })
        ),
        QuillApp::build_community_admin_rights_dialog,
    )
    .close(|app, _, cx| app.flush_and_close_community_box(cx)),
}
