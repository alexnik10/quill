//! Community removed/banned members UI (TDLib 1.8.72
//! `getCommunityBannedMembers` and `toggleCommunityMemberIsBanned` with
//! `is_banned: false`): search field, paginated scroll list, "Banned by
//! ... on ..." subtitle, and Unban button.
#![deny(clippy::indexing_slicing)]

use super::boxes::once;
use super::*;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::scroll_load::{load_due, loading_row, scrolled_near_end, watch_scroll};
use crate::ui::shell::{DialogKind, QuillShell};
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::{Input, InputEvent};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use quill::local_time::{civil_local, full_stamp};
use quill::state::CommunitiesPurpose;
use quill::telegram::envelope::{MessageSender, ParsedCommunityBannedMember};

const BOX_WIDTH: f32 = 420.;

/// Format `"Banned by {user} on {date}"` for a banned member row.
pub(crate) fn banned_by_subtitle(by_name: Option<&str>, ban_date: i32) -> Option<String> {
    let by = by_name?;
    if ban_date <= 0 {
        return Some(tr_with(
            keys::CHANNEL_BANNED_STATUS_REMOVED_BY,
            &[("user", by)],
        ));
    }
    let date = full_stamp(&civil_local(i64::from(ban_date)));
    Some(tr_with(
        keys::Q_COMMUNITY_BANNED_BY_ON,
        &[("user", by), ("date", &date)],
    ))
}

impl QuillApp {
    /// Open the community removed/banned members list and fetch its first page.
    pub(in crate::ui) fn open_community_banned_members(
        &mut self,
        community_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut()
            && let Err(err) = live
                .driver
                .fetch_community_banned_members(community_id, "", false)
        {
            self.set_note(StatusNote::error(user_error(&err)));
        }
        self.admin.community.flow.banned_view.reset(community_id);
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder(tr(keys::Q_COMMUNITY_SEARCH_BANNED)));
        let typed = cx.subscribe(&search, move |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                this.search_community_banned_members(community_id, &query, cx);
            }
        });
        self.show_community_box(
            CommunityBox::Banned {
                community_id,
                search,
                _typed: typed,
            },
            cx,
        );
    }

    fn search_community_banned_members(
        &mut self,
        community_id: i64,
        query: &str,
        cx: &mut Context<Self>,
    ) {
        let _ = self
            .admin
            .community
            .flow
            .banned_view
            .of(community_id, query);
        if let Some(live) = self.live.as_mut()
            && let Err(err) = live
                .driver
                .fetch_community_banned_members(community_id, query, false)
        {
            self.set_note(StatusNote::error(user_error(&err)));
        }
        cx.notify();
    }

    fn community_banned_more(&mut self, cx: &mut Context<Self>, scrolled: bool) {
        let Some(CommunityBox::Banned {
            community_id,
            search,
            ..
        }) = &self.admin.community.flow.open
        else {
            return;
        };
        let community_id = *community_id;
        let query = search.read(cx).value().to_string();
        let Some(state) = self
            .session()
            .and_then(|s| s.communities.banned_members(community_id))
            .filter(|state| state.query == query)
        else {
            return;
        };
        let loaded = state.list.data().map_or(0, |list| list.members.len());
        let has_more = state.list.data().is_some_and(|list| list.has_more())
            && (scrolled || state.list.error().is_none());
        let loading = state.list.is_loading();
        let view = self
            .admin
            .community
            .flow
            .banned_view
            .of(community_id, &query);
        if !load_due(scrolled_near_end(&view.scroll), has_more, loading)
            || !view.asked.allow(loaded, scrolled)
        {
            return;
        }
        if let Some(live) = self.live.as_mut()
            && let Err(err) = live
                .driver
                .fetch_community_banned_members(community_id, &query, true)
        {
            self.set_note(StatusNote::error(user_error(&err)));
        }
        cx.notify();
    }

    fn unban_community_member_click(
        &mut self,
        community_id: i64,
        member: CommunityMember,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let sent = live.driver.unban_community_member(community_id, member);
            self.community_step_went(Some(community_id), sent);
        }
        cx.notify();
    }

    fn community_banned_row(
        &self,
        community_id: i64,
        entry: &ParsedCommunityBannedMember,
        unbanning: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let member = CommunityMember::from(entry.member);
        let name = self.community_member_name(member);
        let by_name = (entry.banned_by_user_id != 0)
            .then(|| self.community_member_name(CommunityMember::User(entry.banned_by_user_id)));
        let subtitle = banned_by_subtitle(by_name.as_deref(), entry.ban_date);
        let avatar = match entry.member {
            MessageSender::User { user_id } => self.community_user_avatar(user_id, &name, 36.),
            MessageSender::Chat { chat_id } => self.community_chat_avatar(chat_id, &name, 36.),
        };
        let row_key = match entry.member {
            MessageSender::User { user_id } => format!("u-{user_id}"),
            MessageSender::Chat { chat_id } => format!("c-{chat_id}"),
        };
        let muted = cx.theme().muted_foreground;
        div()
            .id(SharedString::from(format!(
                "community-banned-row-{row_key}"
            )))
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_1p5()
            .rounded_md()
            .child(avatar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().font_semibold().truncate().child(name))
                    .when_some(subtitle, |col, subtitle| {
                        col.child(div().text_xs().text_color(muted).truncate().child(subtitle))
                    }),
            )
            .child(
                Button::new(SharedString::from(format!(
                    "community-banned-unban-{row_key}"
                )))
                .label(tr(keys::Q_COMMUNITY_UNBAN))
                .outline()
                .small()
                .loading(unbanning)
                .disabled(unbanning)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.unban_community_member_click(community_id, member, cx);
                })),
            )
            .into_any_element()
    }

    fn build_community_banned_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::CommunityBanned, |this, _, cx| {
                this.flush_and_close_community_box(cx)
            });
        app.update(cx, |this, cx| {
            let dialog = dialog.overlay(true).w(px(BOX_WIDTH));
            let Some(CommunityBox::Banned {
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

            let state = this
                .session()
                .and_then(|s| s.communities.banned_members(community_id))
                .filter(|state| state.query == query);
            let members: Vec<ParsedCommunityBannedMember> = state
                .and_then(|s| s.list.data())
                .map(|list| list.members.clone())
                .unwrap_or_default();
            let loading = state.is_some_and(|s| s.list.is_loading());
            let error = state.and_then(|s| s.list.error()).map(str::to_owned);
            let muted = cx.theme().muted_foreground;

            let mut list = div()
                .id("community-banned-list")
                .flex()
                .flex_col()
                .gap_1()
                .max_h(px(340.))
                .overflow_y_scroll()
                .scrollbar_for(
                    &this
                        .admin
                        .community
                        .flow
                        .banned_view
                        .of(community_id, &query)
                        .scroll,
                );

            for entry in &members {
                let member = CommunityMember::from(entry.member);
                let unbanning = this.session().is_some_and(|s| {
                    s.communities.sent.any(|(cid, purpose)| {
                        *cid == community_id
                            && matches!(
                                purpose,
                                CommunitiesPurpose::ToggleMemberBanned {
                                    member: m,
                                    is_banned: false,
                                } if *m == member
                            )
                    })
                });
                list = list.child(this.community_banned_row(community_id, entry, unbanning, cx));
            }

            if loading && members.is_empty() {
                list = list.child(
                    div()
                        .py_4()
                        .flex()
                        .justify_center()
                        .child(gpui_kit::component::spinner::Spinner::new()),
                );
            } else if loading && !members.is_empty() {
                list = list.child(loading_row("community-banned-loading", cx));
            } else if let Some(error) = error {
                let retry_query = query.clone();
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .py_4()
                        .child(div().text_sm().text_color(cx.theme().danger).child(error))
                        .child(
                            Button::new("community-banned-retry")
                                .label(tr(keys::Q_PEOPLE_RETRY))
                                .outline()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.search_community_banned_members(
                                        community_id,
                                        &retry_query,
                                        cx,
                                    );
                                })),
                        ),
                );
            } else if members.is_empty() {
                list = list.child(
                    div()
                        .py_4()
                        .text_sm()
                        .text_color(muted)
                        .child(tr(keys::COMMUNITY_REMOVED_LIST_ABOUT)),
                );
            }

            let list = list.on_scroll(watch_scroll(cx, Self::community_banned_more));
            let body = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Input::new(&search).cleanable(true))
                .child(list);

            let footer = div().flex().justify_end().child(
                Button::new("community-banned-close")
                    .label(tr(keys::CLOSE))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.flush_and_close_community_box(cx);
                    })),
            );

            dialog
                .title(crate::ui::shell::dialog_title(tr(keys::REMOVED_LIST_TITLE)))
                .content(once(body.into_any_element()))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

crate::ui::shell::register_dialogs! {
    /// Community removed/banned members list.
    CommunityBanned => DialogSpec::new(
        5424,
        |app| matches!(app.admin.community.flow.open, Some(CommunityBox::Banned { .. })),
        QuillApp::build_community_banned_dialog,
    )
    .close(|app, _, cx| app.flush_and_close_community_box(cx)),
}
