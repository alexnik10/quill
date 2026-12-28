//! Failed requests for groups and channels: members, admin rights, invite links, join requests, boosts, communities.
use crate::state::*;

impl Session {
    /// Statistics panels of this supergroup's chats that waited for its
    /// full info end in the error the panel draws.
    fn fail_statistics_waiting_for(&mut self, supergroup_id: i64) {
        let chats: Vec<i64> = self
            .chats
            .values()
            .filter(|chat| {
                matches!(chat.kind, ChatKind::Supergroup { supergroup_id: id, .. } if id == supergroup_id)
            })
            .map(|chat| chat.id.0)
            .collect();
        for chat in chats {
            if let Some(fetch @ ChatStatisticsFetch::WaitingForInfo { .. }) =
                self.groups.chat_statistics.get_mut(&chat)
            {
                *fetch = ChatStatisticsFetch::Failed(
                    crate::lang::tr(crate::lang::keys::Q_MONEY_STATISTICS_INFO_FAILED).into(),
                );
            }
        }
    }

    /// Reacts to a failed groups request; called by
    /// [`Session::apply_error`] after the shared handling.
    pub(crate) fn apply_groups_error(
        &mut self,
        err: &TdError,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        if let Some(p) = pending
            && p.purpose == RequestPurpose::GetChatMember
            && let Some(chat_id) = p.chat_id
        {
            self.adopt_supergroup_status_for_chat(chat_id);
            // Not a member (or no access): there is no personal
            // restriction to find, and the probe must not repeat.
            if let Some(chat) = self.chats.get_mut(&chat_id.0) {
                chat.note_no_member_record();
            }
        }
        // Too many communities or public links open the limit box (tdesktop
        // `ChannelsLimitBox`, `PublicLinksLimitBox`).
        if matches!(
            pending.map(|p| p.purpose),
            Some(
                RequestPurpose::JoinChat
                    | RequestPurpose::SetSupergroupUsername
                    | RequestPurpose::Groups(GroupsPurpose::CreateSupergroupChannel { .. })
            )
        ) {
            self.note_premium_limit(err, pending);
        }
        // A step of a save that ran after an upgrade: no box is left to
        // show the refusals the arms below only record for one.
        if let Some(pending) = pending
            && self.groups.sent_after_upgrade.remove(&pending.id)
            && matches!(
                pending.purpose,
                RequestPurpose::SetChatTitle
                    | RequestPurpose::SetChatDescription
                    | RequestPurpose::SetSupergroupUsername
                    | RequestPurpose::SetChatPermissions
                    | RequestPurpose::SetChatSlowModeDelay
                    | RequestPurpose::ToggleSupergroupJoinByRequest
                    | RequestPurpose::ReorderSupergroupUsernames
                    | RequestPurpose::Groups(GroupsPurpose::GroupType(_))
            )
        {
            self.chats_state
                .chat_action_error
                .push(crate::lang::tr_with(
                    crate::lang::keys::Q_GROUP_SETTING_CHANGE_FAILED,
                    &[("code", err.code.to_string().as_str())],
                ));
        }
        // The save that waited on a lost or refused upgrade has nothing to
        // wait for: it ends with the failure note below, and its entry goes
        // (an answered one was taken when the answer came).
        if let Some(pending) = pending
            && pending.purpose == RequestPurpose::UpgradeBasicGroup
        {
            self.groups
                .group_type
                .after_upgrade
                .retain(|(id, _)| *id != pending.id);
        }
        // A create whose dialog was closed and whose request was lost has no
        // answer to wait for: its row goes (an answered one was settled
        // when the answer came).
        if let Some(pending) = pending
            && matches!(
                pending.purpose,
                RequestPurpose::CreateBasicGroup
                    | RequestPurpose::Groups(GroupsPurpose::CreateSupergroupChannel { .. })
            )
            && self
                .groups
                .new_chats
                .creations
                .get(&pending.id)
                .is_some_and(|creation| matches!(creation.stage, CreationStage::OutClosed { .. }))
        {
            self.groups.new_chats.creations.remove(&pending.id);
        }
        self.record_group_info_edit_error(err, pending);
        self.note_community_full_info_failed(err, pending);
        self.apply_group_type_error(err, pending);
        match pending.map(|p| p.purpose) {
            Some(RequestPurpose::CanTransferOwnership) => {
                self.groups.ownership.check.failed(
                    pending.map(|p| p.id),
                    crate::lang::tr_with(
                        crate::lang::keys::Q_GROUP_OWNERSHIP_CHECK_FAILED,
                        &[("reason", error_reason(err).as_str())],
                    ),
                    true,
                );
            }
            Some(RequestPurpose::Groups(GroupsPurpose::TransferChatOwnership { .. })) => {
                self.fail_ownership_transfer(pending.map(|p| p.id), err);
            }
            Some(RequestPurpose::Groups(GroupsPurpose::AnswerSharingRequest { .. })) => {
                if let Some(pending) = pending {
                    self.groups.private_sharing.answer_settled(pending.id);
                }
                self.chats_state
                    .chat_action_error
                    .push(call_request_error_line(
                        err,
                        crate::lang::tr(crate::lang::keys::Q_SHARING_ANSWER_FAILED),
                    ));
            }
            Some(RequestPurpose::GetChatOwnerAfterLeaving) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.fail_owner_lookup(chat_id.0, pending.map(|p| p.id), err);
                }
            }
            // tdesktop toasts a refused create; the box stays, and the
            // photo waiting for the community goes.
            Some(RequestPurpose::CreateCommunity) => {
                self.communities.create.failed(pending.map(|p| p.id));
                if let Some(pending) = pending {
                    self.communities.outcomes.push_back(
                        crate::state::CommunityOutcome::CreateFailed {
                            request: pending.id,
                            reason: error_reason(err),
                        },
                    );
                }
            }
            // TDLib 1.8.68 community management: surface refusals
            // ("Have not enough rights", a missing community) in the
            // status note.
            Some(
                purpose @ (RequestPurpose::SetCommunityName
                | RequestPurpose::SetCommunityPhoto
                | RequestPurpose::SetCommunityPermissions
                | RequestPurpose::DeleteCommunity),
            ) => {
                let action = match purpose {
                    RequestPurpose::SetCommunityName => "Could not rename the community",
                    RequestPurpose::SetCommunityPhoto => "Could not change the community photo",
                    RequestPurpose::SetCommunityPermissions => {
                        "Could not change the community permissions"
                    }
                    _ => "Could not delete the community",
                };
                self.groups
                    .community_error
                    .push(format!("{action}: {}", error_reason(err)));
            }
            // Switching ads off needs a boost level; say so for the usual
            // refusal (TDLib's message text is not kept, see `TdError`).
            Some(RequestPurpose::ToggleSupergroupCanHaveSponsoredMessages) => {
                self.chats_state.chat_action_error.push(if err.code == 400 {
                    "Could not switch off ads: the channel needs a higher boost level".to_string()
                } else {
                    call_request_error_line(err, "Could not change ads for the channel")
                });
            }
            // The unrestrict-boosts value was never applied; drop it so the
            // slider shows the stored one again.
            Some(RequestPurpose::SetSupergroupUnrestrictBoostCount) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && self
                        .groups
                        .unrestrict_boost_saves
                        .get(&chat_id.0)
                        .is_some_and(|save| save.request == pending.id)
                {
                    self.groups.unrestrict_boost_saves.remove(&chat_id.0);
                }
                self.chats_state
                    .chat_action_error
                    .push(call_request_error_line(
                        err,
                        "Could not change the boosts needed to bypass restrictions",
                    ));
            }
            // B7: refused group admin changes were rolled back above; say
            // so instead of showing the old value as if nothing happened.
            Some(
                RequestPurpose::ToggleSupergroupIsForum
                | RequestPurpose::ToggleSupergroupIsAllHistoryAvailable
                | RequestPurpose::ToggleSupergroupJoinToSendMessages
                | RequestPurpose::ToggleSupergroupHasHiddenMembers
                | RequestPurpose::ToggleSupergroupAggressiveAntiSpam
                | RequestPurpose::ToggleChatHasProtectedContent
                | RequestPurpose::SetChatAvailableReactions
                | RequestPurpose::SetChatDiscussionGroup
                | RequestPurpose::UpgradeBasicGroup,
            ) => {
                self.chats_state
                    .chat_action_error
                    .push(crate::lang::tr_with(
                        crate::lang::keys::Q_GROUP_SETTING_CHANGE_FAILED,
                        &[("code", err.code.to_string().as_str())],
                    ));
            }
            Some(
                RequestPurpose::SetSupergroupStickerSet
                | RequestPurpose::SetSupergroupCustomEmojiStickerSet,
            ) => {
                self.file_appearance_answer(pending, Err(error_reason(err)));
                self.chats_state
                    .chat_action_error
                    .push(call_request_error_line(
                        err,
                        "Could not change the group's sticker pack",
                    ));
            }
            // A statistics panel waiting for this supergroup's full info
            // cannot learn whether the chat shows statistics: fail it.
            Some(RequestPurpose::GetSupergroupFullInfo) => {
                if let Some(supergroup_id) = pending.and_then(|p| p.supergroup_id()) {
                    self.fail_statistics_waiting_for(supergroup_id);
                }
            }
            // Phase D2: a failed `getChatStatistics` lands in the
            // fetch state so the statistics panel shows an honest
            // error instead of spinning forever.
            Some(RequestPurpose::GetChatStatistics) => {
                // Only the request the panel waits for fails it.
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && let Some(slot) = self.groups.chat_statistics.get_mut(&chat_id.0)
                    && matches!(slot, ChatStatisticsFetch::Loading { request, .. } if *request == pending.id)
                {
                    *slot = ChatStatisticsFetch::Failed(call_request_error_line(
                        err,
                        "Could not load statistics",
                    ));
                }
            }
            Some(RequestPurpose::GetStatisticalGraph) => {
                if let Some(extra) = pending.map(|p| p.id) {
                    self.groups.stats.fail_graph(
                        extra,
                        call_request_error_line(err, "Could not load the chart"),
                    );
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::GetMessageStatistics {
                chat_id,
                message_id,
            })) => self.groups.stats.fail_message_statistics(
                chat_id,
                message_id,
                pending.map(|p| p.id),
                call_request_error_line(err, "Could not load statistics"),
            ),
            Some(RequestPurpose::Groups(GroupsPurpose::GetMessagePublicForwards {
                chat_id,
                message_id,
            })) => {
                if let Some(pending) = pending {
                    self.groups.stats.fail_message_forwards(
                        chat_id,
                        message_id,
                        pending.id,
                        call_request_error_line(err, "Could not load public shares"),
                    );
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::GetStatsPost {
                chat_id,
                message_id,
            })) => {
                // Gone for good (not found) skips the row; any other
                // failure is asked again when the panel opens.
                if let Some(pending) = pending {
                    let stats = &mut self.groups.stats;
                    if err.class == ErrorClass::NotFound {
                        stats.post_missing(chat_id, message_id, pending.id);
                    } else {
                        stats.post_unsent(chat_id, message_id, pending.id);
                    }
                }
            }
            // Phase D3a: failed invite-link / join-request requests
            // land in the fetch state so the panel shows an honest
            // error instead of spinning forever.
            // A list that already holds an answer (a newer request landed
            // first) is not failed by an older request's error.
            // The boost status ends in the error its panel draws with a
            // Retry; an older request's error leaves a newer one waiting.
            Some(RequestPurpose::GetChatBoostStatus) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && let Some(fetch) = self.groups.chat_boost_status.get_mut(&chat_id.0)
                {
                    fetch.failed(
                        Some(pending.id),
                        call_request_error_line(err, "Could not load boost status"),
                        false,
                    );
                }
            }
            // The boost box reads the level table without it; the next box
            // asks again.
            Some(RequestPurpose::GetBoostsPerGift) => {
                self.groups.boosts_per_gift.failed(
                    pending.map(|p| p.id),
                    call_request_error_line(err, "Could not load the boost settings"),
                    false,
                );
            }
            // The last answer (or tdesktop's 200) stands; the next "Edit
            // group" asks again.
            Some(RequestPurpose::GetForumMinMembers) => {
                self.groups.forum_min_members.failed(
                    pending.map(|p| p.id),
                    call_request_error_line(err, "Could not load the group settings"),
                    false,
                );
            }
            Some(RequestPurpose::GetChatInviteLinks) => {
                // An older request's error leaves a newer one waiting, and a
                // list that already loaded stays.
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && super::invite_pages::waits_for(
                        self.groups.invite_links.get(&chat_id.0),
                        pending.id,
                    )
                {
                    self.groups.invite_links.insert(
                        chat_id.0,
                        InviteLinkFetch::Failed(call_request_error_line(
                            err,
                            "Could not load invite links",
                        )),
                    );
                }
            }
            Some(RequestPurpose::CreateChatInviteLink) => {
                // Slice G1 fix-up: a failed mutation must not wipe
                // the previously loaded list — surface the error in
                // the status note and keep the last good data.
                self.groups
                    .invite_link_error
                    .push(call_request_error_line(err, "Could not create invite link"));
            }
            Some(RequestPurpose::EditChatInviteLink) => {
                self.groups
                    .invite_link_error
                    .push(call_request_error_line(err, "Could not edit invite link"));
            }
            Some(RequestPurpose::RevokeChatInviteLink) => {
                self.groups
                    .invite_link_error
                    .push(call_request_error_line(err, "Could not revoke invite link"));
            }
            // Slice G1: failed primary-link replacement — keep the
            // last good list, surface the error in the note.
            Some(RequestPurpose::ReplacePrimaryChatInviteLink) => {
                self.groups.invite_link_error.push(call_request_error_line(
                    err,
                    "Could not replace primary invite link",
                ));
            }
            // Slice G1: the optimistic broadcast-group upgrade is rolled
            // back by its `RequestRollback::BroadcastGroup` (the previous
            // flag, not a removed entry).
            // Only the request the list waits for fails it, and it is
            // settled: an older search's error must not cover a newer
            // list, and a stale `latest` would drop every later answer.
            Some(RequestPurpose::GetChatJoinRequests) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && self
                        .groups
                        .join_requests
                        .get(&chat_id.0)
                        .is_none_or(|fetch| fetch.expects(pending.id))
                {
                    self.groups.join_requests.insert(
                        chat_id.0,
                        JoinRequestFetch::Failed(call_request_error_line(
                            err,
                            "Could not load join requests",
                        )),
                    );
                }
            }
            // B8: failures of the new link/request admin calls keep the
            // last good data and surface the error line.
            Some(RequestPurpose::GetMoreChatJoinRequests) => {
                // A page that was superseded by a newer search says nothing:
                // its list is gone.
                let current = pending.is_some_and(|pending| {
                    pending.chat_id.is_some_and(|chat_id| {
                        self.groups
                            .join_requests
                            .get(&chat_id.0)
                            .is_none_or(|fetch| fetch.expects(pending.id))
                    })
                });
                if current {
                    if let Some(chat_id) = pending.and_then(|p| p.chat_id)
                        && let Some(fetch) = self.groups.join_requests.get_mut(&chat_id.0)
                    {
                        fetch.forget_page_in_flight();
                    }
                    self.groups.invite_link_error.push(call_request_error_line(
                        err,
                        crate::lang::tr(
                            crate::lang::keys::Q_INVITE_LINK_COULD_NOT_LOAD_MORE_JOIN_REQUESTS,
                        ),
                    ));
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::ProcessAllChatJoinRequests { .. })) => {
                self.groups.invite_link_error.push(call_request_error_line(
                    err,
                    "Could not process join requests",
                ));
            }
            Some(RequestPurpose::GetRevokedChatInviteLinks) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && let Some(slot) = self.groups.revoked_invite_links.get_mut(&chat_id.0)
                    && *slot == InviteLinkFetch::Loading(pending.id)
                {
                    *slot = InviteLinkFetch::Failed(call_request_error_line(
                        err,
                        "Could not load revoked links",
                    ));
                }
            }
            Some(RequestPurpose::GetChatInviteLinkCounts) => {
                if let Some(p) = pending
                    && let Some(chat_id) = p.chat_id
                    && matches!(
                        self.groups.invite_link_counts.get(&chat_id.0),
                        Some(InviteLinkCountsFetch::Loading(asked)) if *asked == p.id
                    )
                {
                    self.groups.invite_link_counts.insert(
                        chat_id.0,
                        InviteLinkCountsFetch::Failed(call_request_error_line(
                            err,
                            "Could not load link counts",
                        )),
                    );
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::GetChatInviteLinkMembers { .. })) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && let Some(state) = self.groups.invite_pages.members_mut(chat_id.0)
                    && state.stage.waits_for(pending.id)
                {
                    state.stage =
                        PageStage::Failed(call_request_error_line(err, "Could not load members"));
                }
            }
            Some(RequestPurpose::GetAdminChatInviteLinks { revoked }) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && let Some(state) = self.groups.invite_pages.admin_links_mut(chat_id.0)
                {
                    let failed = InviteLinkFetch::Failed(call_request_error_line(
                        err,
                        "Could not load invite links",
                    ));
                    let slot = if revoked {
                        &mut state.revoked
                    } else {
                        &mut state.active
                    };
                    if *slot == InviteLinkFetch::Loading(pending.id) {
                        *slot = failed;
                    }
                }
            }
            Some(RequestPurpose::GetLinkJoinRequests { .. }) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && let Some(state) = self.groups.invite_pages.join_requests_mut(chat_id.0)
                    && state.stage.waits_for(pending.id)
                {
                    state.stage = PageStage::Failed(call_request_error_line(
                        err,
                        "Could not load join requests",
                    ));
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::ProcessLinkJoinRequests { .. })) => {
                self.groups.invite_link_error.push(call_request_error_line(
                    err,
                    "Could not process join requests",
                ));
            }
            Some(RequestPurpose::GetChatBoosts { .. }) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && let Some(state) = self.groups.chat_boost_lists.get_mut(&chat_id.0)
                    && state.waits_for(pending.id)
                {
                    state.stage =
                        PageStage::Failed(call_request_error_line(err, "Could not load boosts"));
                }
            }
            Some(RequestPurpose::GetChatBoostLink) => {
                self.chats_state
                    .chat_action_error
                    .push(call_request_error_line(err, "Could not get the boost link"));
            }
            Some(
                RequestPurpose::ToggleSupergroupUsername
                | RequestPurpose::ReorderSupergroupUsernames,
            ) => {
                self.chats_state
                    .chat_action_error
                    .push(call_request_error_line(
                        err,
                        "Could not change the usernames",
                    ));
            }
            Some(RequestPurpose::DeleteRevokedChatInviteLink) => {
                if let Some(pending) = pending {
                    self.groups.revoked_link_deletions.remove(&pending.id);
                }
                self.groups
                    .invite_link_error
                    .push(call_request_error_line(err, "Could not delete invite link"));
            }
            Some(RequestPurpose::DeleteAllRevokedChatInviteLinks) => {
                self.groups.invite_link_error.push(call_request_error_line(
                    err,
                    "Could not delete revoked links",
                ));
            }
            Some(RequestPurpose::Groups(GroupsPurpose::ProcessChatJoinRequest { user_id })) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.fail_join_request(err, chat_id, user_id);
                }
            }
            // Phase D3b: failed admin-management requests land in
            // the fetch state so the panel shows an honest error
            // instead of spinning forever.
            Some(RequestPurpose::GetChatAdministrators) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    self.groups.fail_administrators(
                        chat_id.0,
                        pending.id,
                        call_request_error_line(err, "Could not load administrators"),
                    );
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::SetChatMemberStatus { .. })) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    let line = call_request_error_line(err, "Could not update member status");
                    // The member-management dialog and the Administrators
                    // page both show it from here; the loaded administrators
                    // list stays as it was (a refused change is not a
                    // failed load).
                    if let Some(pending) = pending {
                        self.groups
                            .member_action_failed(chat_id.0, pending.id, line);
                    }
                }
            }
            // Slice G1: failed `setChatMemberTag` (custom title)
            // surfaces in `member_action_error`, which the
            // member-management dialog and the Administrators page
            // show; the loaded list stays.
            Some(RequestPurpose::Groups(GroupsPurpose::SetChatMemberTag { .. })) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    let line = call_request_error_line(err, "Could not set custom title");
                    if let Some(pending) = pending {
                        self.groups
                            .member_action_failed(chat_id.0, pending.id, line);
                    }
                }
            }
            Some(RequestPurpose::GetBasicGroupFullInfo) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && self.groups.basic_members_wait_for(chat_id.0, pending.id)
                {
                    self.groups.basic_group_members.insert(
                        chat_id.0,
                        SupergroupMembersFetch::Failed(call_request_error_line(
                            err,
                            "Could not load members",
                        )),
                    );
                }
            }
            // Slice G1: a basic-group `addChatMember` answers per
            // user with `failedToAddMembers` (schema 1.8.67, line
            // 13578) — but a request-level TDLib error has no
            // such body. Count per-user errors in the same slot
            // the dialog already renders so partial adds stay
            // honest.
            Some(RequestPurpose::AddChatMembers | RequestPurpose::AddChatMember) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    self.groups
                        .add_members_failed_by(chat_id.0, pending.id, 1, false);
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::GetSupergroupMembersMore {
                filter,
                ..
            })) => {
                // A failed page of the list shown is asked for again at the next scroll.
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    self.groups
                        .settle_member_more((chat_id.0, filter), pending, false);
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::GetSupergroupMembers { filter })) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    self.groups.fail_member_first(
                        (chat_id.0, filter),
                        pending,
                        call_request_error_line(err, "Could not load members"),
                    );
                }
            }
            // Phase D3c: a failed first page lands in the fetch
            // state so the panel shows an honest error instead of
            // spinning forever. A failed "load more" keeps the
            // already-loaded page so the button stays retryable.
            // A failed poll changes nothing shown; the next tick asks again.
            Some(
                RequestPurpose::Groups(GroupsPurpose::PollChatEventLog)
                | RequestPurpose::Groups(GroupsPurpose::GetChatEventLog { .. }),
            ) => {
                if let Some(pending) = pending {
                    self.fail_event_log_request(
                        pending,
                        || call_request_error_line(err, "Could not load recent actions"),
                        || call_request_error_line(err, "Could not load earlier actions"),
                    );
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::GetDirectMessagesMember { user_id })) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    self.fail_direct_member(chat_id, user_id, pending.id);
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::GetAdminRights { user_id })) => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && let Some(slot) = self.groups.admin_rights.get_mut(&(chat_id.0, user_id))
                    && *slot == AdminRightsFetch::Loading(pending.id)
                {
                    *slot = AdminRightsFetch::Failed(call_request_error_line(
                        err,
                        "Could not load admin rights",
                    ));
                }
            }
            Some(RequestPurpose::Groups(GroupsPurpose::SetSupergroupMainProfileTab { .. })) => {
                self.chats_state
                    .chat_action_error
                    .push(call_request_error_line(
                        err,
                        "Could not update the main profile tab",
                    ));
            }
            _ => {}
        }
        // Slice G2: failed welcome-message pack fetch — mark it so
        // the dialog shows an error, not a spinner.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::LoadChatWelcomeMessages)
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            self.groups
                .welcome_messages
                .entry(chat_id.0)
                .or_default()
                .failed(
                    pending.map(|p| p.id),
                    call_request_error_line(err, "Could not load welcome messages"),
                    false,
                );
        }
        // A failed slots read or `boostChat` returns the boost box to its
        // counters with the reason (tdesktop shows the error as a toast),
        // when it is the request the box works on.
        if matches!(
            pending.map(|p| p.purpose),
            Some(RequestPurpose::GetBoostSlotsForBoost | RequestPurpose::BoostChat)
        ) && let Some(chat_id) = pending.and_then(|p| p.chat_id)
            && let Some(state) = self.groups.boost_box.as_mut().filter(|state| {
                state.chat_id == chat_id.0 && pending.is_some_and(|p| state.waits_for(p.id))
            })
        {
            state.phase = crate::boost_box::BoostPhase::main_with(call_request_error_line(
                err,
                "Could not boost",
            ));
        }
    }
}
