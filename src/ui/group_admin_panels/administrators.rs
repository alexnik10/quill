//! The Administrators page (tdesktop `ParticipantsBoxController` with
//! `Role::Admins`): the list, which every viewer who has the row may read,
//! its search, and for those who may add administrators, Add, Edit and
//! Remove.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::lean_buttons::{ghost_icon_button, ghost_text_button};
use crate::ui::pressable::PressableDiv as _;
use gpui_kit::component::input::Textarea;
use quill::state::{AdminListFetch, MemberListFilter, SupergroupMembersFetch};
use quill::telegram::envelope::{ChatAdministratorEntry, MessageSender};

impl QuillApp {
    pub(in crate::ui) fn administrators_section(
        &self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session()?;
        let can_manage = session.chat_can_manage_admins(chat_id);
        let fetch = session.groups.admin_lists.get(&chat_id.0).cloned();
        let search = self
            .admin
            .admin_search
            .as_ref()
            .filter(|search| search.chat == chat_id);
        let query = search.map_or("", |search| search.searched.as_str());
        // The padding keeps the field's edge inside the scroll region.
        let mut header = div().flex().items_center().w_full().gap_1().py_1();
        header = header.child(match search {
            Some(search) => div()
                .id("admin-search-field")
                .flex_1()
                .child(
                    Textarea::new(&search.input)
                        .aria_label(tr(keys::Q_PEOPLE_SEARCH_MEMBERS))
                        .h(px(40.)),
                )
                .test_support()
                .into_any_element(),
            None => div().flex_1().into_any_element(),
        });
        header = header.child(ghost_icon_button(
            "admin-list-refresh",
            gpui_kit::assets::IconName::RotateCcw,
            tr(keys::Q_PEOPLE_REFRESH),
            cx.listener(move |this, _, _, cx| {
                this.refresh_administrators(chat_id, cx);
            }),
        ));
        if can_manage {
            header = header.child(ghost_icon_button(
                "admin-promote-open",
                gpui_kit::assets::IconName::Plus,
                tr(keys::CHANNEL_ADD_ADMIN),
                cx.listener(move |this, _, window, cx| {
                    this.open_promote_picker(chat_id, window, cx);
                }),
            ));
        }
        let mut section = div().flex().flex_col().w_full().gap_1().child(header);
        // A refused change (remove, restrict, custom title): its line sits
        // above the list, which stays as it was.
        if let Some(line) = session.groups.member_action_error(chat_id.0) {
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(cx.theme().danger)
                            .child(line.to_owned()),
                    )
                    .child(ghost_text_button(
                        "admin-action-error-dismiss",
                        tr(keys::CLOSE),
                        cx.listener(move |this, _, _, cx| {
                            this.dismiss_member_action_error(chat_id, cx);
                        }),
                    )),
            );
        }
        match fetch {
            // Never asked (the send was refused before it left): say so,
            // with a way to ask.
            None => {
                section = section.child(Self::admin_list_failed(
                    tr(keys::Q_PEOPLE_COULD_NOT_REFRESH_ADMINISTRATORS).to_string(),
                    "admin-list-retry-load",
                    chat_id,
                    cx,
                ));
            }
            Some(AdminListFetch::Loading(_) | AdminListFetch::Stale) => {
                section = section.child(Self::admin_loading(
                    tr(keys::Q_PEOPLE_LOADING_ADMINISTRATORS),
                    cx,
                ));
            }
            Some(AdminListFetch::Failed(message)) => {
                section = section.child(Self::admin_list_failed(
                    message,
                    "admin-list-retry",
                    chat_id,
                    cx,
                ));
            }
            Some(AdminListFetch::Loaded(list)) => {
                let matching: Vec<_> = list
                    .iter()
                    .filter(|entry| self.user_matches(entry.user_id, query))
                    .collect();
                if matching.is_empty() && query.is_empty() {
                    section =
                        section.child(Self::admin_note(tr(keys::Q_PEOPLE_NO_ADMINISTRATORS), cx));
                }
                for entry in &matching {
                    section = section.child(self.admin_row(chat_id, entry, can_manage, cx));
                }
                if !query.is_empty() {
                    let admins: Vec<i64> = list.iter().map(|entry| entry.user_id).collect();
                    section = section.children(self.admin_search_members(
                        chat_id,
                        query,
                        &admins,
                        !matching.is_empty(),
                        cx,
                    ));
                }
            }
        }
        Some(section.into_any_element())
    }

    /// The members matching the search who are not administrators yet:
    /// from the server, or for a basic group from the list it holds.
    fn admin_search_members(
        &self,
        chat_id: ChatId,
        query: &str,
        admins: &[i64],
        any_admin: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session()?;
        let basic = self.chat_is_basic_group(chat_id);
        let key = (chat_id.0, MemberListFilter::Search);
        let fetch = if basic {
            session.groups.basic_group_members.get(&chat_id.0)
        } else {
            // Only the page asked with this text, or a send that was
            // refused, which says so whatever the text.
            session.groups.member_fetch(key).filter(|fetch| {
                session.groups.member_query(key) == query
                    || matches!(fetch, SupergroupMembersFetch::NotSent(_))
            })
        };
        let body = match fetch {
            Some(SupergroupMembersFetch::Loaded { members, .. }) => {
                let found: Vec<i64> = members
                    .iter()
                    .filter_map(|member| match member.member_id {
                        MessageSender::User { user_id } => Some(user_id),
                        MessageSender::Chat { .. } => None,
                    })
                    .filter(|user_id| !admins.contains(user_id))
                    .filter(|user_id| !basic || self.user_matches(*user_id, query))
                    .collect();
                if found.is_empty() {
                    if any_admin {
                        return None;
                    }
                    Self::admin_note(tr(keys::Q_PEOPLE_NO_MEMBERS_FOUND), cx)
                } else {
                    let mut list = div().flex().flex_col().w_full().gap_1().child(
                        div()
                            .pt_2()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_OPS_MEMBERS)),
                    );
                    for user_id in found {
                        list = list.child(self.found_member_row(chat_id, user_id, cx));
                    }
                    list.into_any_element()
                }
            }
            Some(
                SupergroupMembersFetch::Failed(message) | SupergroupMembersFetch::NotSent(message),
            ) => {
                let query = query.to_string();
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(message.clone()),
                    )
                    .child(ghost_text_button(
                        "admin-search-retry",
                        tr(keys::Q_PEOPLE_RETRY),
                        cx.listener(move |this, _, _, cx| {
                            this.search_members_to_appoint(chat_id, &query);
                            cx.notify();
                        }),
                    ))
                    .into_any_element()
            }
            _ => Self::admin_loading(tr(keys::Q_PEOPLE_LOADING_MEMBERS), cx),
        };
        Some(body)
    }

    fn admin_loading(text: &'static str, cx: &Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(gpui_kit::component::spinner::Spinner::new().small())
            .child(text)
            .into_any_element()
    }

    fn admin_note(text: &'static str, cx: &Context<Self>) -> AnyElement {
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(text)
            .into_any_element()
    }

    fn admin_list_failed(
        message: String,
        retry: &'static str,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .w_full()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(message),
            )
            .child(ghost_text_button(
                retry,
                tr(keys::Q_PEOPLE_RETRY),
                cx.listener(move |this, _, _, cx| {
                    this.refresh_administrators(chat_id, cx);
                }),
            ))
            .into_any_element()
    }

    fn person_name(&self, user_id: i64) -> String {
        self.session()
            .and_then(|session| session.user(user_id))
            .map(|user| user.display_name())
            .unwrap_or_else(|| tr_with(keys::Q_PEOPLE_USER, &[("user_id", &user_id.to_string())]))
    }

    /// The clickable part of a person's row: name over a muted line.
    fn person_button(
        id: (&'static str, u64),
        name: String,
        detail: Option<String>,
        cx: &Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        div()
            .id(id)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .rounded_md()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(name.clone())
            .tab_index(0)
            .hover(|style| style.bg(cx.theme().secondary))
            .focus_ring_visible(cx.theme())
            .child(div().text_sm().child(name))
            .when_some(detail, |this, detail| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail),
                )
            })
    }

    /// A member the search found: appoint them, or without the right to,
    /// see their profile.
    fn found_member_row(
        &self,
        chat_id: ChatId,
        user_id: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Self::person_button(
            ("admin-found", user_id.unsigned_abs()),
            self.person_name(user_id),
            None,
            cx,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            let can_manage = this
                .session()
                .is_some_and(|session| session.chat_can_manage_admins(chat_id));
            if !can_manage {
                this.open_member_profile(user_id, window, cx);
                return;
            }
            this.open_promote_picker(chat_id, window, cx);
            if let Some(crate::ui::dialogs::AdminDialogKind::Promote { selected_user, .. }) = this
                .admin
                .admin_dialog
                .as_mut()
                .map(|dialog| &mut dialog.kind)
            {
                *selected_user = Some(user_id);
            }
        }))
        .test_support()
        .into_any_element()
    }

    /// One administrator: name and title, a click for their rights (or
    /// profile), and Edit and Remove where the viewer may change them.
    fn admin_row(
        &self,
        chat_id: ChatId,
        entry: &ChatAdministratorEntry,
        can_manage: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let user_id = entry.user_id;
        let role = if entry.is_owner {
            tr(keys::Q_PEOPLE_OWNER).to_string()
        } else if entry.custom_title.is_empty() {
            tr(keys::Q_PEOPLE_ADMIN).to_string()
        } else {
            entry.custom_title.clone()
        };
        // The owner cannot be edited or demoted; administrators appointed
        // by someone else are refused by the server too.
        let editable = can_manage && entry.can_be_edited && !entry.is_owner;
        let person = Self::person_button(
            ("admin-open", user_id.unsigned_abs()),
            self.person_name(user_id),
            Some(role),
            cx,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            if editable {
                this.open_rights_editor(chat_id, user_id, cx);
            } else {
                this.open_member_profile(user_id, window, cx);
            }
        }))
        .test_support();
        let mut row = div()
            .id(("admin-row", user_id.unsigned_abs()))
            .flex()
            .items_center()
            .w_full()
            .gap_1()
            .child(person);
        if editable {
            row = row
                .child(ghost_text_button(
                    format!("admin-edit-{user_id}"),
                    tr(keys::GROUP_INVITE_CONTEXT_EDIT),
                    cx.listener(move |this, _, _, cx| {
                        this.open_rights_editor(chat_id, user_id, cx);
                    }),
                ))
                .child(ghost_text_button(
                    format!("admin-demote-{user_id}"),
                    tr(keys::BOX_REMOVE),
                    cx.listener(move |this, _, _, cx| {
                        this.open_demote_confirm(chat_id, user_id, cx);
                    }),
                ));
        }
        row.into_any_element()
    }
}
