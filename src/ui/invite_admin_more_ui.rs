//! Invite-link admin, part two: another admin's links, one link's pending
//! join requests, and the link QR code (tdesktop `edit_peer_invite_links.cpp`
//! "Links created by other admins", `edit_peer_invite_link.cpp` requests
//! list and QR box).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::local_time::{civil_local, day_label, now_unix};
use quill::state::{InviteLinkFetch, InviteLinkList};

/// "requested to join October 6" for a pending request row.
pub(crate) fn link_request_label(date: i32) -> String {
    if date <= 0 {
        return tr(keys::Q_OPS_REQUESTED_TO_JOIN).into();
    }
    let at = civil_local(i64::from(date));
    let now = civil_local(now_unix());
    tr_with(
        keys::Q_OPS_REQUESTED_TO_JOIN_2,
        &[("day_label", &(day_label(&at, &now)).to_string())],
    )
}

/// "3 pending" style count for the Requests button.
pub(crate) fn requests_button_label(count: i32) -> String {
    tr_with(keys::Q_OPS_REQUESTS, &[("count", &count.to_string())])
}

/// Uses line of a link row: "4 uses" or "4/10 uses".
pub(crate) fn link_uses_label(member_count: i32, member_limit: i32) -> String {
    if member_limit > 0 {
        tr_with(
            keys::Q_OPS_USES,
            &[
                ("member_count", &member_count.to_string()),
                ("member_limit", &member_limit.to_string()),
            ],
        )
    } else {
        format!("{member_count} uses")
    }
}

impl QuillApp {
    pub(super) fn open_admin_links(&mut self, chat_id: ChatId, admin: i64, cx: &mut Context<Self>) {
        self.screen.connection.set_note_for(
            &self.screen.windows,
            match self.live.as_mut() {
                Some(live) => match live.driver.open_admin_invite_links(chat_id, admin) {
                    Ok(Some(_)) => StatusNote::default(),
                    // Only the owner may list another administrator's links.
                    Ok(None) => StatusNote::info(tr(keys::Q_OPS_COULD_NOT_LOAD_INVITE_LINKS)),
                    Err(_) => StatusNote::error(tr(keys::Q_OPS_COULD_NOT_LOAD_INVITE_LINKS)),
                },
                None => StatusNote::info(tr(keys::Q_OPS_INVITE_LINKS_NEED_A_LIVE)),
            },
        );
        cx.notify();
    }

    /// The pages the Invite Links section opened in the session (another
    /// admin's links, a link's join requests and members) go: the Group
    /// Settings box that opened them closed or moved to another chat
    /// (`set_group_settings_dialog`), or the account leaves the screen.
    /// They are one value (`InvitePages`), so nothing is left to clear by
    /// hand. A late answer finds no page and is dropped.
    pub(super) fn drop_invite_link_pages(&mut self) {
        if let Some(session) = self.session_mut() {
            session.groups.invite_pages.clear();
            session.groups.revoked_invite_links.clear();
        }
    }

    fn close_admin_links(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            live.driver.close_admin_invite_links(chat_id);
        } else if let Some(session) = self.demo_session.as_mut() {
            session.groups.invite_pages.close_admin_links(chat_id.0);
        }
        cx.notify();
    }

    fn confirm_delete_admin_revoked(
        &mut self,
        chat_id: ChatId,
        admin: i64,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The alert acts for the account and the admin it was opened for:
        // after a switch (the screen is gone) pressing Delete does nothing.
        let app = self.screen_app(cx);
        window.open_alert_dialog(cx, move |alert, _, _| {
            let app = app.clone();
            alert
                .title(tr_with(
                    keys::Q_OPS_DELETE_REVOKED_LINKS_BY,
                    &[("name", &name.to_string())],
                ))
                .description(tr(keys::Q_OPS_THIS_CANT_BE_UNDONE))
                .ok_text(tr(keys::GROUP_INVITE_CONTEXT_DELETE))
                .cancel_text(tr(keys::CANCEL))
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let _ = app.update(cx, |this, cx| {
                        this.screen.connection.set_note_for(
                            &this.screen.windows,
                            match this.live.as_mut() {
                                Some(live) => {
                                    match live.driver.delete_all_revoked_admin_links(chat_id, admin)
                                    {
                                        Ok(Some(_)) => {
                                            StatusNote::info(tr(keys::Q_OPS_DELETING_REVOKED_LINKS))
                                        }
                                        Ok(None) => StatusNote::info(tr(
                                            keys::Q_PEOPLE_REQUEST_ALREADY_IN_FLIGHT,
                                        )),
                                        Err(_) => StatusNote::error(tr(
                                            keys::Q_OPS_COULD_NOT_DELETE_REVOKED_LINKS,
                                        )),
                                    }
                                }
                                None => StatusNote::info(tr(keys::Q_OPS_INVITE_LINKS_NEED_A_LIVE)),
                            },
                        );
                        cx.notify();
                    });
                    true
                })
        });
    }

    fn admin_link_rows(
        &self,
        id: &'static str,
        list: &InviteLinkList,
        empty: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let mut rows = div().flex().flex_col().w_full().gap_1();
        if list.links.is_empty() {
            return rows.child(div().text_xs().text_color(muted).child(empty));
        }
        for (index, link) in list.links.iter().enumerate() {
            let copy = link.invite_link.clone();
            let name = if link.name.is_empty() {
                link.invite_link.clone()
            } else {
                link.name.clone()
            };
            rows = rows.child(
                div()
                    .id((id, index as u64))
                    .flex()
                    .items_center()
                    .w_full()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(name))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(link_uses_label(link.member_count, link.member_limit)),
                            ),
                    )
                    .child(
                        Button::new((id, 1000 + index as u64))
                            .label(tr(keys::GROUP_INVITE_CONTEXT_COPY))
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_invite_link(&copy, cx);
                            })),
                    ),
            );
        }
        rows
    }

    /// Another admin's active and revoked links, shown in place of the
    /// per-admin counts while open.
    pub(super) fn admin_links_block(
        &self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self
            .session()?
            .groups
            .invite_pages
            .admin_links(chat_id.0)?
            .clone();
        let admin = state.creator_user_id;
        let name = self.contact_display_name(admin);
        let muted = cx.theme().muted_foreground;
        let mut block = div().flex().flex_col().w_full().gap_1().pt_1().child(
            div()
                .flex()
                .items_center()
                .w_full()
                .gap_1()
                .child(
                    Button::new("admin-links-back")
                        .icon(gpui_kit::assets::IconName::ChevronLeft)
                        .ghost()
                        .xsmall()
                        .tooltip(tr(keys::Q_OPS_BACK))
                        .accessibility_label(tr(keys::Q_OPS_BACK))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_admin_links(chat_id, cx);
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(tr_with(
                            keys::Q_OPS_LINKS_BY,
                            &[("name", &name.to_string())],
                        )),
                ),
        );
        block = match &state.active {
            InviteLinkFetch::NeedsOwnId | InviteLinkFetch::Loading(_) => {
                block.child(super::invite_admin_ui::loading_row(muted))
            }
            InviteLinkFetch::Failed(message) => {
                block.child(div().text_xs().text_color(muted).child(message.clone()))
            }
            InviteLinkFetch::Loaded(list) => block.child(self.admin_link_rows(
                "admin-link",
                list,
                tr(keys::Q_OPS_NO_ACTIVE_LINKS),
                cx,
            )),
        };
        if let InviteLinkFetch::Loaded(list) = &state.revoked
            && !list.links.is_empty()
        {
            block = block
                .child(
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .gap_1()
                        .pt_1()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(muted)
                                .child(tr(keys::GROUP_INVITE_REVOKED_TITLE)),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new("admin-links-delete-revoked")
                                .label(tr(keys::GROUP_INVITE_CONTEXT_DELETE_ALL))
                                .ghost()
                                .small()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let name = this.contact_display_name(admin);
                                    this.confirm_delete_admin_revoked(
                                        chat_id, admin, name, window, cx,
                                    );
                                })),
                        ),
                )
                .child(self.admin_link_rows("admin-revoked-link", list, "", cx));
        }
        Some(block.into_any_element())
    }

    /// Open or close the pending-request list of one link.
    pub(super) fn toggle_link_requests(
        &mut self,
        chat_id: ChatId,
        invite_link: &str,
        cx: &mut Context<Self>,
    ) {
        let open = self
            .session()
            .and_then(|s| s.groups.invite_pages.join_requests(chat_id.0))
            .is_some_and(|state| state.invite_link == invite_link);
        if let Some(live) = self.live.as_mut() {
            if open {
                live.driver.close_link_join_requests(chat_id);
            } else if !live
                .driver
                .open_link_join_requests(chat_id, invite_link)
                .is_ok_and(|sent| sent.is_some())
            {
                self.set_note(StatusNote::error(tr(
                    keys::Q_CHAT_COULD_NOT_LOAD_JOIN_REQUESTS,
                )));
            }
        } else if open && let Some(session) = self.demo_session.as_mut() {
            session.groups.invite_pages.close_join_requests(chat_id.0);
        }
        cx.notify();
    }

    fn process_link_requests(&mut self, chat_id: ChatId, approve: bool, cx: &mut Context<Self>) {
        self.screen.connection.set_note_for(
            &self.screen.windows,
            match self.live.as_mut() {
                Some(live) => match live.driver.process_link_join_requests(chat_id, approve) {
                    Ok(Some(_)) => StatusNote::default(),
                    Ok(None) => StatusNote::info(tr(keys::Q_PEOPLE_REQUEST_ALREADY_IN_FLIGHT)),
                    Err(_) => StatusNote::error(tr(keys::Q_OPS_COULD_NOT_PROCESS_JOIN_REQUESTS)),
                },
                None => StatusNote::info(tr(keys::Q_OPS_JOIN_REQUESTS_NEED_A_LIVE)),
            },
        );
        cx.notify();
    }

    fn load_more_link_requests(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.load_more_link_join_requests(chat_id);
        }
        cx.notify();
    }

    /// The pending requests of `invite_link`, under its row while open.
    pub(super) fn link_requests_block(
        &self,
        chat_id: ChatId,
        invite_link: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self
            .session()?
            .groups
            .invite_pages
            .join_requests(chat_id.0)
            .filter(|state| state.invite_link == invite_link)?
            .clone();
        let muted = cx.theme().muted_foreground;
        let mut block = div()
            .id(format!("link-requests-{}", invite_link.len()))
            .flex()
            .flex_col()
            .w_full()
            .gap_1()
            .pl_2();
        if state.requests.is_empty() && state.loading() {
            return Some(
                block
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(tr(keys::Q_OPS_LOADING)),
                    )
                    .into_any_element(),
            );
        }
        if state.requests.is_empty() {
            return Some(
                block
                    .child(
                        div().text_xs().text_color(muted).child(
                            state
                                .error()
                                .map(str::to_string)
                                .unwrap_or_else(|| tr(keys::Q_OPS_NO_PENDING_REQUESTS).into()),
                        ),
                    )
                    .into_any_element(),
            );
        }
        block = block.child(
            div()
                .flex()
                .items_center()
                .w_full()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(format!("{} pending", state.total_count)),
                )
                .child(
                    Button::new("link-requests-approve-all")
                        .label(tr(keys::Q_OPS_ADD_ALL))
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.process_link_requests(chat_id, true, cx);
                        })),
                )
                .child(
                    Button::new("link-requests-dismiss-all")
                        .label(tr(keys::Q_OPS_DISMISS_ALL))
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.process_link_requests(chat_id, false, cx);
                        })),
                ),
        );
        for request in &state.requests {
            let uid = request.user_id;
            block = block.child(
                div()
                    .id(("link-request", uid as u64))
                    .flex()
                    .items_center()
                    .w_full()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .truncate()
                                    .child(self.contact_display_name(uid)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(link_request_label(request.date)),
                            ),
                    )
                    .child(
                        Button::new(("link-request-add", uid as u64))
                            .label(tr(keys::PARTICIPANT_INVITE))
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.process_join_request(chat_id, uid, true, cx);
                            })),
                    )
                    .child(
                        Button::new(("link-request-dismiss", uid as u64))
                            .label(tr(keys::Q_OPS_DISMISS))
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.process_join_request(chat_id, uid, false, cx);
                            })),
                    ),
            );
        }
        if let Some(error) = state.error().map(str::to_string) {
            block = block.child(div().text_xs().text_color(muted).child(error));
        }
        if state.loading() {
            block = block.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr(keys::Q_OPS_LOADING)),
            );
        } else if (state.requests.len() as i32) < state.total_count {
            block = block.child(
                Button::new("link-requests-more")
                    .label(tr(keys::CHANNELS_YOUR_MORE))
                    .ghost()
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.load_more_link_requests(chat_id, cx);
                    })),
            );
        }
        Some(block.into_any_element())
    }

    /// A link's QR code in the QR box (tdesktop `InviteLinkQrBox`).
    pub(super) fn open_invite_link_qr(&mut self, invite_link: &str, cx: &mut Context<Self>) {
        self.open_custom_qr_box(
            invite_link.to_owned(),
            keys::GROUP_INVITE_QR_TITLE,
            Some(keys::GROUP_INVITE_QR_ABOUT),
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{link_request_label, link_uses_label, requests_button_label};

    #[test]
    fn labels_read_like_telegram() {
        assert_eq!(link_request_label(0), "requested to join");
        assert!(link_request_label(1_700_000_000).starts_with("requested to join "));
        assert_eq!(requests_button_label(3), "Requests (3)");
        assert_eq!(link_uses_label(4, 0), "4 uses");
        assert_eq!(link_uses_label(4, 10), "4/10 uses");
    }
}
