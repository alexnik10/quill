//! Methods moved out of `groups.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::chrome::bars::{BarLine, in_field_place};
use crate::ui::status_note::StatusNote;
use gpui_kit::component::checkbox::Checkbox;
use quill::clear_history::{DeleteChatTarget, Revoke};
use quill::lang::{keys, tr, tr_with};

/// The width of each side of the channel bar around its action.
const CHANNEL_BAR_SIDE: f32 = 96.;

impl QuillApp {
    /// kit Phase 2 (redo): group confirm hosted in a kit `Dialog` via
    /// `window.open_dialog`. Esc / backdrop / ✕ clear state via `on_close`.
    pub(in crate::ui) fn build_group_confirm_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::GroupConfirm, |this, _, cx| {
                this.close_group_confirm(cx);
            });
        app.update(cx, |this, cx| {
            let dialog = dialog.overlay(true);
            let Some(dialog_state) = this.admin.group_confirm_dialog.as_ref() else {
                return dialog
                    .title(crate::ui::shell::dialog_title(tr(
                        keys::SETTINGS_CLOUD_LOGIN_EMAIL_CONFIRM,
                    )))
                    .on_close(on_close);
            };
            let (title, message, confirm_label, checkbox): (
                String,
                String,
                String,
                Option<(String, bool)>,
            ) = match dialog_state.action {
                GroupConfirmAction::DeleteChat { chat_id } => {
                    let is_channel = this
                        .session()
                        .and_then(|session| session.chats.get(&chat_id.0))
                        .is_some_and(|chat| chat.is_channel());
                    (
                        if is_channel {
                            tr(keys::PROFILE_DELETE_CHANNEL)
                        } else {
                            tr(keys::PROFILE_DELETE_GROUP)
                        }
                        .to_string(),
                        if is_channel {
                            tr(keys::SURE_DELETE_CHANNEL)
                        } else {
                            tr(keys::SURE_DELETE_GROUP)
                        }
                        .to_string(),
                        tr(keys::BOX_DELETE).to_string(),
                        None,
                    )
                }
                GroupConfirmAction::RemoveFromList { chat_id, revoke } => {
                    let chat = this.session().and_then(|s| s.chats.get(&chat_id.0));
                    match chat {
                        Some(chat) => {
                            let plan = this.delete_chat_plan_for(chat);
                            let saved =
                                this.session().is_some_and(|s| s.is_saved_messages(chat.id));
                            let target = plan.map(|p| p.target).unwrap_or(if saved {
                                DeleteChatTarget::SavedMessages
                            } else if matches!(
                                chat.kind,
                                quill::telegram::envelope::ChatKind::BasicGroup { .. }
                            ) {
                                DeleteChatTarget::BasicGroup
                            } else {
                                DeleteChatTarget::Private
                            });
                            let choose = plan.is_some_and(|p| p.revoke == Revoke::Choose);
                            let effective = plan.is_some_and(|p| p.effective_revoke(revoke));
                            match target {
                                DeleteChatTarget::SavedMessages => (
                                    tr(keys::SAVED_MESSAGES).to_string(),
                                    tr(keys::SURE_DELETE_SAVED_MESSAGES).to_string(),
                                    tr(keys::BOX_DELETE).to_string(),
                                    None,
                                ),
                                DeleteChatTarget::BasicGroup => (
                                    tr(keys::PROFILE_CLEAR_AND_EXIT).to_string(),
                                    tr_with(
                                        keys::SURE_DELETE_AND_EXIT,
                                        &[("group", chat.title.as_str())],
                                    ),
                                    tr(if effective {
                                        keys::BOX_DELETE
                                    } else {
                                        keys::BOX_LEAVE
                                    })
                                    .to_string(),
                                    choose.then(|| {
                                        (tr(keys::DELETE_FOR_EVERYONE_CHECK).to_string(), revoke)
                                    }),
                                ),
                                _ => (
                                    tr(keys::PROFILE_DELETE_CONVERSATION).to_string(),
                                    tr_with(
                                        keys::SURE_DELETE_HISTORY,
                                        &[("contact", chat.title.as_str())],
                                    ),
                                    tr(keys::BOX_DELETE).to_string(),
                                    choose.then(|| (this.delete_chat_checkbox_label(chat), revoke)),
                                ),
                            }
                        }
                        None => (
                            tr(keys::Q_PEOPLE_DELETE_CHAT).to_string(),
                            tr(keys::Q_PEOPLE_DELETE_THIS_CHAT_AND_ITS).to_string(),
                            tr(keys::BOX_DELETE).to_string(),
                            None,
                        ),
                    }
                }
                GroupConfirmAction::BlockUser { block, .. } => {
                    if block {
                        (
                            tr(keys::PROFILE_BLOCK_USER).to_string(),
                            tr(keys::Q_PEOPLE_BLOCK_THIS_USER_THEY_WONT).to_string(),
                            tr(keys::BLOCKED_LIST_CONFIRM_OK).to_string(),
                            None,
                        )
                    } else {
                        (
                            tr(keys::PROFILE_UNBLOCK_USER).to_string(),
                            tr(keys::Q_PEOPLE_UNBLOCK_THIS_USER).to_string(),
                            tr(keys::Q_PEOPLE_UNBLOCK).to_string(),
                            None,
                        )
                    }
                }
                GroupConfirmAction::RemoveSelectedChats { ref ids, revoke } => {
                    let revocable: Vec<_> = this
                        .session()
                        .map(|s| {
                            ids.iter()
                                .filter_map(|id| s.chats.get(&id.0))
                                .filter(|chat| {
                                    this.delete_chat_plan_for(chat).is_some_and(|p| {
                                        p.target == DeleteChatTarget::Private
                                            && p.revoke == Revoke::Choose
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let checkbox = revocable.first().map(|first| {
                        let label = if ids.len() == 1 {
                            this.delete_chat_checkbox_label(first)
                        } else {
                            tr(keys::DELETE_FOR_EVERYONE_CHECK).to_string()
                        };
                        (label, revoke)
                    });
                    (
                        tr(keys::Q_PEOPLE_DELETE_CHATS).to_string(),
                        tr(keys::Q_PEOPLE_DELETE_THE_SELECTED_CHATS_AND).to_string(),
                        tr(keys::BOX_DELETE).to_string(),
                        checkbox,
                    )
                }
                GroupConfirmAction::LeaveChat { chat_id, revoke } => {
                    let chat = this.session().and_then(|s| s.chats.get(&chat_id.0));
                    match chat {
                        Some(chat) => {
                            let is_channel = chat.is_channel();
                            let plan = this.delete_chat_plan_for(chat);
                            let choose = plan.is_some_and(|p| p.revoke == Revoke::Choose);
                            let effective = plan.is_some_and(|p| p.effective_revoke(revoke));
                            (
                                tr(if is_channel {
                                    keys::PROFILE_LEAVE_CHANNEL
                                } else {
                                    keys::PROFILE_LEAVE_GROUP
                                })
                                .to_string(),
                                tr(if is_channel {
                                    keys::SURE_LEAVE_CHANNEL
                                } else {
                                    keys::SURE_LEAVE_GROUP
                                })
                                .to_string(),
                                tr(if effective {
                                    keys::BOX_DELETE
                                } else {
                                    keys::BOX_LEAVE
                                })
                                .to_string(),
                                choose.then(|| {
                                    (tr(keys::DELETE_FOR_EVERYONE_CHECK).to_string(), revoke)
                                }),
                            )
                        }
                        None => (
                            tr(keys::Q_PEOPLE_LEAVE_CHAT).to_string(),
                            tr(keys::Q_PEOPLE_LEAVE_THIS_CHAT_YOU_CAN).to_string(),
                            tr(keys::Q_PEOPLE_LEAVE).to_string(),
                            None,
                        ),
                    }
                }
                GroupConfirmAction::BroadcastIntro { .. } => (
                    tr(keys::Q_PEOPLE_BROADCAST_GROUPS).to_string(),
                    quill::admin_extras::broadcast_features_text(),
                    tr(keys::Q_PEOPLE_CONVERT).to_string(),
                    None,
                ),
                GroupConfirmAction::BroadcastUpgrade { .. } => (
                    tr(keys::Q_PEOPLE_ARE_YOU_SURE).to_string(),
                    quill::admin_extras::BROADCAST_WARNING.to_string(),
                    tr(keys::Q_PEOPLE_CONVERT).to_string(),
                    None,
                ),
                GroupConfirmAction::RestartBot { .. } => (
                    tr(keys::Q_PEOPLE_RESTART_BOT).to_string(),
                    tr(keys::Q_PEOPLE_CLEAR_THIS_BOTS_CHAT_HISTORY).to_string(),
                    tr(keys::Q_PEOPLE_RESTART).to_string(),
                    None,
                ),
                GroupConfirmAction::BlockContact { user_id, block } => {
                    let name = this.contact_display_name(user_id);
                    if block {
                        (
                            tr(keys::PROFILE_BLOCK_USER).to_string(),
                            tr_with(
                                keys::Q_PEOPLE_ARE_YOU_SURE_YOU_WANT_2,
                                &[("name", &name.to_string())],
                            ),
                            tr(keys::BLOCKED_LIST_CONFIRM_OK).to_string(),
                            None,
                        )
                    } else {
                        (
                            tr(keys::PROFILE_UNBLOCK_USER).to_string(),
                            tr_with(keys::Q_PEOPLE_UNBLOCK_2, &[("name", &name.to_string())]),
                            tr(keys::Q_PEOPLE_UNBLOCK).to_string(),
                            None,
                        )
                    }
                }
                GroupConfirmAction::DeleteContact { user_id } => {
                    let name = this.contact_display_name(user_id);
                    (
                        tr(keys::INFO_DELETE_CONTACT).to_string(),
                        tr_with(
                            keys::Q_PEOPLE_DELETE_FROM_CONTACTS,
                            &[("name", &name.to_string())],
                        ),
                        tr(keys::GROUP_INVITE_CONTEXT_DELETE).to_string(),
                        None,
                    )
                }
                GroupConfirmAction::DeleteSyncedContacts => (
                    tr(keys::Q_PEOPLE_DELETE_SYNCED_CONTACTS).to_string(),
                    tr(keys::Q_PEOPLE_THIS_WILL_REMOVE_YOUR_CONTACTS).to_string(),
                    tr(keys::GROUP_INVITE_CONTEXT_DELETE).to_string(),
                    None,
                ),
                GroupConfirmAction::DeleteForumTopic {
                    chat_id,
                    forum_topic_id,
                } => {
                    let name = this
                        .session()
                        .and_then(|s| {
                            s.threads.forum_topics.get(&chat_id.0).and_then(|topics| {
                                topics
                                    .iter()
                                    .find(|t| t.forum_topic_id == forum_topic_id)
                                    .map(|t| t.name.clone())
                            })
                        })
                        .unwrap_or_else(|| tr(keys::Q_PEOPLE_THIS_TOPIC).to_string());
                    (
                        tr(keys::Q_PEOPLE_DELETE_TOPIC).to_string(),
                        tr_with(
                            keys::Q_PEOPLE_DELETE_AND_ALL_ITS_MESSAGES,
                            &[("name", &name.to_string())],
                        ),
                        tr(keys::GROUP_INVITE_CONTEXT_DELETE).to_string(),
                        None,
                    )
                }
                GroupConfirmAction::DeleteSavedSublist { topic_id } => {
                    let name = this
                        .session()
                        .and_then(|s| {
                            s.threads
                                .saved
                                .topics
                                .get(&topic_id)
                                .map(|topic| s.saved_topic_title(topic))
                        })
                        .unwrap_or_else(|| tr(keys::Q_PEOPLE_THIS_CHAT).to_string());
                    (
                        tr(keys::Q_PEOPLE_DELETE_CHAT).to_string(),
                        tr_with(
                            keys::Q_LEFTOVERS_DELETE_SAVED_FROM_SURE,
                            &[("name", &name.to_string())],
                        ),
                        tr(keys::GROUP_INVITE_CONTEXT_DELETE).to_string(),
                        None,
                    )
                }
                GroupConfirmAction::RemoveSavedGif { .. } => (
                    tr(keys::Q_PEOPLE_REMOVE_SAVED_GIF).to_string(),
                    tr(keys::Q_PEOPLE_REMOVE_THIS_GIF_FROM_YOUR).to_string(),
                    tr(keys::BOX_REMOVE).to_string(),
                    None,
                ),
                GroupConfirmAction::RemoveEmojiSet { .. } => (
                    tr(keys::Q_PEOPLE_REMOVE_EMOJI_PACK).to_string(),
                    tr(keys::Q_PEOPLE_REMOVE_THIS_EMOJI_PACK_YOU).to_string(),
                    tr(keys::BOX_REMOVE).to_string(),
                    None,
                ),
                GroupConfirmAction::RemoveMember { chat_id, user_id } => {
                    let name = this.contact_display_name(user_id);
                    let key = if this.group_flavor(chat_id)
                        == Some(quill::moderation::GroupFlavor::Channel)
                    {
                        keys::Q_PEOPLE_REMOVE_FROM_THE_CHANNEL
                    } else {
                        keys::Q_PEOPLE_REMOVE_FROM_THE_GROUP
                    };
                    (
                        tr(keys::Q_PEOPLE_REMOVE_MEMBER).to_string(),
                        tr_with(key, &[("name", &name.to_string())]),
                        tr(keys::BOX_REMOVE).to_string(),
                        None,
                    )
                }
                GroupConfirmAction::DiscardGroupEdit(_) => (
                    tr(keys::STORY_DISCARD_TITLE).to_string(),
                    tr(keys::STORY_DISCARD_TEXT).to_string(),
                    tr(keys::STORY_DISCARD_BUTTON).to_string(),
                    None,
                ),
                GroupConfirmAction::ClearPaymentInfo => (
                    tr(keys::Q_PEOPLE_CLEAR_SAVED_PAYMENT_INFO).to_string(),
                    tr(keys::Q_PEOPLE_DELETE_THE_SHIPPING_INFO_AND).to_string(),
                    tr(keys::Q_PEOPLE_CLEAR).to_string(),
                    None,
                ),
                GroupConfirmAction::DeleteCommunity { community_id } => {
                    let name = this
                        .session()
                        .and_then(|s| s.groups.communities.get(&community_id))
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| tr(keys::Q_PEOPLE_THIS_COMMUNITY).to_string());
                    (
                        tr(keys::Q_PEOPLE_DELETE_COMMUNITY).to_string(),
                        tr_with(
                            keys::Q_LEFTOVERS_DELETE_COMMUNITY_SURE,
                            &[("name", &name.to_string())],
                        ),
                        tr(keys::GROUP_INVITE_CONTEXT_DELETE).to_string(),
                        None,
                    )
                }
            };
            let destructive = matches!(
                dialog_state.action,
                GroupConfirmAction::DeleteChat { .. }
                    | GroupConfirmAction::LeaveChat { .. }
                    | GroupConfirmAction::RemoveFromList { .. }
                    | GroupConfirmAction::RemoveSelectedChats { .. }
                    | GroupConfirmAction::DeleteContact { .. }
                    | GroupConfirmAction::BlockUser { block: true, .. }
                    | GroupConfirmAction::BlockContact { block: true, .. }
                    | GroupConfirmAction::DeleteSyncedContacts
                    | GroupConfirmAction::ClearPaymentInfo
                    | GroupConfirmAction::RemoveSavedGif { .. }
                    | GroupConfirmAction::DeleteForumTopic { .. }
                    | GroupConfirmAction::DeleteSavedSublist { .. }
                    | GroupConfirmAction::RemoveEmojiSet { .. }
                    | GroupConfirmAction::DeleteCommunity { .. }
                    | GroupConfirmAction::RemoveMember { .. }
                    | GroupConfirmAction::DiscardGroupEdit(_)
            );
            let body = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_sm().whitespace_normal().child(message))
                .when_some(checkbox, |body, (label, checked)| {
                    body.child(
                        Checkbox::new("delete-chat-revoke")
                            .checked(checked)
                            .label(label)
                            .on_click(cx.listener(|this, &on, _, cx| {
                                this.set_group_confirm_revoke(on, cx);
                            })),
                    )
                })
                .into_any_element();
            let footer = div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("g1-confirm-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_group_confirm(cx);
                            this.close_kit_dialog_if_done(DialogKind::GroupConfirm, window, cx);
                        })),
                )
                .child(
                    Button::new("g1-confirm-submit")
                        .label(confirm_label)
                        .when(destructive, |button| button.danger())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.submit_group_confirm(window, cx);
                            this.close_kit_dialog_if_done(DialogKind::GroupConfirm, window, cx);
                        })),
                );
            dialog
                .title(crate::ui::shell::dialog_title(title))
                .content(crate::ui::shell::one_shot_dialog_content(
                    body.into_any_element(),
                ))
                .footer(footer)
                .on_close(on_close)
        })
    }

    /// Join/leave footer for an open broadcast channel (Phase 2.3). Admins
    /// with posting rights see the composer; the footer keeps the leave
    /// affordance and notes the posting state. Non-admins keep the 2.2
    /// behavior (composer hidden).
    pub(in crate::ui) fn channel_footer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session()?;
        if !session.chats.get(&session.open_chat_id()?.0)?.is_channel() {
            return None;
        }
        self.channel_footer_body(cx)
    }

    /// `channel_footer` past its cheap check. A debug build reserves this
    /// builder's whole frame on entry, so frames that show nothing skip
    /// it (docs/decisions/main-thread-stack.md).
    /// The outer function repeats this body's first check; keep the two in step.
    #[inline(never)]
    fn channel_footer_body(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session()?;
        let open = session.open_chat_id()?;
        let chat = session.chats.get(&open.0)?;
        if !chat.is_channel() {
            return None;
        }
        let status = chat.member_status();
        let muted = session.effective_muted(chat);
        let m = self.shape();
        let footer = div()
            .px_3()
            .map(|this| in_field_place(this, &m))
            .map(|this| self.bar_frame(this, BarLine::Over, cx))
            .flex()
            .items_center()
            .justify_center()
            .gap_3();
        // tdesktop's channel bar: the action fills the bar between the
        // direct messages button on its left edge and Discuss on its right
        // (`HistoryWidget::setupDirectMessageButton`). The two sides are as
        // wide, so the action stays centred.
        let direct = session.chat_direct_messages_chat(open).map(|direct| {
            Button::new("channel-direct-messages")
                .icon(gpui_kit::assets::IconName::MessagesSquare)
                .ghost()
                .tooltip(tr(keys::PROFILE_DIRECT_MESSAGES))
                .accessibility_label(tr(keys::PROFILE_DIRECT_MESSAGES))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_listed_chat(direct, window, cx);
                }))
        });
        let bar = |action: AnyElement, right: Option<Button>| {
            let side = || div().w(px(CHANNEL_BAR_SIDE)).h_full().flex().items_center();
            div()
                .id("channel-bar")
                .test_support()
                .h(px(m.channel_bar_height))
                .map(|this| self.bar_frame(this, BarLine::Over, cx))
                .flex()
                .items_center()
                .child(side().pl_2().children(direct))
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(action),
                )
                .child(side().justify_end().pr_2().children(right))
        };
        match status {
            None => Some(
                footer
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PEOPLE_CHECKING_CHANNEL_MEMBERSHIP)),
                    )
                    .into_any_element(),
            ),
            // Not subscribed: Join Channel, plus Add to News when Newsfeed is shown.
            Some(ChannelMemberStatus::Left) => {
                let add_to_news = self.newsfeed_tab_visible().then(|| {
                    Button::new("channel-add-to-news")
                        .label(tr(keys::Q_NEWSFEED_ADD_TO_NEWS))
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_channel_hidden_from_chats(open, true, cx);
                        }))
                });
                Some(
                    bar(
                        crate::ui::chrome::bars::bottom_action(
                            Button::new("channel-join").label(tr(keys::PROFILE_JOIN_CHANNEL)),
                            &m,
                            cx.theme(),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.join_channel(open, cx);
                        }))
                        .into_any_element(),
                        add_to_news,
                    )
                    .into_any_element(),
                )
            }
            // Subscribers can't post: the bar mutes / unmutes the channel, or
            // offers Add to Chats when the channel is hidden in Newsfeed only.
            Some(ChannelMemberStatus::Member) => {
                let hidden_from_chats =
                    self.newsfeed_tab_visible() && session.chat_is_hidden_from_chat_lists(open);
                let discuss = session.discussion_chat_id(open).map(|discussion| {
                    Button::new("channel-discuss")
                        .label(tr(keys::Q_PEOPLE_DISCUSS))
                        .ghost()
                        .tooltip(tr(keys::Q_PEOPLE_OPEN_THE_DISCUSSION_GROUP))
                        .accessibility_label(tr(keys::Q_PEOPLE_DISCUSS))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_listed_chat(ChatId(discussion), window, cx);
                        }))
                });
                if hidden_from_chats {
                    let add_to_chats = crate::ui::chrome::bars::bottom_action(
                        Button::new("channel-add-to-chats")
                            .label(tr(keys::Q_NEWSFEED_ADD_TO_CHATS)),
                        &m,
                        cx.theme(),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_channel_hidden_from_chats(open, false, cx);
                    }));
                    return Some(bar(add_to_chats.into_any_element(), discuss).into_any_element());
                }
                let mute = Button::new("channel-mute-toggle")
                    .label(quill::chat_bottom_bar::BottomBar::MuteUnmute { muted }.label())
                    .ghost()
                    .size_full()
                    .rounded_none()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply_chat_mute(
                            open,
                            if muted {
                                0
                            } else {
                                quill::telegram::envelope::MUTE_FOREVER
                            },
                            cx,
                        );
                    }));
                Some(bar(mute.into_any_element(), discuss).into_any_element())
            }
            Some(ChannelMemberStatus::Administrator) => {
                let can_post = chat.channel_admin_can_post();
                let note = if can_post {
                    tr_with(
                        keys::Q_PEOPLE_POSTING_AS,
                        &[("title", &chat.title.to_string())],
                    )
                } else {
                    tr(keys::Q_PEOPLE_YOU_ARE_AN_ADMIN_BUT).to_string()
                };
                Some(
                    footer
                        .child(
                            Button::new("channel-leave")
                                .label(tr(keys::PROFILE_LEAVE_CHANNEL))
                                .ghost()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.leave_channel(open, cx);
                                })),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(note),
                        )
                        .into_any_element(),
                )
            }
            Some(ChannelMemberStatus::Creator) => Some(
                footer
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr_with(
                                keys::Q_PEOPLE_POSTING_AS,
                                &[("title", &chat.title.to_string())],
                            )),
                    )
                    .into_any_element(),
            ),
            Some(ChannelMemberStatus::Banned) => Some(
                footer
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PEOPLE_YOU_ARE_BANNED_FROM_THIS)),
                    )
                    .into_any_element(),
            ),
            Some(ChannelMemberStatus::Restricted) | Some(ChannelMemberStatus::Unknown) => Some(
                footer
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_PEOPLE_CHANNEL_MEMBERSHIP_IS_UNKNOWN)),
                    )
                    .into_any_element(),
            ),
        }
    }

    /// `joinChat` for the open public channel. Demo sessions flip the status
    /// locally (no live driver). Returns whether the join was sent (or done
    /// in a demo session), so a caller words its own note only then.
    pub(in crate::ui) fn join_channel(&mut self, chat_id: ChatId, cx: &mut Context<Self>) -> bool {
        let mut sent = false;
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.join_channel(chat_id);
            sent = result.is_ok();
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match result {
                    Ok(()) => StatusNote::silent(tr(keys::Q_PEOPLE_JOINING_CHANNEL)),
                    Err(_) => StatusNote::error(tr(keys::Q_PEOPLE_COULD_NOT_JOIN_CHANNEL)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            if let Some(chat) = session.chats.get_mut(&chat_id.0) {
                chat.set_member_status(ChannelMemberStatus::Member, None);
            }
            self.set_note(StatusNote::silent(tr(keys::Q_PEOPLE_JOINED_CHANNEL_DEMO)));
            sent = true;
        }
        cx.notify();
        sent
    }

    /// `leaveChat` for the open channel. Demo sessions flip the status locally.
    pub(in crate::ui) fn leave_channel(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.leave_channel(chat_id) {
                    Ok(_) => StatusNote::silent(self.leaving_line(chat_id)),
                    Err(_) => StatusNote::error(tr(keys::Q_PEOPLE_COULD_NOT_LEAVE_CHANNEL)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            if let Some(chat) = session.chats.get_mut(&chat_id.0) {
                chat.set_member_status(ChannelMemberStatus::Left, None);
            }
            self.set_note(StatusNote::silent(tr(keys::Q_PEOPLE_LEFT_CHANNEL_DEMO)));
        }
        cx.notify();
    }
}
