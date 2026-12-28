//! Applies TDLib updates and answers for groups and channels: members, admin rights, invite links, join requests, boosts, communities.
use crate::state::*;
use crate::telegram::envelope::GroupsPayload;

impl Session {
    /// An `ok` for a request of a group save. One sent after an upgrade is
    /// forgotten: only its refusal is told, by the error handler, which
    /// takes the id itself. All of them answer `ok`.
    pub(crate) fn settle_group_save(&mut self, id: RequestId) {
        self.groups.new_chats.type_save_done(id);
        self.groups.sent_after_upgrade.remove(&id);
    }

    /// Applies one groups payload; called by
    /// [`Session::apply_payload`].
    pub(crate) fn apply_groups_payload(
        &mut self,
        payload: GroupsPayload,
        pending: Option<&PendingRequest>,
        extra: Option<RequestId>,
        seq: u64,
    ) {
        match payload {
            GroupsPayload::SupergroupFullInfo {
                photo,
                description,
                member_count,
                linked_chat_id,
                direct_messages_chat_id,
                slow_mode_delay,
                slow_mode_delay_expires_in,
                my_boost_count,
                unrestrict_boost_count,
                can_get_statistics,
                has_aggressive_anti_spam_enabled,
                can_toggle_aggressive_anti_spam,
                can_set_sticker_set,
                sticker_set_id,
                custom_emoji_sticker_set_id,
                admin,
                bot_commands,
                share_theme,
                member_counts,
                profile,
            } => {
                let full_info_group = pending
                    .filter(|p| p.purpose == RequestPurpose::GetSupergroupFullInfo)
                    .and_then(|p| p.supergroup_id());
                self.apply_supergroup_full_info(
                    description,
                    member_count,
                    linked_chat_id,
                    slow_mode_delay,
                    slow_mode_delay_expires_in,
                    my_boost_count,
                    unrestrict_boost_count,
                    can_get_statistics,
                    has_aggressive_anti_spam_enabled,
                    can_toggle_aggressive_anti_spam,
                    can_set_sticker_set,
                    sticker_set_id,
                    custom_emoji_sticker_set_id,
                    pending,
                    extra,
                    seq,
                );
                if let Some(supergroup_id) = full_info_group {
                    if let Some(chat_id) = self.supergroup_chat(supergroup_id).map(|chat| chat.id) {
                        self.store_chat_current_photo(chat_id, photo);
                    }
                    self.store_group_bot_commands(
                        GroupCommandsKey::Supergroup(supergroup_id),
                        bot_commands,
                    );
                    self.set_direct_messages_chat(supergroup_id, direct_messages_chat_id);
                    self.merge_full_admin(supergroup_id, admin);
                    self.set_supergroup_member_counts(supergroup_id, member_counts);
                    self.set_supergroup_profile_facts(supergroup_id, profile);
                    self.keep_share_theme(
                        crate::peer_qr::theme::ThemeOwner::Supergroup(supergroup_id),
                        share_theme,
                    );
                }
            }
            // Parity slice: `updateSupergroupFullInfo` — the update carries
            // its own id, so it applies whenever it arrives (no pending
            // correlation).
            GroupsPayload::UpdateSupergroupFullInfo {
                supergroup_id,
                description,
                member_count,
                linked_chat_id,
                direct_messages_chat_id,
                slow_mode_delay,
                slow_mode_delay_expires_in,
                my_boost_count,
                unrestrict_boost_count,
                can_get_statistics,
                has_aggressive_anti_spam_enabled,
                can_toggle_aggressive_anti_spam,
                can_set_sticker_set,
                sticker_set_id,
                custom_emoji_sticker_set_id,
                admin,
                bot_commands,
                share_theme,
                member_counts,
                profile,
            } => {
                self.keep_share_theme(
                    crate::peer_qr::theme::ThemeOwner::Supergroup(supergroup_id),
                    share_theme,
                );
                self.store_group_bot_commands(
                    GroupCommandsKey::Supergroup(supergroup_id),
                    bot_commands,
                );
                self.apply_update_supergroup_full_info(
                    supergroup_id,
                    description,
                    member_count,
                    linked_chat_id,
                    slow_mode_delay,
                    slow_mode_delay_expires_in,
                    my_boost_count,
                    unrestrict_boost_count,
                    can_get_statistics,
                    has_aggressive_anti_spam_enabled,
                    can_toggle_aggressive_anti_spam,
                    can_set_sticker_set,
                    sticker_set_id,
                    custom_emoji_sticker_set_id,
                    pending,
                    extra,
                    seq,
                );
                self.set_direct_messages_chat(supergroup_id, direct_messages_chat_id);
                self.merge_full_admin(supergroup_id, admin);
                self.set_supergroup_member_counts(supergroup_id, member_counts);
                self.set_supergroup_profile_facts(supergroup_id, profile);
            }
            // Slice (communities backend core): `communityId` (schema 1.8.67,
            // line 2264) is the `createCommunity` response — the driver
            // chains it into `getCommunityFullInfo`; nothing to reduce.
            GroupsPayload::CommunityId { id } => {
                if let Some(pending) = pending
                    && pending.purpose == RequestPurpose::CreateCommunity
                {
                    self.communities
                        .outcomes
                        .push_back(CommunityOutcome::Created {
                            request: pending.id,
                            community_id: id,
                            chat_id: pending.chat_id.map(|chat| chat.0),
                        });
                }
            }
            // Slice (communities backend core): `updateCommunity` (schema
            // 1.8.67, line 10726) — create-on-first-sight, like chat
            // ingestion; the update carries the full object.
            GroupsPayload::UpdateCommunity { community } => {
                if let Some(photo) = &community.photo {
                    self.remember_files(std::slice::from_ref(photo));
                }
                let infos = &mut self.groups.community_full_infos;
                infos.forget_failure(community.id);
                // A community the user lost access to (deleted, or left):
                // its chats no longer belong to it or follow its mute.
                if !community.have_access {
                    infos.remove(&community.id);
                }
                self.groups.communities.insert(community.id, community);
            }
            // Slice (communities backend core): `updateCommunityFullInfo`
            // (schema 1.8.67, line 10753) — carries its own `community_id`,
            // so it applies whenever it arrives (no pending correlation).
            // The full pack replaces the cache.
            GroupsPayload::UpdateCommunityFullInfo {
                community_id,
                full_info,
            } => {
                let infos = &mut self.groups.community_full_infos;
                infos.insert(community_id, full_info);
            }
            // TDLib 1.8.68: the direct `getCommunityFullInfo` answer has
            // no community id; the pending request carries it.
            GroupsPayload::CommunityFullInfo { full_info } => {
                if let Some(pending) = pending
                    && pending.purpose == RequestPurpose::GetCommunityFullInfo
                    && let Some(community_id) = pending.community_id()
                {
                    let infos = &mut self.groups.community_full_infos;
                    infos.answered(community_id, Some(pending.id), full_info);
                }
            }
            // Slice G2: welcome-message pack (`updateChatWelcomeMessages`,
            // schema 1.8.67, line 10649) — the full pack replaces the
            // cache; the welcome dialog renders it.
            GroupsPayload::UpdateChatWelcomeMessages { chat_id, messages } => {
                self.groups.welcome_pack_pushed(chat_id, messages);
            }
            // Slice G2: `updateChatHasWelcomeMessages` (schema 1.8.67,
            // line 10600).
            GroupsPayload::UpdateChatHasWelcomeMessages {
                chat_id,
                has_welcome_messages,
            } => {
                self.groups
                    .chat_has_welcome_messages
                    .insert(chat_id, has_welcome_messages);
            }
            // Slice G2: `getChatBoostStatus` answer (schema 1.8.67, line 13917).
            GroupsPayload::ChatBoostStatus(status) => {
                // Only the request the status waits for lands: one asked
                // before a boost or a level change is dropped.
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && let Some(fetch) = self.groups.chat_boost_status.get_mut(&chat_id.0)
                {
                    fetch.answered(Some(pending.id), status);
                }
            }
            GroupsPayload::ApplicationConfig {
                boosts_per_gift,
                forum_min_members,
                ton_explorer_url,
                ton_usd_rate,
                stars_usd_rate,
                starref_join,
                starref_setup,
                passkeys,
                premium_purchase,
                fragment,
                reaction_limits,
            } => {
                self.settings.passkeys.display_allowed = passkeys.display;
                self.login_config_answered(pending);
                if passkeys.max.is_some() {
                    self.settings.passkeys.max_passkeys = passkeys.max;
                }
                let asked = pending.map(|p| p.id);
                self.groups.boosts_per_gift.answered(asked, boosts_per_gift);
                // A config without the key means tdesktop's default.
                self.groups.forum_min_members.answered(
                    asked,
                    forum_min_members.unwrap_or(crate::state::DEFAULT_FORUM_MIN_MEMBERS),
                );
                self.ton_wallet.explorer_answered(asked, ton_explorer_url);
                if ton_usd_rate.is_some() {
                    self.ton_wallet.ton_usd_rate = ton_usd_rate;
                }
                if stars_usd_rate.is_some() {
                    self.groups.stars_usd_rate = stars_usd_rate;
                }
                // Every app config answer carries the affiliate switches.
                let limits = &mut self.payments.earn.limits;
                limits.starref_join_allowed = starref_join;
                limits.starref_setup_allowed = starref_setup;
                limits.app_config.answered(asked, ());
                self.payments.hub.purchase = premium_purchase;
                self.payments.hub.fragment = fragment;
                self.stickers.reaction_limits = reaction_limits;
            }
            // `getChatBoostFeatures` answer, kept for the chat it was
            // asked for.
            GroupsPayload::ChatBoostFeatures(features) => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    self.groups.chat_boost_features.insert(chat_id.0, features);
                }
            }
            // Slice G2: `chatBoostSlots` (schema 1.8.67, line 6968) — the
            // `getAvailableChatBoostSlots` answer. Stashed per chat so the
            // driver's `boostChat` chain can consume it (see
            // `maybe_continue_boost` in connect.rs). Only while the box of
            // that chat waits for them: a box that closed has nothing to
            // hand them to.
            GroupsPayload::ChatBoostSlots { slots } => {
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetBoostSlotsForBoost)
                    && let Some(chat_id) = pending.and_then(|p| p.chat_id)
                    && let Some(state) = self
                        .groups
                        .boost_box
                        .as_mut()
                        .filter(|state| state.chat_id == chat_id.0)
                    && pending.is_some_and(|p| state.waits_for(p.id))
                    && matches!(
                        state.phase,
                        crate::boost_box::BoostPhase::Working(
                            crate::boost_box::BoostWork::Slots { .. }
                        )
                    )
                {
                    state.phase = crate::boost_box::BoostPhase::Working(
                        crate::boost_box::BoostWork::SlotsReady(slots),
                    );
                }
                // Slice G2: `boostChat` answers `chatBoostSlots` as well
                // (schema 1.8.67, line 13922) — drop the cached status so
                // the dialog refetches it.
                if pending.map(|p| p.purpose) == Some(RequestPurpose::BoostChat)
                    && let Some(chat_id) = pending.and_then(|p| p.chat_id)
                {
                    self.groups.outdate_boost_status(chat_id.0);
                    // The boost box goes back to its counters, with a line
                    // about boosts that moved here (`lng_boost_reassign_done`).
                    // Only the answer of the `boostChat` the box works on
                    // does that; an earlier press's answer leaves it be.
                    if let Some(state) = self.groups.boost_box.as_mut().filter(|state| {
                        state.chat_id == chat_id.0 && pending.is_some_and(|p| state.waits_for(p.id))
                    }) && let crate::boost_box::BoostPhase::Working(
                        crate::boost_box::BoostWork::Boosting { reassign, .. },
                    ) =
                        std::mem::replace(&mut state.phase, crate::boost_box::BoostPhase::main())
                    {
                        state.phase = crate::boost_box::BoostPhase::Main {
                            note: reassign.map(|moved| {
                                crate::boost_box::reassign_done_text(
                                    moved.count,
                                    moved.groups,
                                    moved.channels,
                                )
                            }),
                        };
                    }
                }
            }
            // Phase D2: `getChatStatistics` answer — the response carries
            // no chat id, so it is correlated via the pending request's
            // `chat_id`.
            GroupsPayload::ChatStatistics { statistics } => {
                self.accept_chat_statistics(statistics, pending)
            }
            GroupsPayload::MessageStatistics { statistics } => {
                self.groups
                    .stats
                    .accept_message_statistics_for(pending, statistics);
            }
            GroupsPayload::StatisticalGraph { graph } => {
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetStatisticalGraph)
                    && let Some(extra) = extra
                {
                    self.groups.stats.accept_graph(extra, graph);
                }
            }
            // Phase D3a: `createChatInviteLink` / `editChatInviteLink`
            // answer — the created/updated link, correlated via the
            // pending request's `chat_id`. Upserts into the cached list;
            // a genuinely new link (create purpose, not already present)
            // also bumps `total_count`.
            GroupsPayload::ChatInviteLink { link } => {
                self.apply_chat_invite_link(link, pending, extra, seq)
            }
            // Phase D3a: `getChatInviteLinks` / `revokeChatInviteLink`
            // answer — replaces the cached list.
            GroupsPayload::ChatInviteLinks { total_count, links } => {
                if let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    match pending.purpose {
                        RequestPurpose::GetChatInviteLinks => {
                            self.groups.answer_invite_links(
                                chat_id.0,
                                pending.id,
                                InviteLinkList { total_count, links },
                            );
                        }
                        // B8: the revoke answer holds only the revoked link
                        // (and the replacement primary), not the whole list.
                        RequestPurpose::RevokeChatInviteLink => {
                            self.apply_revoke_answer(chat_id.0, links);
                        }
                        RequestPurpose::GetAdminChatInviteLinks { revoked } => {
                            if let Some(state) = self.groups.invite_pages.admin_links_mut(chat_id.0)
                            {
                                let loaded =
                                    InviteLinkFetch::Loaded(InviteLinkList { total_count, links });
                                let slot = if revoked {
                                    &mut state.revoked
                                } else {
                                    &mut state.active
                                };
                                if *slot == InviteLinkFetch::Loading(pending.id) {
                                    *slot = loaded;
                                }
                            }
                        }
                        RequestPurpose::GetRevokedChatInviteLinks => {
                            self.groups
                                .land_revoked(chat_id.0, pending, total_count, links);
                        }
                        _ => {}
                    }
                }
            }
            // `getChatBoosts` answer; stale pages (the tab changed) drop.
            GroupsPayload::FoundChatBoosts {
                total_count,
                boosts,
                next_offset,
            } => {
                if let Some(pending) = pending
                    && let RequestPurpose::GetChatBoosts { append } = pending.purpose
                    && let Some(chat_id) = pending.chat_id
                    && let Some(state) = self.groups.chat_boost_lists.get_mut(&chat_id.0)
                    && state.waits_for(pending.id)
                {
                    if !append {
                        state.boosts.clear();
                    }
                    state.boosts.extend(boosts);
                    state.total_count = total_count;
                    state.next_offset = next_offset;
                    state.stage = PageStage::Ready;
                }
            }
            // `getChatBoostLink` answer.
            GroupsPayload::ChatBoostLink { link, is_public } => {
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatBoostLink)
                    && let Some(chat_id) = pending.and_then(|p| p.chat_id)
                {
                    self.groups
                        .chat_boost_links
                        .insert(chat_id.0, (link, is_public));
                }
            }
            // B8: `getChatInviteLinkCounts` answer.
            GroupsPayload::ChatInviteLinkCounts { counts } => {
                self.accept_invite_link_counts(counts, pending)
            }
            // B8: `getChatInviteLinkMembers` answer; stale replies (the
            // details were opened for another link meanwhile) are dropped.
            GroupsPayload::ChatInviteLinkMembers {
                total_count,
                members,
            } => {
                if let Some(pending) = pending
                    && let RequestPurpose::Groups(GroupsPurpose::GetChatInviteLinkMembers {
                        append,
                    }) = pending.purpose
                    && let Some(chat_id) = pending.chat_id
                    && let Some(state) = self.groups.invite_pages.members_mut(chat_id.0)
                    && state.stage.waits_for(pending.id)
                {
                    if !append {
                        state.members.clear();
                    }
                    state.members.extend(members);
                    state.total_count = total_count;
                    state.stage = PageStage::Ready;
                }
            }
            // Phase D3a: `getChatJoinRequests` answer.
            GroupsPayload::ChatJoinRequests {
                total_count,
                requests,
            } => {
                if let Some(pending) = pending
                    && let RequestPurpose::GetLinkJoinRequests { append } = pending.purpose
                    && let Some(chat_id) = pending.chat_id
                    && let Some(state) = self.groups.invite_pages.join_requests_mut(chat_id.0)
                    && state.stage.waits_for(pending.id)
                {
                    if !append {
                        state.requests.clear();
                    }
                    state.requests.extend(requests);
                    state.total_count = total_count;
                    state.stage = PageStage::Ready;
                } else if let Some(pending) = pending
                    && matches!(
                        pending.purpose,
                        RequestPurpose::GetChatJoinRequests
                            | RequestPurpose::GetMoreChatJoinRequests
                    )
                    && let Some(chat_id) = pending.chat_id
                    && self
                        .groups
                        .join_requests
                        .get(&chat_id.0)
                        .is_none_or(|held| held.expects(pending.id))
                {
                    // Only the newest page asked is applied; an older one
                    // that answers later finds the list no longer waiting
                    // for it and is dropped above.
                    let held = self.groups.join_requests.get(&chat_id.0);
                    let query = held
                        .map(|held| held.query().to_string())
                        .unwrap_or_default();
                    let mut all = Vec::new();
                    if pending.purpose == RequestPurpose::GetMoreChatJoinRequests
                        && let Some(JoinRequestFetch::Loaded(old)) = held
                    {
                        all = old.requests.clone();
                    }
                    all.extend(requests);
                    self.groups.join_requests.insert(
                        chat_id.0,
                        JoinRequestFetch::Loaded(JoinRequestList {
                            total_count,
                            requests: all,
                            query,
                            more: None,
                        }),
                    );
                }
            }
            // Phase D3b: `getChatAdministrators` answer — replaces the
            // cached admin list.
            GroupsPayload::ChatAdministrators { administrators } => {
                if let Some(pending) = pending
                    && pending.purpose == RequestPurpose::GetChatAdministrators
                    && let Some(chat_id) = pending.chat_id
                {
                    self.groups
                        .answer_administrators(chat_id.0, pending.id, administrators);
                }
            }
            // Phase D3b / slice G1: `getSupergroupMembers` answer —
            // replaces the cached page for this (chat, filter).
            GroupsPayload::SupergroupMembers {
                members,
                total_count,
            } => {
                if let Some(pending) = pending
                    && pending.purpose == RequestPurpose::GetChatAdministrators
                    && let Some(chat_id) = pending.chat_id
                {
                    self.groups
                        .answer_administrator_members(chat_id.0, pending.id, &members);
                } else if let Some(pending) = pending
                    && pending.purpose == RequestPurpose::SearchMentionMembers
                {
                    self.apply_mention_members(pending.id, &members);
                } else if let Some(pending) = pending
                    && pending.purpose == RequestPurpose::SearchFromMembers
                {
                    self.apply_from_members(pending.id, &members);
                } else if let Some(pending) = pending
                    && pending.purpose == RequestPurpose::Payments(PaymentsPurpose::GetAwardMembers)
                {
                    self.apply_award_members(pending.id, &members, total_count);
                } else if let Some(RequestPurpose::Groups(GroupsPurpose::GetSupergroupMembers {
                    filter,
                })) = pending.map(|p| p.purpose)
                    && let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    self.groups.answer_member_first(
                        (chat_id.0, filter),
                        pending,
                        members,
                        total_count,
                    );
                } else if let Some(RequestPurpose::Groups(
                    GroupsPurpose::GetSupergroupMembersMore { filter, .. },
                )) = pending.map(|p| p.purpose)
                    && let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                    && self.groups.more_answered(chat_id.0, filter, pending)
                {
                    // The info panel's next page joins the cached one. A
                    // page dropped meanwhile by a membership change stays
                    // dropped; the panel refetches the first page.
                    if let Some(SupergroupMembersFetch::Loaded {
                        members: loaded,
                        total_count: total,
                    }) = self
                        .groups
                        .supergroup_members
                        .get_mut(&(chat_id.0, filter))
                        .map(|list| &mut list.fetch)
                    {
                        crate::inline_members::merge_page(loaded, members, |m| m.member_id);
                        *total = total_count.max(loaded.len() as i32);
                    }
                }
            }
            // Slice G1: `createNewBasicGroupChat` answer
            // (`createdBasicGroupChat`, schema 1.8.67, line 3644). The new
            // chat itself arrives as `updateNewChat`; nothing to cache.
            GroupsPayload::CreatedBasicGroupChat { chat_id: _ } => {}
            // Slice G1: `addChatMembers` answer (`failedToAddMembers`,
            // schema 1.8.67, line 3640). Added members arrive as
            // `updateChatMember`; the failure count drives the notice in
            // the add-members dialog.
            // Slice G1: `getBasicGroupFullInfo` answer — replaces the
            // cached basic-group member list.
            GroupsPayload::BasicGroupFullInfo {
                description,
                members,
                bot_commands,
                photo,
            } => {
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetBasicGroupFullInfo)
                    && let Some(chat_id) = pending.and_then(|p| p.chat_id)
                {
                    self.store_chat_current_photo(chat_id, photo);
                    if let Some(chat) = self.chats.get(&chat_id.0)
                        && let ChatKind::BasicGroup { basic_group_id } = chat.kind
                    {
                        self.groups
                            .basic_group_descriptions
                            .insert(basic_group_id, description);
                        self.store_group_bot_commands(
                            GroupCommandsKey::BasicGroup(basic_group_id),
                            bot_commands,
                        );
                    }
                    let total_count = members.len() as i32;
                    if let Some(pending) = pending
                        && self.groups.basic_members_wait_for(chat_id.0, pending.id)
                    {
                        self.groups.basic_group_members.insert(
                            chat_id.0,
                            SupergroupMembersFetch::Loaded {
                                members,
                                total_count,
                            },
                        );
                    }
                }
            }
            GroupsPayload::UpdateBasicGroupFullInfo {
                basic_group_id,
                description,
                bot_commands,
            } => {
                self.groups
                    .basic_group_descriptions
                    .insert(basic_group_id, description);
                self.store_group_bot_commands(
                    GroupCommandsKey::BasicGroup(basic_group_id),
                    bot_commands,
                );
            }
            GroupsPayload::FailedToAddMembers { failed_count } => {
                if let Some(chat_id) = pending.and_then(|p| p.chat_id) {
                    // The add stands in for `updateChatMember`, which
                    // TDLib sends to bots only.
                    if matches!(
                        pending.map(|p| p.purpose),
                        Some(RequestPurpose::AddChatMembers | RequestPurpose::AddChatMember)
                    ) {
                        self.groups.members_changed(chat_id.0);
                    }
                    match pending.map(|p| p.purpose) {
                        // Slice G1: the bulk `addChatMembers` answer is a
                        // single response — it replaces the count.
                        Some(RequestPurpose::AddChatMembers) => {
                            if let Some(pending) = pending {
                                self.groups.add_members_failed_by(
                                    chat_id.0,
                                    pending.id,
                                    failed_count,
                                    true,
                                );
                            }
                        }
                        // Slice G1 fix-up: basic groups send one
                        // `addChatMember` per user and each answers
                        // `failedToAddMembers` — accumulate, or the last
                        // response would overwrite the earlier ones.
                        Some(RequestPurpose::AddChatMember) => {
                            if let Some(pending) = pending {
                                self.groups.add_members_failed_by(
                                    chat_id.0,
                                    pending.id,
                                    failed_count,
                                    false,
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
            // Phase D3c: `getChatEventLog` answer — a first page (cursor
            // 0) replaces the cache; an older page appends, deduped by
            // event id, keeping reverse-chronological order (decreasing
            // event id, schema 1.8.67 line 15252). A full page sets
            // `has_more`; a short page exhausts the log.
            GroupsPayload::ChatEvents { events } => {
                self.apply_chat_events(events, pending);
            }
            // Phase D3a: `updateNewChatJoinRequest` (schema 1.8.67, line
            // 11210) — a new join request arrived. Prepend it to the cached
            // list when one is loaded; otherwise the next fetch picks it up.
            // The total is bumped: the update announces a genuinely new
            // pending request (only while no search hides it).
            GroupsPayload::UpdateNewChatJoinRequest {
                chat_id, request, ..
            } => {
                if let Some(JoinRequestFetch::Loaded(mut list)) =
                    self.groups.join_requests.get(&chat_id).cloned()
                    && !list
                        .requests
                        .iter()
                        .any(|existing| existing.user_id == request.user_id)
                {
                    if list.query.is_empty() {
                        list.requests.insert(0, request);
                        // Under a search the total counts matches: a request
                        // the filter hides is not one of them.
                        list.total_count = list.total_count.saturating_add(1);
                    }
                    self.groups
                        .join_requests
                        .insert(chat_id, JoinRequestFetch::Loaded(list));
                }
            }
            // Phase D3a: `updateChatPendingJoinRequests` (schema 1.8.67,
            // line 10555) — the badge count. The full list still needs
            // `getChatJoinRequests`.
            GroupsPayload::UpdateChatPendingJoinRequests {
                chat_id,
                total_count,
                user_ids,
            } => {
                self.groups
                    .pending_join_request_counts
                    .insert(chat_id, total_count);
                // Batch 8: the (up to three) newest requesters back the
                // requests bar's avatars.
                if user_ids.is_empty() {
                    self.groups.pending_join_request_users.remove(&chat_id);
                } else {
                    self.groups
                        .pending_join_request_users
                        .insert(chat_id, user_ids);
                }
            }
            // `updateBasicGroup`: member count, the viewer's status and rights.
            GroupsPayload::UpdateBasicGroup {
                basic_group_id,
                member_count,
                status,
                is_active,
            } => {
                let rights = status.rights();
                let can_restrict_members = rights.is_some_and(|r| r.can_restrict_members);
                let can_promote_members = rights.is_some_and(|r| r.can_promote_members);
                let can_invite_users = rights.is_some_and(|r| r.can_invite_users);
                let can_manage_tags = rights.is_some_and(|r| r.can_manage_tags);
                let can_change_info = rights.map(|r| r.can_change_info);
                let can_manage_video_chats = rights.map(|r| r.can_manage_video_chats);
                let status = status.kind();
                self.groups
                    .basic_group_member_counts
                    .insert(basic_group_id, member_count);
                self.groups
                    .basic_group_status
                    .insert(basic_group_id, status);
                self.groups.basic_group_own.insert(
                    basic_group_id,
                    BasicGroupOwn {
                        status,
                        can_restrict_members,
                        can_promote_members,
                        can_manage_tags,
                        can_invite_users,
                    },
                );
                self.groups
                    .basic_group_change_info_right
                    .insert(basic_group_id, can_change_info.unwrap_or(false));
                self.groups
                    .basic_group_manage_video_chats_right
                    .insert(basic_group_id, can_manage_video_chats.unwrap_or(false));
                self.groups
                    .basic_group_active
                    .insert(basic_group_id, is_active);
            }
            // `updateSupergroup` applies whenever it arrives.
            GroupsPayload::UpdateSupergroup {
                supergroup_id,
                verification,
                member_count,
                boost_level,
                is_forum,
                has_forum_tabs,
                has_forum_sidebar,
                has_automatic_translation,
                username,
                usernames,
                status,
                join_by_request,
                is_broadcast_group,
                sign_messages,
                show_message_sender,
                join_to_send_messages,
                is_hidden_from_chat_lists,
                paid_message_star_count,
                restricted,
                direct_messages,
            } => {
                let rights = status.rights();
                self.groups.note_own_standing(supergroup_id, &status);
                let can_restrict_members = rights.map(|r| r.can_restrict_members);
                let can_invite_users = rights.map(|r| r.can_invite_users);
                let can_promote_members = rights.map(|r| r.can_promote_members);
                let can_manage_tags = rights.map(|r| r.can_manage_tags);
                let can_manage_topics = rights.map(|r| r.can_manage_topics);
                let can_change_info = rights.map(|r| r.can_change_info);
                let can_send_welcome_messages = rights.map(|r| r.can_send_welcome_messages);
                let can_manage_video_chats = rights.map(|r| r.can_manage_video_chats);
                let is_anonymous = status.is_anonymous();
                let status = status.kind();
                self.set_direct_messages_role(supergroup_id, direct_messages);
                // `updateSupergroup` carries the viewer's own status, so a
                // demotion or "Remain anonymous" turned off lands here.
                self.groups
                    .supergroup_anonymous
                    .insert(supergroup_id, is_anonymous);
                self.groups
                    .supergroup_manage_video_chats_right
                    .insert(supergroup_id, can_manage_video_chats.unwrap_or(false));
                self.payments
                    .paid_messages
                    .dm_price
                    .insert(supergroup_id, paid_message_star_count);
                if restricted {
                    self.groups.supergroup_restricted.insert(supergroup_id);
                } else {
                    self.groups.supergroup_restricted.remove(&supergroup_id);
                }
                self.note_supergroup_boost_level(supergroup_id, boost_level);
                self.set_supergroup_usernames(supergroup_id, usernames);
                self.groups
                    .supergroup_join_to_send
                    .insert(supergroup_id, join_to_send_messages);
                if member_count > 0 {
                    self.groups
                        .supergroup_member_counts
                        .insert(supergroup_id, member_count);
                }
                self.groups
                    .supergroup_verification
                    .insert(supergroup_id, verification);
                self.set_supergroup_forum_tabs(supergroup_id, has_forum_tabs);
                self.set_supergroup_forum_sidebar(supergroup_id, has_forum_sidebar);
                self.set_supergroup_auto_translate(supergroup_id, has_automatic_translation);
                self.apply_update_supergroup(
                    supergroup_id,
                    is_forum,
                    username,
                    status,
                    can_restrict_members,
                    can_invite_users,
                    can_promote_members,
                    can_manage_tags,
                    can_manage_topics,
                    can_change_info,
                    can_send_welcome_messages,
                    join_by_request,
                    is_broadcast_group,
                    sign_messages,
                    show_message_sender,
                    is_hidden_from_chat_lists,
                    pending,
                    extra,
                    seq,
                );
            }
            payload @ GroupsPayload::Supergroup { .. } => {
                self.apply_supergroup_answer(payload, pending, extra, seq)
            }
            GroupsPayload::CanTransferOwnershipResult { result } => {
                if pending.is_some_and(|p| p.purpose == RequestPurpose::CanTransferOwnership) {
                    self.accept_can_transfer_ownership(pending.map(|p| p.id), result);
                }
            }
            GroupsPayload::ChatMember { member } => {
                if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatMember)
                    && let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    self.accept_own_chat_member(chat_id, member.clone());
                }
                if let Some(RequestPurpose::Groups(GroupsPurpose::GetDirectMessagesMember {
                    user_id,
                })) = pending.map(|p| p.purpose)
                    && let Some(chat_id) = pending.and_then(|p| p.chat_id)
                {
                    let banned = member.status() == ChannelMemberStatus::Banned;
                    self.answer_direct_member(chat_id, user_id, pending.map(|p| p.id), banned);
                }
                // Phase D3b: `getChatMember` for one administrator's rights
                // (edit dialog). Only an administrator status carries a
                // rights block worth caching.
                if let Some(RequestPurpose::Groups(GroupsPurpose::GetAdminRights { user_id })) =
                    pending.map(|p| p.purpose)
                    && let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    let key = (chat_id.0, user_id);
                    self.groups
                        .answer_admin_rights(key, pending.id, member.admin_rights());
                }
            }
            GroupsPayload::UpdateChatMember { chat_id, member } => {
                // Phase D3b: any membership change may alter the admin
                // list — drop the cached list so the info panel refetches
                // instead of showing stale data. `accept_own_chat_member`
                // also refreshes the viewer's own rights below.
                // A list asked before this change would put the old
                // administrators back when it answers: the list goes
                // `Stale`, so that request's answer finds nothing waiting
                // for it, and the next show asks again.
                // Phase D3b: per-admin rights for the changed member are
                // stale too (e.g. after an edit-rights save) — drop them
                // so the editor refetches instead of showing old rights.
                // A lookup in flight stays: its answer is the fresh one.
                if let MessageSender::User { user_id } = member.member_id {
                    if !matches!(
                        self.groups.admin_rights.get(&(chat_id.0, user_id)),
                        Some(AdminRightsFetch::Loading(_))
                    ) {
                        self.groups.admin_rights.remove(&(chat_id.0, user_id));
                    }
                    if self.direct_member_banned(chat_id, user_id).is_some() {
                        let banned = member.status() == ChannelMemberStatus::Banned;
                        self.set_direct_member_banned(chat_id, user_id, banned);
                    }
                }
                // Slice G1 fix-up: membership changes also stale the
                // member lists and the administrators (e.g. our own add,
                // or someone else joining): they go `Stale`, so what is
                // shown asks again instead of drawing the pre-change list.
                self.groups.members_changed(chat_id.0);
                self.accept_own_chat_member(chat_id, member);
            }
            GroupsPayload::JoinChatResult(result) => {
                // `parity:platform-deep-links`: `joinChatByInviteLink`
                // answer for a deep-link invite. Success opens the chat;
                // the other variants surface as an honest note.
                if let Some(request) = pending
                    .filter(|p| p.purpose == RequestPurpose::Chats(ChatsPurpose::DeepLinkJoin))
                    .map(|p| p.id)
                    && let Some(DeepLinkState::ResolvingChat {
                        action,
                        request: slot,
                    }) = self.chats_state.deep_link_stage().cloned()
                    && slot == request
                {
                    self.chats_state.enter_deep_link_stage(match result {
                        ChatJoinResult::Success { chat_id } => DeepLinkState::ChatReady {
                            chat_id,
                            action,
                            request,
                        },
                        ChatJoinResult::RequestSent => DeepLinkState::ShowText(
                            "Join request sent — the admins need to approve it.".into(),
                        ),
                        ChatJoinResult::GuardBotApprovalRequired => DeepLinkState::ShowText(
                            "This invite needs a guard bot's approval first.".into(),
                        ),
                        ChatJoinResult::Declined => {
                            DeepLinkState::ShowText("The invite was declined.".into())
                        }
                    });
                } else if pending.map(|p| p.purpose) == Some(RequestPurpose::JoinChat)
                    && let Some(pending) = pending
                    && let Some(chat_id) = pending.chat_id
                {
                    self.accept_join_chat_result(chat_id, result);
                }
            }
            // Checked invite preview; confirmation is a separate driver action.
            GroupsPayload::ChatInviteLinkInfo {
                title,
                member_count,
                creates_join_request,
                is_channel,
            } => {
                if let Some(request) = pending
                    .filter(|p| {
                        p.purpose == RequestPurpose::Chats(ChatsPurpose::DeepLinkCheckInvite)
                    })
                    .map(|p| p.id)
                    && let Some(DeepLinkState::ResolvingChat {
                        action: DeepLinkAction::JoinInvite { hash },
                        request: slot,
                    }) = self.chats_state.deep_link_stage().cloned()
                    && slot == request
                {
                    self.chats_state
                        .enter_deep_link_stage(DeepLinkState::InvitePreview {
                            hash,
                            title,
                            member_count,
                            creates_join_request,
                            is_channel,
                            request,
                        });
                }
            }
        }
    }
}
