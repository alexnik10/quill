//! The Edit box rows Quill has beyond tdesktop's list (hidden members,
//! anti-spam, topic management, the supergroup and broadcast upgrades,
//! ownership transfer), then the group's sticker and emoji packs and
//! Delete, which close tdesktop's list.
#![deny(clippy::indexing_slicing)]

use super::manage::{management_row, management_toggle_row};
use crate::ui::GroupConfirmAction;
use crate::ui::app::QuillApp;
use crate::ui::dialogs::{GroupSettingsAction, GroupSettingsView};
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName as I;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::{ChatId, RequestId};
use quill::lang::{keys, tr, tr_with};
use quill::state::{Submit, SubmitView};
use quill::telegram::envelope::ChatKind;

/// A pack change this box sent, until its request is answered (or fails).
#[derive(Clone, Copy, Default)]
enum PackAsk {
    #[default]
    Idle,
    Out(RequestId),
}

/// The sticker pack and emoji pack changes of one Edit box. A change is out
/// under its own request, so the buttons wait for that request and for no
/// other one of the chat.
#[derive(Clone, Copy, Default)]
pub(crate) struct PackChanges {
    sticker: PackAsk,
    emoji: PackAsk,
}

impl PackChanges {
    fn busy(&self, in_flight: impl Fn(RequestId) -> bool) -> bool {
        [self.sticker, self.emoji]
            .into_iter()
            .any(|ask| matches!(ask, PackAsk::Out(id) if in_flight(id)))
    }

    /// A change whose request is no longer pending (answered or failed)
    /// leaves; returns whether any did.
    pub(super) fn settle(&mut self, in_flight: impl Fn(RequestId) -> bool) -> bool {
        let mut changed = false;
        for ask in [&mut self.sticker, &mut self.emoji] {
            if matches!(*ask, PackAsk::Out(id) if !in_flight(id)) {
                *ask = PackAsk::Idle;
                changed = true;
            }
        }
        changed
    }

    fn sent(&mut self, custom: bool, request: RequestId) {
        let ask = PackAsk::Out(request);
        if custom {
            self.emoji = ask;
        } else {
            self.sticker = ask;
        }
    }
}

impl QuillApp {
    /// Whether one of this box's pack changes is still out.
    fn pack_change_busy(&self) -> bool {
        let Some(session) = self.session() else {
            return false;
        };
        self.admin
            .group_edit_box
            .as_ref()
            .is_some_and(|edit| edit.packs.busy(|id| session.requests.get(id).is_some()))
    }

    pub(super) fn quill_manage_rows(
        &self,
        chat_id: ChatId,
        is_channel: bool,
        is_basic_group: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let session = self.session();
        let controls = session
            .map(|s| s.group_admin_controls(chat_id))
            .unwrap_or_default();
        let is_owner = session.is_some_and(|s| s.chat_is_owner(chat_id));
        let supergroup = !is_channel && !is_basic_group;
        let mut section = div().flex().flex_col().w_full().gap_1();
        if controls.hide_members {
            let on = session
                .and_then(|s| {
                    s.chat_supergroup(chat_id)
                        .and_then(|id| s.supergroup_full_info(id))
                        .map(|info| info.admin.has_hidden_members)
                })
                .unwrap_or(false);
            let busy = session.is_some_and(|s| s.group_admin_busy(chat_id));
            section = section.child(self.settings_switch(
                chat_id,
                "b7-hide-members",
                I::EyeOff,
                tr(keys::Q_PEOPLE_HIDE_MEMBERS),
                on,
                busy,
                false,
                tr(keys::PROFILE_HIDE_PARTICIPANTS_ABOUT).into(),
                GroupSettingsAction::HiddenMembers(!on),
                cx,
            ));
        }
        if supergroup && session.is_some_and(|s| s.chat_can_toggle_anti_spam(chat_id)) {
            let enabled = self.anti_spam_enabled(chat_id);
            section = section.child(management_toggle_row(
                "g2-toggle-anti-spam",
                I::ShieldCheck,
                tr(keys::Q_PEOPLE_AGGRESSIVE_ANTI_SPAM),
                enabled,
                false,
                cx.listener(move |this, _, _, cx| {
                    let enabled = this.anti_spam_enabled(chat_id);
                    this.set_anti_spam(chat_id, !enabled, cx);
                }),
                cx,
            ));
        }
        if supergroup
            && session.is_some_and(|s| {
                s.chats
                    .get(&chat_id.0)
                    .is_some_and(|chat| chat.is_forum_chat())
                    && s.chat_can_manage_topics(chat_id)
            })
        {
            section = section.child(management_row(
                "g2-open-forum-manage",
                I::MessagesSquare,
                tr(keys::RIGHTS_GROUP_TOPICS),
                false,
                cx.listener(move |this, _, window, cx| {
                    this.open_forum_manage_dialog(chat_id, window, cx);
                }),
                cx,
            ));
        }
        if controls.upgrade {
            section = section.child(management_row(
                "b7-upgrade",
                I::ArrowUp,
                tr(keys::Q_PEOPLE_UPGRADE_TO_SUPERGROUP),
                false,
                cx.listener(move |this, _, _, cx| {
                    this.open_group_settings_view(
                        chat_id,
                        GroupSettingsView::ConfirmUpgrade(Submit::Editing),
                        cx,
                    );
                }),
                cx,
            ));
        }
        if supergroup && is_owner && !self.chat_is_broadcast(chat_id) {
            section = section
                .child(management_row(
                    "g1-broadcast-upgrade",
                    I::Megaphone,
                    tr(keys::RIGHTS_GIGAGROUP_CONVERT),
                    false,
                    cx.listener(move |this, _, _, cx| {
                        this.open_group_confirm(GroupConfirmAction::BroadcastIntro { chat_id }, cx);
                    }),
                    cx,
                ))
                .child(super::manage::divider_text(
                    quill::admin_extras::broadcast_about(),
                    cx,
                ));
        }
        if self.group_flavor(chat_id).is_some() && is_owner {
            section = section.child(management_row(
                "g1-transfer-ownership",
                I::Crown,
                if is_channel {
                    tr(keys::Q_PEOPLE_TRANSFER_CHANNEL_OWNERSHIP)
                } else {
                    tr(keys::RIGHTS_TRANSFER_GROUP)
                },
                false,
                cx.listener(move |this, _, window, cx| {
                    this.open_transfer_ownership(chat_id, window, cx);
                }),
                cx,
            ));
        }
        if let Some(community) = self.community_manage_section(chat_id.0, cx) {
            section = section.child(community);
        }
        if supergroup && session.is_some_and(|s| s.chat_can_set_sticker_set(chat_id)) {
            section = section.child(self.group_sticker_choices(chat_id, cx));
        }
        let can_delete = session
            .and_then(|s| s.chats.get(&chat_id.0))
            .is_some_and(|chat| chat.can_be_deleted_for_all_users);
        if can_delete {
            section = section.child(management_row(
                "g1-delete-chat",
                I::Trash,
                if is_channel {
                    tr(keys::PROFILE_DELETE_CHANNEL)
                } else {
                    tr(keys::PROFILE_DELETE_GROUP)
                },
                true,
                cx.listener(move |this, _, _, cx| {
                    this.open_group_confirm(GroupConfirmAction::DeleteChat { chat_id }, cx);
                }),
                cx,
            ));
        }
        section.into_any_element()
    }

    fn anti_spam_enabled(&self, chat_id: ChatId) -> bool {
        self.session()
            .and_then(|session| {
                let supergroup = session.chat_supergroup(chat_id)?;
                Some(session.groups.supergroup_anti_spam(supergroup).enabled)
            })
            .unwrap_or(false)
    }

    fn group_sticker_choices(&self, chat_id: ChatId, cx: &mut Context<Self>) -> AnyElement {
        let Some(session) = self.session() else {
            return div().into_any_element();
        };
        let info = session.chats.get(&chat_id.0).and_then(|c| match c.kind {
            ChatKind::Supergroup { supergroup_id, .. } => {
                session.supergroup_full_info(supergroup_id)
            }
            _ => None,
        });
        let busy = self.pack_change_busy();
        let loading = session.stickers.stickers.lists.installed.is_loading()
            || session.stickers.emoji.lists.installed.is_loading();
        let mut section = div().flex().flex_col().gap_1().child(
            Button::new("group-load-sticker-packs")
                .label(if loading {
                    tr(keys::Q_PEOPLE_LOADING_PACKS)
                } else {
                    tr(keys::Q_PEOPLE_LOAD_REFRESH_GROUP_PACKS)
                })
                .ghost()
                .disabled(loading)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(live) = this.live.as_mut()
                        && live.driver.load_group_sticker_choices(chat_id).is_err()
                    {
                        this.set_note(StatusNote::error(tr(
                            keys::Q_PEOPLE_COULD_NOT_LOAD_GROUP_PACKS,
                        )));
                    }
                    cx.notify();
                })),
        );
        if session.stickers.stickers.lists.installed.error().is_some()
            || session.stickers.emoji.lists.installed.error().is_some()
        {
            section = section.child(
                div()
                    .text_sm()
                    .child(tr(keys::Q_PEOPLE_COULD_NOT_LOAD_PACKS_RETRY)),
            );
        }
        for (custom, title, current, sets) in [
            (
                false,
                tr(keys::GROUP_STICKERS),
                info.map_or(0, |i| i.sticker_set_id),
                session.stickers.stickers.sets.as_slice(),
            ),
            (
                true,
                tr(keys::EMOJI_GROUP_BADGE),
                info.map_or(0, |i| i.custom_emoji_sticker_set_id),
                session.stickers.emoji.lists.installed.items(),
            ),
        ] {
            let current_label = if current == 0 {
                tr(keys::Q_PEOPLE_NONE).to_string()
            } else {
                sets.iter()
                    .find(|s| s.id == current)
                    .map(|s| s.title.clone())
                    .unwrap_or_else(|| {
                        tr_with(keys::Q_PEOPLE_PACK, &[("current", &current.to_string())])
                    })
            };
            let mut choices = div()
                .id(if custom {
                    "group-emoji-choices"
                } else {
                    "group-sticker-choices"
                })
                .flex()
                .flex_col()
                .gap_1()
                .max_h(px(160.))
                .overflow_y_scroll()
                .with_scrollbar()
                .child(div().text_sm().child(format!("{title}: {current_label}")));
            for (id, label) in std::iter::once((0, tr(keys::Q_PEOPLE_REMOVE_PACK).to_string()))
                .chain(sets.iter().map(|s| (s.id, s.title.clone())))
            {
                choices = choices.child(
                    Button::new(format!("group-pack-{custom}-{id}"))
                        .label(label)
                        .ghost()
                        .selected(id == current)
                        .disabled(busy || id == current)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.pack_change_busy() {
                                return;
                            }
                            if let Some(live) = this.live.as_mut() {
                                let result = if custom {
                                    live.driver
                                        .set_supergroup_custom_emoji_sticker_set(chat_id, id)
                                } else {
                                    live.driver.set_supergroup_sticker_set(chat_id, id)
                                };
                                if let (Ok(Some(request)), Some(edit)) =
                                    (&result, this.admin.group_edit_box.as_mut())
                                {
                                    edit.packs.sent(custom, *request);
                                }
                                this.set_note(match result {
                                    Ok(Some(_)) => StatusNote::silent(tr(
                                        keys::Q_PEOPLE_GROUP_PACK_CHANGE_REQUESTED,
                                    )),
                                    Ok(None) => StatusNote::info(tr(
                                        keys::Q_PEOPLE_GROUP_PACK_CHANGE_IS_UNAVAILABLE,
                                    )),
                                    Err(_) => StatusNote::error(tr(
                                        keys::Q_PEOPLE_COULD_NOT_CHANGE_GROUP_PACK,
                                    )),
                                });
                            }
                            cx.notify();
                        })),
                );
            }
            section = section.child(choices);
        }
        section.into_any_element()
    }
}

impl QuillApp {
    /// The Upgrade of the confirm page: the request goes out and the page
    /// waits for its answer (`settle_group_upgrade`), or says why it could
    /// not go out.
    pub(in crate::ui) fn submit_group_upgrade(&mut self, cx: &mut Context<Self>) {
        let requests = self.session().map(|session| &session.requests);
        let Some(dialog) = self.admin.group_settings_dialog.as_ref() else {
            return;
        };
        let GroupSettingsView::ConfirmUpgrade(submit) = &dialog.view else {
            return;
        };
        if submit.is_sending(requests) {
            return;
        }
        let chat_id = dialog.chat_id;
        let next = match self.live.as_mut() {
            Some(live) => match live.driver.upgrade_basic_group(chat_id) {
                Ok(Some(id)) => Submit::sent(vec![id]),
                Ok(None) => {
                    Submit::Failed(tr(keys::Q_PEOPLE_THAT_SETTING_ISNT_AVAILABLE_FOR).to_string())
                }
                Err(_) => {
                    Submit::Failed(tr(keys::Q_PEOPLE_COULDNT_SEND_THE_CHANGE_TRY).to_string())
                }
            },
            None => Submit::Failed(tr(keys::Q_PEOPLE_DEMO_MODE_THIS_NEEDS_A).to_string()),
        };
        if let Some(dialog) = self.admin.group_settings_dialog.as_mut() {
            dialog.view = GroupSettingsView::ConfirmUpgrade(next);
        }
        cx.notify();
    }

    /// The confirm page leaves Sending on the answer: it closes, or stays
    /// with TDLib's reason.
    pub(in crate::ui) fn settle_group_upgrade(&mut self, cx: &mut Context<Self>) {
        let requests = self.session().map(|session| &session.requests);
        let Some(view) = self
            .admin
            .group_settings_dialog
            .as_ref()
            .and_then(|dialog| match &dialog.view {
                GroupSettingsView::ConfirmUpgrade(submit) => Some(submit.view(requests)),
                _ => None,
            })
        else {
            return;
        };
        match view {
            SubmitView::Done => {
                self.set_group_settings_dialog(None);
                cx.notify();
            }
            SubmitView::Failed(reason) => {
                if let Some(GroupSettingsView::ConfirmUpgrade(submit)) = self
                    .admin
                    .group_settings_dialog
                    .as_mut()
                    .map(|dialog| &mut dialog.view)
                    && submit.keep_failure(reason)
                {
                    cx.notify();
                }
            }
            SubmitView::Editing | SubmitView::Sending => {}
        }
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests {
    use super::PackChanges;
    use quill::ids::RequestId;

    #[test]
    fn pack_buttons_wait_for_this_boxes_request_only() {
        let mut packs = PackChanges::default();
        assert!(
            !packs.busy(|_| true),
            "another request of the chat alone does not block"
        );
        packs.sent(false, RequestId(5));
        assert!(packs.busy(|id| id == RequestId(5)));
        assert!(
            !packs.busy(|_| false),
            "answered or refused: the buttons are free"
        );
        assert!(packs.settle(|_| false), "the gone request leaves");
        assert!(
            !packs.busy(|_| true),
            "and a later request of the chat does not bring it back"
        );
        assert!(!packs.settle(|_| false), "nothing left to settle");
        packs.sent(true, RequestId(6));
        assert!(packs.busy(|id| id == RequestId(6)));
    }
}
