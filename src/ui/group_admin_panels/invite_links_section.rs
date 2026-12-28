//! Methods moved out of `group_admin_panels.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::lean_buttons::{ghost_icon_button, ghost_text_button};
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    /// Phase D3a: invite-link management section for the channel/group
    /// info panel. Shown only to admins who may manage links
    /// (`ChatSummary::can_invite_users`). Honest states: loading /
    /// failed-with-retry / loaded list. Each row shows the link name (or
    /// "Primary link" / "Invite link" fallback), uses, expiry, a
    /// join-request badge when `pending_join_request_count` > 0, and
    /// Copy + Revoke buttons. Revoking is the delete path (TDLib 1.8.67
    /// has no `deleteChatInviteLink`).
    pub(in crate::ui) fn invite_links_section(
        &self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let can_manage = self
            .session()
            .is_some_and(|session| session.chat_can_invite_users(chat_id));
        if !can_manage {
            return None;
        }
        let fetch = self
            .session()
            .and_then(|session| session.groups.invite_links.get(&chat_id.0))
            .cloned();
        let mut section = div().flex().flex_col().w_full().gap_1().child(
            div()
                .flex()
                .items_center()
                .w_full()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(keys::ADMIN_LOG_FILTER_INVITE_LINKS)),
                )
                .child(div().flex_1())
                .child(ghost_icon_button(
                    "invite-links-refresh",
                    gpui_kit::assets::IconName::RotateCcw,
                    tr(keys::Q_PEOPLE_REFRESH),
                    cx.listener(move |this, _, _, cx| {
                        this.refresh_invite_links(chat_id, cx);
                    }),
                ))
                .child(ghost_icon_button(
                    "invite-link-create",
                    gpui_kit::assets::IconName::Plus,
                    tr(keys::Q_PEOPLE_CREATE_INVITE_LINK),
                    cx.listener(move |this, _, window, cx| {
                        this.open_invite_link_box(chat_id, None, window, cx);
                    }),
                )),
        );
        match fetch {
            None => {
                // Never asked (the rights arrived after the panel opened):
                // say so, with a way to ask.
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
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(keys::Q_PEOPLE_COULD_NOT_REFRESH_INVITE_LINKS)),
                        )
                        .child(ghost_text_button(
                            "invite-links-retry-load",
                            tr(keys::Q_PEOPLE_RETRY),
                            cx.listener(move |this, _, _, cx| {
                                this.refresh_invite_links(chat_id, cx);
                            }),
                        )),
                );
            }
            Some(InviteLinkFetch::NeedsOwnId | InviteLinkFetch::Loading(_)) => {
                section = section.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(gpui_kit::component::spinner::Spinner::new().small())
                        .child(tr(keys::Q_PEOPLE_LOADING_INVITE_LINKS)),
                );
            }
            Some(InviteLinkFetch::Failed(message)) => {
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
                                .text_color(cx.theme().muted_foreground)
                                .child(message),
                        )
                        .child(ghost_text_button(
                            "invite-links-retry",
                            tr(keys::Q_PEOPLE_RETRY),
                            cx.listener(move |this, _, _, cx| {
                                this.refresh_invite_links(chat_id, cx);
                            }),
                        )),
                );
            }
            Some(InviteLinkFetch::Loaded(list)) => {
                if list.links.is_empty() {
                    section = section.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PEOPLE_NO_INVITE_LINKS)),
                    );
                } else {
                    for (index, link) in list.links.into_iter().enumerate() {
                        section = section.child(self.invite_link_row(chat_id, index, link, cx));
                    }
                }
            }
        }
        if let Some(counts) = self.invite_link_counts_block(chat_id, cx) {
            section = section.child(counts);
        }
        section = section.child(self.revoked_invite_links_block(chat_id, cx));
        Some(section.into_any_element())
    }

    /// One invite link of `invite_links_section`: name, uses and expiry,
    /// the link, its price and pending requests, then its actions. A
    /// method of its own, so the section's frame does not also hold every
    /// builder of a row (docs/decisions/main-thread-stack.md).
    fn invite_link_row(
        &self,
        chat_id: ChatId,
        index: usize,
        link: quill::telegram::envelope::ParsedChatInviteLink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = if !link.name.is_empty() {
            link.name.clone()
        } else if link.is_primary {
            tr(keys::Q_PEOPLE_PRIMARY_LINK).into()
        } else {
            tr(keys::CREATE_GROUP_INVITE_LINK).into()
        };
        let uses = if link.member_limit > 0 {
            tr_with(
                keys::Q_PEOPLE_USES,
                &[
                    ("member_count", &link.member_count.to_string()),
                    ("member_limit", &link.member_limit.to_string()),
                ],
            )
        } else {
            format!("{} uses", link.member_count)
        };
        let expiry = Self::invite_link_expiry(link.expiration_date);
        let copy_link = link.invite_link.clone();
        let revoke_link = link.invite_link.clone();
        let details_link = link.invite_link.clone();
        let editable = !link.is_primary && !link.is_revoked;
        let edit_link = link.clone();
        let joined_count = link.member_count;
        let subscription = link.subscription_pricing.clone();
        let members_block = self.invite_link_members_block(chat_id, &link.invite_link, cx);
        let requests_block = self.link_requests_block(chat_id, &link.invite_link, cx);
        let requests_link = link.invite_link.clone();
        let qr_link = link.invite_link.clone();
        let pending_requests = link.pending_join_request_count;
        let mut row = div()
            .id(("invite-link-row", index as u64))
            .flex()
            .flex_col()
            .w_full()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .gap_1()
                    .child(div().flex_1().text_sm().child(name))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{uses} · {expiry}")),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(link.invite_link),
            );
        if let Some(pricing) = &subscription {
            row = row.child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(super::invite_admin_ui::subscription_price_label(pricing)),
            );
        }
        if link.pending_join_request_count > 0 {
            row = row.child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!(
                        "{} pending requests",
                        link.pending_join_request_count
                    )),
            );
        }
        row = row.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(ghost_text_button(
                    format!("invite-link-copy-{index}"),
                    tr(keys::GROUP_INVITE_CONTEXT_COPY),
                    cx.listener(move |this, _, _, cx| {
                        this.copy_invite_link(&copy_link, cx);
                    }),
                ))
                .when(joined_count > 0, |actions| {
                    actions.child(ghost_text_button(
                        format!("invite-link-joined-{index}"),
                        tr_with(
                            keys::Q_PEOPLE_JOINED,
                            &[("joined_count", &joined_count.to_string())],
                        ),
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_invite_link_details(chat_id, &details_link, cx);
                        }),
                    ))
                })
                .when(pending_requests > 0, |actions| {
                    actions.child(ghost_text_button(
                        format!("invite-link-requests-{index}"),
                        super::invite_admin_more_ui::requests_button_label(pending_requests),
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_link_requests(chat_id, &requests_link, cx);
                        }),
                    ))
                })
                .child(ghost_text_button(
                    format!("invite-link-qr-{index}"),
                    tr(keys::GROUP_INVITE_CONTEXT_QR),
                    cx.listener(move |this, _, _, cx| {
                        this.open_invite_link_qr(&qr_link, cx);
                    }),
                ))
                .when(editable, |actions| {
                    actions.child(ghost_text_button(
                        format!("invite-link-edit-{index}"),
                        tr(keys::GROUP_INVITE_CONTEXT_EDIT),
                        cx.listener(move |this, _, window, cx| {
                            this.open_invite_link_box(chat_id, Some(&edit_link), window, cx);
                        }),
                    ))
                })
                .child(ghost_text_button(
                    format!("invite-link-revoke-{index}"),
                    tr(keys::GROUP_INVITE_CONTEXT_REVOKE),
                    cx.listener(move |this, _, _, cx| {
                        this.revoke_invite_link(chat_id, &revoke_link, cx);
                    }),
                )),
        );
        if let Some(block) = members_block {
            row = row.child(block);
        }
        if let Some(block) = requests_block {
            row = row.child(block);
        }
        row.into_any_element()
    }

    /// Phase D3a: join-request section. Approve/Decline per request;
    /// shows the requester's name (falls back to "User <id>") and bio.
    pub(in crate::ui) fn join_requests_section(
        &self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let can_manage = self
            .session()
            .is_some_and(|session| session.chat_can_invite_users(chat_id));
        if !can_manage {
            return None;
        }
        let fetch = self
            .session()
            .and_then(|session| session.groups.join_requests.get(&chat_id.0))
            .cloned();
        let pending_count = match &fetch {
            Some(JoinRequestFetch::Loaded(list)) => list.total_count,
            _ => self
                .session()
                .and_then(|session| {
                    session
                        .groups
                        .pending_join_request_counts
                        .get(&chat_id.0)
                        .copied()
                })
                .unwrap_or(0),
        };
        let mut header = div().flex().items_center().w_full().gap_1().child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(tr(keys::Q_PEOPLE_JOIN_REQUESTS)),
        );
        if pending_count > 0 {
            header = header.child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(pending_count.to_string()),
            );
        }
        header = header.child(div().flex_1()).child(ghost_icon_button(
            "join-requests-refresh",
            gpui_kit::assets::IconName::RotateCcw,
            tr(keys::Q_PEOPLE_REFRESH),
            cx.listener(move |this, _, _, cx| {
                this.refresh_join_requests(chat_id, cx);
            }),
        ));
        let mut section = div().flex().flex_col().w_full().gap_1().child(header);
        match fetch {
            None => {
                // Never asked (the rights arrived after the panel opened):
                // say so, with a way to ask.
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
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(keys::Q_CHAT_COULD_NOT_LOAD_JOIN_REQUESTS)),
                        )
                        .child(ghost_text_button(
                            "join-requests-retry-load",
                            tr(keys::Q_PEOPLE_RETRY),
                            cx.listener(move |this, _, _, cx| {
                                this.refresh_join_requests(chat_id, cx);
                            }),
                        )),
                );
            }
            Some(JoinRequestFetch::Loading { .. }) => {
                section = section.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(gpui_kit::component::spinner::Spinner::new().small())
                        .child(tr(keys::Q_PEOPLE_LOADING_JOIN_REQUESTS)),
                );
            }
            Some(JoinRequestFetch::Failed(message)) => {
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
                                .text_color(cx.theme().muted_foreground)
                                .child(message),
                        )
                        .child(ghost_text_button(
                            "join-requests-retry",
                            tr(keys::Q_PEOPLE_RETRY),
                            cx.listener(move |this, _, _, cx| {
                                this.refresh_join_requests(chat_id, cx);
                            }),
                        )),
                );
            }
            Some(JoinRequestFetch::Loaded(list)) => {
                if list.requests.is_empty() {
                    section = section.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PEOPLE_NO_PENDING_JOIN_REQUESTS)),
                    );
                } else {
                    for request in list.requests {
                        let user_id = request.user_id;
                        let name = self
                            .session()
                            .and_then(|session| session.user(user_id))
                            .map(|user| {
                                format!("{} {}", user.first_name, user.last_name)
                                    .trim()
                                    .to_owned()
                            })
                            .filter(|name| !name.is_empty())
                            .unwrap_or_else(|| {
                                tr_with(keys::Q_PEOPLE_USER, &[("user_id", &user_id.to_string())])
                            });
                        let mut details = div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap_1()
                            .child(div().text_sm().child(name));
                        if !request.bio.is_empty() {
                            details = details.child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(request.bio),
                            );
                        }
                        section = section.child(
                            div()
                                .id(("join-request-row", user_id as u64))
                                .flex()
                                .items_center()
                                .w_full()
                                .gap_1()
                                .child(details)
                                .child(ghost_text_button(
                                    format!("join-request-approve-{user_id}"),
                                    tr(keys::Q_PEOPLE_APPROVE),
                                    cx.listener(move |this, _, _, cx| {
                                        this.process_join_request(chat_id, user_id, true, cx);
                                    }),
                                ))
                                .child(ghost_text_button(
                                    format!("join-request-decline-{user_id}"),
                                    tr(keys::Q_PEOPLE_DECLINE),
                                    cx.listener(move |this, _, _, cx| {
                                        this.process_join_request(chat_id, user_id, false, cx);
                                    }),
                                )),
                        );
                    }
                }
            }
        }
        Some(section.into_any_element())
    }
}
