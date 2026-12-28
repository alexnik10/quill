//! B7: group and channel admin toggles — which controls the viewer may
//! use (mirrors tdesktop's `edit_peer_info_box.cpp` / `edit_peer_type_box.cpp`
//! gates), the cached toggle values, and the follow-up steps that chain
//! after a basic group upgrade or a history change.
use super::*;
use crate::telegram::envelope::{ChatAvailableReactions, ReactionType};

/// A group with fewer members than the server's
/// `forum_upgrade_participants_min` can't turn topics on. This is tdesktop's
/// value while the app config has not told (`EnableForumMinMembers`,
/// `boxes/peers/edit_peer_info_box.cpp`). The server has the final say.
pub const DEFAULT_FORUM_MIN_MEMBERS: i32 = 200;

/// Which supergroup toggle a rollback restores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupToggle {
    JoinToSend,
    HistoryVisible,
    HiddenMembers,
    /// Channel owner: sponsored messages on or off.
    SponsoredMessages,
}

/// A step that runs once the request it waits for succeeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminFollowup {
    /// The basic group `old` was upgraded: turn topics on in the new
    /// supergroup (tdesktop `saveForum` migrates first).
    EnableTopicsAfterUpgrade { old: ChatId, tabs: bool },
    /// The basic group `old` was upgraded: set the history visibility.
    HistoryAfterUpgrade { old: ChatId, visible: bool },
    /// The basic group `old` was upgraded: save the permissions box into
    /// the supergroup (slow mode and boosters need one).
    PermissionsAfterUpgrade {
        old: ChatId,
        save: crate::permissions_box::PermissionsSave,
    },
    /// The group's history is now visible: link it to `channel`
    /// (TDLib: `toggleSupergroupIsAllHistoryAvailable` must come first).
    LinkAfterHistory { channel: ChatId, group: ChatId },
    /// The basic group `old` was upgraded: link the new supergroup to
    /// `channel` (tdesktop migrates first, `EditDiscussionLinkBox`).
    LinkAfterUpgrade { old: ChatId, channel: ChatId },
}

/// Why the Topics control can't be switched on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicsLock {
    /// Fewer than `Session::forum_min_members` members.
    TooFewMembers,
    /// The group is a channel's discussion group.
    LinkedDiscussion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopicsControl {
    pub enabled: bool,
    /// A basic group: it is upgraded to a supergroup first.
    pub needs_upgrade: bool,
    pub locked: Option<TopicsLock>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryControl {
    /// New members see the earlier messages.
    pub visible: bool,
    /// A basic group: it is upgraded to a supergroup first.
    pub needs_upgrade: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscussionControl {
    /// A channel: link, change or unlink its discussion group.
    Channel { linked: Option<ChatId> },
    /// A discussion group: unlink it from its channel.
    Group { channel: ChatId },
}

/// The controls of the group settings dialog the viewer may use. Anything
/// `None` / false is not shown at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GroupAdminControls {
    pub topics: Option<TopicsControl>,
    pub history: Option<HistoryControl>,
    /// Discussion group: members must join before they can write.
    pub join_to_send: bool,
    pub hide_members: bool,
    /// Channel owner: "Switch Off Ads" (tdesktop `info_channel_earn_list`).
    pub switch_off_ads: bool,
    pub protected_content: bool,
    pub discussion: Option<DiscussionControl>,
    pub reactions: bool,
    /// Offer the explicit "Upgrade to supergroup" action.
    pub upgrade: bool,
    /// Administrator of a supergroup or channel: boosts list and link.
    pub boosts: bool,
}

impl GroupAdminControls {
    /// Nothing for the settings dialog to show. Join-to-send and content
    /// protection are rights the Type box uses; the dialog doesn't show them.
    pub fn is_empty(&self) -> bool {
        Self {
            join_to_send: false,
            protected_content: false,
            ..*self
        } == Self::default()
    }
}

impl Session {
    /// The members a group needs before topics can be turned on.
    pub fn forum_min_members(&self) -> i32 {
        self.groups
            .forum_min_members
            .data()
            .copied()
            .unwrap_or(DEFAULT_FORUM_MIN_MEMBERS)
    }

    fn chat_member_total(&self, chat_id: ChatId) -> i32 {
        self.chats
            .get(&chat_id.0)
            .and_then(|chat| self.group_member_counts(chat))
            .map_or(0, |(members, _)| members)
    }

    /// `supergroup.join_to_send_messages` (false while unknown).
    pub fn chat_join_to_send(&self, chat_id: ChatId) -> bool {
        self.chat_supergroup(chat_id)
            .and_then(|id| self.groups.supergroup_join_to_send.get(&id).copied())
            .unwrap_or(false)
    }

    /// The channel's linked discussion group, or the discussion group's
    /// channel (`supergroupFullInfo.linked_chat_id`); `None` when unlinked
    /// or not fetched yet.
    pub fn chat_linked_chat(&self, chat_id: ChatId) -> Option<ChatId> {
        let id = self.chat_supergroup(chat_id)?;
        self.groups
            .supergroup_full_infos
            .get(&id)
            .map(|info| info.linked_chat_id)
            .filter(|linked| *linked != 0)
            .map(ChatId)
    }

    /// The channel's direct messages group (or, for that group, its
    /// channel) from `supergroupFullInfo.direct_messages_chat_id`; `None`
    /// when there is none or the full info isn't fetched yet.
    pub fn chat_direct_messages_chat(&self, chat_id: ChatId) -> Option<ChatId> {
        let id = self.chat_supergroup(chat_id)?;
        self.groups
            .supergroup_full_infos
            .get(&id)
            .map(|info| info.direct_messages_chat_id)
            .filter(|chat| *chat != 0)
            .map(ChatId)
    }

    pub(crate) fn set_direct_messages_chat(&mut self, supergroup_id: i64, chat_id: i64) {
        if let Some(info) = self.groups.supergroup_full_infos.get_mut(&supergroup_id) {
            info.direct_messages_chat_id = chat_id;
        }
    }

    /// The cached allowed-reactions setting; `None` until the chat arrives
    /// with one.
    pub fn chat_available_reactions(&self, chat_id: ChatId) -> Option<&ChatAvailableReactions> {
        self.chats_state.chat_available_reactions.get(&chat_id.0)
    }

    /// The emoji reactions a picker can offer: the server's active list
    /// when known, tdesktop's default row otherwise.
    pub fn reaction_picker_emoji(&self) -> Vec<String> {
        if self.stickers.active_reactions.is_empty() {
            crate::telegram::envelope::DEFAULT_EMOJI_REACTIONS
                .iter()
                .map(|emoji| (*emoji).to_string())
                .collect()
        } else {
            self.stickers.active_reactions.clone()
        }
    }

    /// Whether `chat_id` has a group-admin request in flight (the dialog
    /// disables its rows meanwhile).
    pub fn group_admin_busy(&self, chat_id: ChatId) -> bool {
        [
            RequestPurpose::ToggleSupergroupIsForum,
            RequestPurpose::ToggleSupergroupIsAllHistoryAvailable,
            RequestPurpose::ToggleSupergroupJoinToSendMessages,
            RequestPurpose::ToggleSupergroupHasHiddenMembers,
            RequestPurpose::ToggleSupergroupCanHaveSponsoredMessages,
            RequestPurpose::ToggleChatHasProtectedContent,
            RequestPurpose::SetChatAvailableReactions,
            RequestPurpose::SetChatDiscussionGroup,
            RequestPurpose::UpgradeBasicGroup,
            RequestPurpose::ToggleSupergroupUsername,
            RequestPurpose::ReorderSupergroupUsernames,
        ]
        .iter()
        .any(|purpose| self.requests.has_purpose_for_chat(*purpose, chat_id))
    }

    /// The controls of the group settings dialog for `chat_id`, following
    /// tdesktop's gates (`Controller::fillManageSection`,
    /// `ChannelData::canEditPreHistoryHidden`, the type box) and TDLib's
    /// documented rights. Deny by default: unknown rights hide a control.
    pub fn group_admin_controls(&self, chat_id: ChatId) -> GroupAdminControls {
        let Some(chat) = self.chats.get(&chat_id.0) else {
            return GroupAdminControls::default();
        };
        let owner = self.chat_is_owner(chat_id);
        let can_change_info = self.chat_can_change_info(chat_id);
        let mut controls = match chat.kind {
            ChatKind::BasicGroup { basic_group_id } => {
                // An upgraded group is deactivated: nothing to manage.
                if self.groups.basic_group_active.get(&basic_group_id) == Some(&false) {
                    return GroupAdminControls::default();
                }
                let too_few = self.chat_member_total(chat_id) < self.forum_min_members();
                GroupAdminControls {
                    // tdesktop `canEditForum` / `canEditPreHistoryHidden`:
                    // the creator; saving migrates the group first.
                    topics: owner.then_some(TopicsControl {
                        enabled: false,
                        needs_upgrade: true,
                        locked: too_few.then_some(TopicsLock::TooFewMembers),
                    }),
                    history: owner.then_some(HistoryControl {
                        visible: false,
                        needs_upgrade: true,
                    }),
                    protected_content: owner,
                    reactions: owner || can_change_info,
                    upgrade: owner,
                    ..GroupAdminControls::default()
                }
            }
            ChatKind::Supergroup {
                is_channel: true,
                supergroup_id,
            } => GroupAdminControls {
                // The flag is owner-only; wait for the full info so the
                // switch doesn't flash a wrong value.
                switch_off_ads: owner
                    && self
                        .groups
                        .supergroup_full_infos
                        .contains_key(&supergroup_id),
                protected_content: owner,
                reactions: can_change_info,
                discussion: can_change_info.then(|| DiscussionControl::Channel {
                    linked: self.chat_linked_chat(chat_id),
                }),
                ..GroupAdminControls::default()
            },
            ChatKind::Supergroup {
                supergroup_id,
                is_channel: false,
            } => {
                let broadcast = self.groups.supergroup(supergroup_id).is_broadcast_group;
                let full = self.groups.supergroup_full_infos.get(&supergroup_id);
                let linked = self.chat_linked_chat(chat_id);
                let is_forum = chat.is_forum_chat();
                let public = self
                    .groups
                    .supergroup_usernames
                    .get(&supergroup_id)
                    .is_some_and(|name| !name.is_empty());
                let can_restrict = self.chat_can_restrict_members(chat_id);
                let topics = (owner && !broadcast).then(|| TopicsControl {
                    enabled: is_forum,
                    needs_upgrade: false,
                    locked: if is_forum {
                        None
                    } else if linked.is_some() {
                        Some(TopicsLock::LinkedDiscussion)
                    } else if self.chat_member_total(chat_id) < self.forum_min_members() {
                        Some(TopicsLock::TooFewMembers)
                    } else {
                        None
                    },
                });
                // tdesktop hides the history row for public groups, groups
                // with a location, discussion groups and forums.
                let history = (!broadcast
                    && (owner || can_restrict)
                    && !public
                    && !is_forum
                    && linked.is_none())
                .then_some(full)
                .flatten()
                .map(|info| HistoryControl {
                    visible: info.admin.is_all_history_available,
                    needs_upgrade: false,
                });
                GroupAdminControls {
                    topics,
                    history,
                    join_to_send: !broadcast && linked.is_some() && can_restrict,
                    hide_members: full.is_some_and(|info| info.admin.can_hide_members),
                    protected_content: owner,
                    // TDLib: unlinking from the group side needs the pin
                    // right, which the cache doesn't track; owners only.
                    discussion: (owner && !broadcast)
                        .then_some(linked)
                        .flatten()
                        .map(|channel| DiscussionControl::Group { channel }),
                    reactions: can_change_info,
                    upgrade: false,
                    ..GroupAdminControls::default()
                }
            }
            _ => GroupAdminControls::default(),
        };
        controls.boosts = self.chat_can_view_boosts(chat_id);
        controls
    }

    /// Optimistically set a supergroup toggle; returns the previous value
    /// for the rollback.
    pub(crate) fn set_group_toggle(
        &mut self,
        supergroup_id: i64,
        toggle: GroupToggle,
        value: bool,
    ) -> Option<bool> {
        match toggle {
            GroupToggle::JoinToSend => self
                .groups
                .supergroup_join_to_send
                .insert(supergroup_id, value),
            GroupToggle::HistoryVisible => {
                let info = self.groups.supergroup_full_infos.get_mut(&supergroup_id)?;
                let previous = info.admin.is_all_history_available;
                info.admin.is_all_history_available = value;
                Some(previous)
            }
            GroupToggle::HiddenMembers => {
                let info = self.groups.supergroup_full_infos.get_mut(&supergroup_id)?;
                let previous = info.admin.has_hidden_members;
                info.admin.has_hidden_members = value;
                Some(previous)
            }
            GroupToggle::SponsoredMessages => {
                let info = self.groups.supergroup_full_infos.get_mut(&supergroup_id)?;
                let previous = info.admin.can_have_sponsored_messages;
                info.admin.can_have_sponsored_messages = value;
                Some(previous)
            }
        }
    }

    /// What `set_group_toggle` would return now: the toggle's current value.
    pub(crate) fn group_toggle_value(
        &self,
        supergroup_id: i64,
        toggle: GroupToggle,
    ) -> Option<bool> {
        let admin = || {
            self.groups
                .supergroup_full_infos
                .get(&supergroup_id)
                .map(|info| &info.admin)
        };
        match toggle {
            GroupToggle::JoinToSend => self
                .groups
                .supergroup_join_to_send
                .get(&supergroup_id)
                .copied(),
            GroupToggle::HistoryVisible => admin().map(|a| a.is_all_history_available),
            GroupToggle::HiddenMembers => admin().map(|a| a.has_hidden_members),
            GroupToggle::SponsoredMessages => admin().map(|a| a.can_have_sponsored_messages),
        }
    }

    /// Undo `set_group_toggle` after the server refused the change.
    pub(crate) fn restore_group_toggle(
        &mut self,
        supergroup_id: i64,
        toggle: GroupToggle,
        previous: Option<bool>,
    ) {
        match (toggle, previous) {
            (GroupToggle::JoinToSend, Some(flag)) => {
                self.groups
                    .supergroup_join_to_send
                    .insert(supergroup_id, flag);
            }
            (GroupToggle::JoinToSend, None) => {
                self.groups.supergroup_join_to_send.remove(&supergroup_id);
            }
            (GroupToggle::HistoryVisible, Some(flag)) => {
                if let Some(info) = self.groups.supergroup_full_infos.get_mut(&supergroup_id) {
                    info.admin.is_all_history_available = flag;
                }
            }
            (GroupToggle::HiddenMembers, Some(flag)) => {
                if let Some(info) = self.groups.supergroup_full_infos.get_mut(&supergroup_id) {
                    info.admin.has_hidden_members = flag;
                }
            }
            (GroupToggle::SponsoredMessages, Some(flag)) => {
                if let Some(info) = self.groups.supergroup_full_infos.get_mut(&supergroup_id) {
                    info.admin.can_have_sponsored_messages = flag;
                }
            }
            _ => {}
        }
    }

    /// Merge the admin flags of a `supergroupFullInfo` answer for a group
    /// whose full info the main apply path didn't store (it ignores
    /// unrelated purposes).
    pub(crate) fn merge_full_admin(
        &mut self,
        supergroup_id: i64,
        admin: crate::telegram::envelope::SupergroupFullAdmin,
    ) {
        if let Some(info) = self.groups.supergroup_full_infos.get_mut(&supergroup_id) {
            info.admin = admin;
        }
    }

    /// Queue a step that runs when request `request` succeeds.
    pub fn queue_admin_followup(&mut self, request: RequestId, followup: AdminFollowup) {
        self.groups.admin_followups.push((request, followup));
    }

    /// Take the step waiting for `request`, if any (success or not: a
    /// failed request must not leave it behind).
    pub fn take_admin_followup(&mut self, request: RequestId) -> Option<AdminFollowup> {
        let index = self
            .groups
            .admin_followups
            .iter()
            .position(|(id, _)| *id == request)?;
        Some(self.groups.admin_followups.remove(index).1)
    }

    /// A request that will never be answered (swept after its TTL, or
    /// settled with its account) takes its waiting steps with it and tells
    /// the person, as a refused request does.
    pub fn drop_admin_followups_of_lost(&mut self, request: RequestId) {
        let mut linking = None;
        while let Some(followup) = self.take_admin_followup(request) {
            let is_link = matches!(
                followup,
                AdminFollowup::LinkAfterHistory { .. } | AdminFollowup::LinkAfterUpgrade { .. }
            );
            linking = Some(linking.unwrap_or(false) || is_link);
        }
        if let Some(linking) = linking {
            self.chats_state
                .chat_action_error
                .push(admin_followup_failure_note(linking));
        }
    }

    /// Phase D3a: invite-link / join-request gate for a chat. The
    /// `ChatSummary` path covers channels (own membership probed via
    /// `getChatMember`); non-channel supergroups carry own admin rights
    /// on the `updateSupergroup` / `getSupergroup` status block instead.
    pub fn chat_can_invite_users(&self, chat_id: ChatId) -> bool {
        let Some(chat) = self.chats.get(&chat_id.0) else {
            return false;
        };
        if chat.can_invite_users() {
            return true;
        }
        // `updateSupergroup` / `updateBasicGroup` carry the viewer's own
        // status; the own-member record is not always fetched.
        match chat.kind {
            ChatKind::Supergroup { supergroup_id, .. } => {
                self.supergroup_own_status(supergroup_id) == Some(ChannelMemberStatus::Creator)
                    || self.supergroup_can_invite_users(supergroup_id)
            }
            ChatKind::BasicGroup { basic_group_id } => self
                .groups
                .basic_group_own
                .get(&basic_group_id)
                .is_some_and(|own| {
                    own.status == ChannelMemberStatus::Creator || own.can_invite_users
                }),
            _ => false,
        }
    }

    /// Whether `chat` is a basic group that was upgraded or deactivated.
    pub fn basic_group_is_deactivated(&self, chat: ChatId) -> bool {
        match self.chats.get(&chat.0).map(|chat| &chat.kind) {
            Some(ChatKind::BasicGroup { basic_group_id }) => {
                self.groups.basic_group_active.get(basic_group_id) == Some(&false)
            }
            _ => false,
        }
    }

    /// The supergroup chat a basic group became (recorded when
    /// `upgradeBasicGroupChatToSupergroupChat` answers).
    pub fn upgraded_chat_for(&self, old: ChatId) -> Option<ChatId> {
        self.chats_state
            .chat_upgrades
            .iter()
            .find(|(from, _)| *from == old.0)
            .map(|(_, to)| ChatId(*to))
    }

    /// Drain the finished upgrades (the UI opens the new chat).
    pub fn take_chat_upgrades(&mut self) -> Vec<(ChatId, ChatId)> {
        std::mem::take(&mut self.chats_state.chat_upgrades)
            .into_iter()
            .map(|(from, to)| (ChatId(from), ChatId(to)))
            .collect()
    }

    /// Whether `reactions` allows the emoji `emoji`.
    pub fn reaction_allowed(setting: &ChatAvailableReactions, emoji: &str) -> bool {
        match setting {
            ChatAvailableReactions::All { .. } => true,
            ChatAvailableReactions::Some { reactions, .. } => reactions
                .iter()
                .any(|reaction| reaction.emoji_text() == Some(emoji)),
        }
    }

    /// The setting with `emoji` switched in or out of a "some" list. An
    /// "all" setting turns into the explicit list first.
    pub fn toggled_reaction(
        current: Option<&ChatAvailableReactions>,
        picker: &[String],
        emoji: &str,
    ) -> ChatAvailableReactions {
        let max = current.map_or(
            crate::telegram::envelope::DEFAULT_MAX_REACTION_COUNT,
            ChatAvailableReactions::max_reaction_count,
        );
        let mut reactions: Vec<ReactionType> = match current {
            Some(ChatAvailableReactions::Some { reactions, .. }) => reactions.clone(),
            Some(ChatAvailableReactions::All { .. }) => {
                picker.iter().map(ReactionType::emoji).collect()
            }
            None => Vec::new(),
        };
        let target = ReactionType::emoji(emoji);
        if let Some(index) = reactions.iter().position(|r| *r == target) {
            reactions.remove(index);
        } else {
            reactions.push(target);
        }
        ChatAvailableReactions::Some {
            reactions,
            max_reaction_count: max,
        }
    }
}

/// The note shown when a waiting group-admin step could not run.
pub(crate) fn admin_followup_failure_note(linking: bool) -> String {
    if linking {
        "could not link the discussion group".to_string()
    } else {
        "the group was upgraded, but the setting could not be applied; \
         open the group settings to retry"
            .to_string()
    }
}
