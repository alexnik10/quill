//! Member context menu in the member list: Mention, Search messages,
//! member tag, Promote / Edit admin rights, Restrict, Ban, Remove, and
//! Add to group / Delete on the Removed users list.
//! Mirrors tdesktop's `ParticipantsBoxController::rowContextMenu`
//! (`boxes/peers/edit_participants_box.cpp`) and `FillSenderUserpicMenu`
//! (`window/window_peer_menu.cpp`). What the menu offers comes from
//! [`quill::moderation::member_menu_actions`], which is unit tested.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::dialogs::{AdminDialog, AdminDialogKind, GroupConfirmAction, LeaveGroupEdit};
use super::shell::DialogKind;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use quill::earn::{EarnPanel, EarnPeer};
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::moderation::{
    GroupFlavor, MemberAction, MemberMenuContext, append_mention, member_menu_actions, mention_text,
};
use quill::telegram::envelope::{ChatKind, MessageSender, ParsedChatMember};
use std::rc::Rc;

/// A built menu body, shared by the row's right-click menu and its "more"
/// button.
pub(super) type MenuBuild =
    Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

/// tdesktop's wording for each item (`lng_context_*`, `lng_profile_kick`).
fn action_label(
    action: MemberAction,
    tag: &str,
    is_self: bool,
    flavor: GroupFlavor,
) -> &'static str {
    match action {
        MemberAction::Mention => tr(keys::Q_OPS_MENTION),
        MemberAction::SearchMessages => tr(keys::Q_OPS_SEARCH_MESSAGES),
        MemberAction::EditTag => match (is_self, tag.is_empty()) {
            (true, true) => tr(keys::Q_OPS_ADD_MY_TAG),
            (true, false) => tr(keys::Q_OPS_EDIT_MY_TAG),
            (false, true) => tr(keys::CONTEXT_ADD_MEMBER_TAG),
            (false, false) => tr(keys::CONTEXT_EDIT_MEMBER_TAG),
        },
        MemberAction::Promote => tr(keys::RIGHTS_PROMOTE_MEMBER),
        MemberAction::EditAdminRights => tr(keys::Q_OPS_EDIT_ADMIN_RIGHTS),
        MemberAction::Restrict => tr(keys::Q_OPS_RESTRICT_USER),
        MemberAction::Ban => tr(keys::Q_OPS_BAN),
        MemberAction::Remove => {
            if flavor == GroupFlavor::Channel {
                tr(keys::Q_OPS_REMOVE_FROM_CHANNEL)
            } else {
                tr(keys::RIGHTS_REMOVE_MEMBER)
            }
        }
        MemberAction::AddToGroup => tr(keys::CONTEXT_ADD_TO_GROUP),
        MemberAction::Unban => tr(keys::PROFILE_DELETE_REMOVED),
        MemberAction::Unrestrict => tr(keys::Q_OPS_UNRESTRICT),
    }
}

impl QuillApp {
    pub(super) fn group_flavor(&self, chat_id: ChatId) -> Option<GroupFlavor> {
        match self.session()?.chats.get(&chat_id.0)?.kind {
            ChatKind::BasicGroup { .. } => Some(GroupFlavor::BasicGroup),
            ChatKind::Supergroup {
                is_channel: true, ..
            } => Some(GroupFlavor::Channel),
            ChatKind::Supergroup { .. } => Some(GroupFlavor::Supergroup),
            _ => None,
        }
    }

    /// Everything the menu rules need about this member and the viewer.
    pub(super) fn member_menu_context(
        &self,
        chat_id: ChatId,
        member: &ParsedChatMember,
    ) -> Option<MemberMenuContext> {
        let session = self.session()?;
        let flavor = self.group_flavor(chat_id)?;
        let (target_is_user, user_id) = match member.member_id {
            MessageSender::User { user_id } => (true, user_id),
            MessageSender::Chat { .. } => (false, 0),
        };
        Some(MemberMenuContext {
            flavor,
            target_is_user,
            target_is_self: session.my_user_id == Some(user_id),
            target_status: member.status(),
            target_can_be_edited: member.can_be_edited(),
            viewer_can_promote: session.chat_can_manage_admins(chat_id),
            viewer_can_restrict: session.chat_can_restrict_members(chat_id),
            viewer_can_manage_tags: session.chat_can_manage_tags(chat_id),
            viewer_can_add: session.chat_can_add_members(chat_id),
            chat_is_open: session.open_chat_id() == Some(chat_id),
        })
    }

    /// The menu of one member row; `None` when nothing applies.
    pub(super) fn member_menu_build(
        &self,
        chat_id: ChatId,
        member: &ParsedChatMember,
        cx: &mut Context<Self>,
    ) -> Option<MenuBuild> {
        let MessageSender::User { user_id } = member.member_id else {
            return None;
        };
        let ctx = self.member_menu_context(chat_id, member)?;
        let actions = member_menu_actions(&ctx);
        if actions.is_empty() {
            return None;
        }
        let (tag, is_self, flavor) = (member.tag.clone(), ctx.target_is_self, ctx.flavor);
        let owner = cx.entity().downgrade();
        Some(Rc::new(move |mut menu, _, _| {
            let mut separated = false;
            for (index, action) in actions.iter().copied().enumerate() {
                // Info and tag items first, then a rule before the
                // admin tools (tdesktop groups them the same way).
                let admin_tool = matches!(
                    action,
                    MemberAction::Promote
                        | MemberAction::EditAdminRights
                        | MemberAction::Restrict
                        | MemberAction::Unrestrict
                        | MemberAction::Ban
                        | MemberAction::Remove
                        | MemberAction::AddToGroup
                        | MemberAction::Unban
                );
                if admin_tool && !separated && index > 0 {
                    menu = menu.separator();
                    separated = true;
                }
                let (owner, tag) = (owner.clone(), tag.clone());
                menu = menu.item(
                    PopupMenuItem::new(action_label(action, &tag, is_self, flavor)).on_click(
                        move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.run_member_action(chat_id, user_id, action, &tag, window, cx);
                            });
                        },
                    ),
                );
            }
            menu
        }))
    }

    /// Run one menu item. Tools that open a panel behind the member
    /// dialog close the dialog first.
    pub(super) fn run_member_action(
        &mut self,
        chat_id: ChatId,
        user_id: i64,
        action: MemberAction,
        tag: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            MemberAction::Mention => {
                self.leave_group_edit(LeaveGroupEdit::Mention { user_id }, window, cx);
            }
            MemberAction::SearchMessages => {
                self.leave_group_edit(LeaveGroupEdit::SearchMessages { user_id }, window, cx);
            }
            MemberAction::EditTag => {
                self.open_custom_title_dialog(chat_id, user_id, tag, window, cx)
            }
            MemberAction::Promote => {
                self.leave_member_dialog(window, cx);
                self.open_promote_picker(chat_id, window, cx);
                if let Some(AdminDialog {
                    kind: AdminDialogKind::Promote { selected_user, .. },
                    ..
                }) = self.admin.admin_dialog.as_mut()
                {
                    *selected_user = Some(user_id);
                }
            }
            MemberAction::EditAdminRights => {
                self.leave_member_dialog(window, cx);
                self.open_rights_editor(chat_id, user_id, cx);
            }
            MemberAction::Restrict => {
                self.open_restrict_dialog(chat_id, user_id, false, window, cx)
            }
            MemberAction::Ban => self.open_restrict_dialog(chat_id, user_id, true, window, cx),
            MemberAction::Remove => {
                self.open_group_confirm(GroupConfirmAction::RemoveMember { chat_id, user_id }, cx)
            }
            MemberAction::AddToGroup => self.add_removed_member(chat_id, user_id, cx),
            MemberAction::Unban => self.remove_from_banned(chat_id, user_id, cx),
            MemberAction::Unrestrict => self.unban_member(chat_id, user_id, cx),
        }
    }

    /// Close every management box, for an action that goes to the chat or a
    /// profile: "Edit group" or Permissions underneath would still cover it
    /// (tdesktop `Ui::hideLayer`).
    pub(super) fn leave_management_boxes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_member_dialog(window, cx);
        self.close_permissions_dialog(cx);
        self.close_group_settings_dialog(cx);
        self.close_group_edit_box(cx);
        for kind in [
            DialogKind::Permissions,
            DialogKind::GroupSettings,
            DialogKind::GroupEditBox,
        ] {
            self.close_kit_dialog_if_done(kind, window, cx);
        }
    }

    /// Take `then`, which closes "Edit group": unsaved changes are asked
    /// about first, never dropped without a word.
    pub(super) fn leave_group_edit(
        &mut self,
        then: LeaveGroupEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.group_edit_box_unsaved(cx) {
            self.open_group_confirm(GroupConfirmAction::DiscardGroupEdit(then), cx);
        } else {
            self.finish_leaving_group_edit(then, window, cx);
        }
    }

    pub(super) fn finish_leaving_group_edit(
        &mut self,
        then: LeaveGroupEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_management_boxes(window, cx);
        match then {
            LeaveGroupEdit::Mention { user_id } => self.mention_member(user_id, window, cx),
            LeaveGroupEdit::SearchMessages { user_id } => {
                self.search_messages_from(user_id, window, cx)
            }
            LeaveGroupEdit::Affiliate { chat_id } => self.open_earn(
                EarnPanel::Join {
                    peer: EarnPeer::Chat(chat_id.0),
                },
                window,
                cx,
            ),
            LeaveGroupEdit::Community { community_id } => self.open_info_panel_target(
                quill::state::InfoPanelTarget::Community(community_id),
                window,
                cx,
            ),
        }
    }

    /// A basic group that became a supergroup elsewhere is dead: its boxes
    /// close (tdesktop closes them on migration).
    pub(super) fn dead_group_boxes_upkeep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            return;
        };
        let dead = [
            self.admin.group_edit_box.as_ref().map(|edit| edit.chat_id),
            self.admin
                .member_dialog
                .as_ref()
                .map(|dialog| dialog.chat_id),
            self.admin
                .group_settings_dialog
                .as_ref()
                .map(|dialog| dialog.chat_id),
            self.admin
                .permissions_dialog
                .as_ref()
                .map(|dialog| dialog.chat_id),
            self.admin
                .admin_dialog
                .as_ref()
                .map(|dialog| dialog.chat_id),
        ]
        .into_iter()
        .flatten()
        .any(|chat| session.basic_group_is_deactivated(chat));
        if dead {
            self.close_admin_dialog(cx);
            self.leave_management_boxes(window, cx);
            cx.notify();
        }
    }

    /// The profile over the boxes is gone: they show again. When it led to
    /// another chat, boxes with nothing unsaved close instead of covering it.
    pub(super) fn boxes_under_profile_upkeep(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profile_modal_active() {
            return;
        }
        let Some(under) = self.admin.boxes_under_profile.take() else {
            return;
        };
        let selected = self.session().and_then(|session| session.open_chat_id());
        if selected != under.selected && !self.group_edit_box_unsaved(cx) {
            self.leave_management_boxes(window, cx);
        }
        cx.notify();
    }

    /// Close the member dialog so what the action opens is not hidden
    /// behind it.
    fn leave_member_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_member_dialog(cx);
        self.close_kit_dialog_if_done(DialogKind::Member, window, cx);
    }

    /// "Add to group" for a removed user (tdesktop `unkickParticipant`).
    fn add_removed_member(&mut self, chat_id: ChatId, user_id: i64, cx: &mut Context<Self>) {
        let (note, _) = self.add_members(chat_id, &[user_id]);
        // The member page is fetched again when the request answers
        // (the lists go `Stale`), not before the change applies.
        self.set_note(note);
        cx.notify();
    }

    /// "Delete" for a removed user (tdesktop `removeKicked`).
    fn remove_from_banned(&mut self, chat_id: ChatId, user_id: i64, cx: &mut Context<Self>) {
        let note = match self.live.as_mut() {
            Some(live) => match live.driver.remove_from_banned(chat_id, user_id) {
                Ok(Some(_)) => StatusNote::silent(tr(keys::Q_PEOPLE_MEMBER_UNBANNED)),
                Ok(None) | Err(_) => StatusNote::error(tr(keys::Q_PEOPLE_COULD_NOT_UNBAN_MEMBER)),
            },
            None => StatusNote::info(tr(keys::Q_PEOPLE_MEMBER_ACTIONS_NEED_A_LIVE)),
        };
        // The member page is fetched again when the request answers
        // (the lists go `Stale`), not before the change applies.
        self.set_note(note);
        cx.notify();
    }

    /// "Mention": `@username` (or a text mention) goes into the composer.
    fn mention_member(&mut self, user_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((username, name)) = self
            .session()
            .and_then(|s| s.user(user_id))
            .map(|user| (user.username.clone(), user.display_name()))
        else {
            self.set_note(StatusNote::error(tr(
                keys::Q_OPS_CANT_MENTION_THIS_MEMBER_YET,
            )));
            cx.notify();
            return;
        };
        let draft = self.composer_markup(cx);
        let next = append_mention(&draft, &mention_text(user_id, &username, &name));
        self.set_composer_markup(&next, window, cx);
        self.composer.update(cx, |input, cx| {
            let end = input.value().len();
            input.set_selected_range(end..end, cx);
            input.focus(window, cx);
        });
        let next = self.composer.read(cx).value().to_string();
        self.sync_composer_typing(&next);
        cx.notify();
    }

    /// "Search messages": open the in-chat search with this member as the
    /// sender filter (the same "From:" filter the search bar offers).
    fn search_messages_from(&mut self, user_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.open_chat_search_ui(window, cx);
        let open = self
            .session()
            .is_some_and(|s| s.search.chat_search.is_open());
        if open {
            self.chat_search_pick_sender(Some(MessageSender::User { user_id }), window, cx);
        }
    }
}
