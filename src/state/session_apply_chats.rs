//! Payload handlers: chats, supergroups, invite links.
use super::*;

impl Session {
    /// The title a chat shows. The Replies bot's chat has a fixed server
    /// title ("Replies"); tdesktop shows it in the interface language
    /// (`lng_replies_messages`).
    pub(crate) fn localized_chat_title(&self, chat_id: ChatId, title: String) -> String {
        if self.users_state.replies_bot_chat_id == Some(chat_id.0) {
            crate::lang::tr(crate::lang::keys::REPLIES_MESSAGES).to_string()
        } else {
            title
        }
    }

    /// Words the stored titles that follow the interface language again:
    /// after `replies_bot_chat_id` arrives (the chat may have loaded
    /// first) and after a language pack is installed.
    pub fn localize_titles(&mut self) {
        let Some(id) = self.users_state.replies_bot_chat_id else {
            return;
        };
        if let Some(chat) = self.chats.get_mut(&id) {
            chat.title = crate::lang::tr(crate::lang::keys::REPLIES_MESSAGES).to_string();
        }
    }

    /// Batch 8: store (or drop) a chat's action bar.
    pub fn set_chat_action_bar(&mut self, chat_id: i64, bar: Option<ChatActionBar>) {
        match bar {
            Some(bar) => {
                self.chats_state.chat_action_bars.insert(chat_id, bar);
            }
            None => {
                self.chats_state.chat_action_bars.remove(&chat_id);
            }
        }
    }

    /// Batch 8: the chat's current action bar, if any.
    pub fn chat_action_bar(&self, chat_id: ChatId) -> Option<&ChatActionBar> {
        self.chats_state.chat_action_bars.get(&chat_id.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_update_new_chat(
        &mut self,
        chat_id: ChatId,
        title: String,
        kind: ChatKind,
        unread_count: i32,
        last_read_inbox_message_id: MessageId,
        last_read_outbox_message_id: MessageId,
        notification_settings: ChatNotificationSettings,
        draft: Option<ChatDraft>,
        photo: Option<ParsedFile>,
        permissions: Option<ChatPermissions>,
        can_be_deleted_for_all_users: bool,
        can_be_deleted_only_for_self: bool,
        is_marked_as_unread: bool,
        message_auto_delete_time: i32,
        video_chat: Option<ParsedVideoChat>,
        has_welcome_messages: bool,
        unread_mention_count: i32,
        unread_reaction_count: i32,
        can_be_reported: bool,
        blocked: bool,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        // Parity slice: keep the chat photo (`chatPhotoInfo.small`)
        // file id so the chat list can render avatars. The file
        // object is remembered first (separate borrow) so the
        // driver can download it.
        let photo_file_id = photo.as_ref().map(|file| file.id.0);
        if let Some(file) = &photo {
            self.remember_files(std::slice::from_ref(file));
        }
        self.apply_business_bot_exact(&kind, pending);
        if let Some(pending) = pending
            && pending.purpose
                == RequestPurpose::Media(MediaPurpose::LocationPicker(
                    crate::location_picker::LocationPickerPurpose::ResolveVenueBot,
                ))
        {
            // tdesktop takes only an inline bot (`isBotInlineGeo`).
            let bot = match &kind {
                ChatKind::Private { user_id } => self
                    .users
                    .get(&user_id.0)
                    .filter(|user| user.is_bot && user.is_inline)
                    .map(|_| user_id.0),
                _ => None,
            };
            self.location.venue_bot_resolved(pending.id, bot);
        }
        if let Some(pending) = pending
            && pending.purpose
                == RequestPurpose::Media(MediaPurpose::LocationPicker(
                    crate::location_picker::LocationPickerPurpose::ResolveWeatherBot,
                ))
        {
            // tdesktop takes only an inline geo bot (`isBotInlineGeo`).
            let bot = match &kind {
                ChatKind::Private { user_id } => self
                    .users
                    .get(&user_id.0)
                    .filter(|user| user.is_bot && user.is_inline)
                    .map(|_| user_id.0),
                _ => None,
            };
            self.location.weather_bot_resolved(pending.id, bot);
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::ResolveGifSearchBot) {
            self.stickers.gifs.search_bot_user_id = match &kind {
                ChatKind::Private { user_id }
                    if user_id.0 > 0
                        && !self.users.get(&user_id.0).is_some_and(|user| !user.is_bot) =>
                {
                    Some(user_id.0)
                }
                _ => None,
            };
            if self.stickers.gifs.search_bot_user_id.is_none() {
                self.stickers.gifs.search_failed_now();
            }
        }
        // Bots slice: `searchPublicChat` answer for `@botname`
        // resolution. A bot username yields `ChatKind::Private`
        // with the bot's user id; any other kind means the
        // username is not a bot. The user object may already
        // have arrived via `updateUser` — re-scan the cache for
        // the inline capability (`None` = unknown; the query
        // attempt itself is the capability check). Only the request the
        // entry waits for answers it.
        if let Some(p) = pending.as_ref()
            && p.purpose == RequestPurpose::Bots(BotsPurpose::ResolveInlineBot)
            && let Some(username) = self.bots.inline_bot_asked(p.id).map(str::to_string)
        {
            let username = &username;
            let resolved = match &kind {
                ChatKind::Private { user_id } => {
                    // Any public username resolves to a private
                    // chat — confirm it is actually a bot. The
                    // user object may already have arrived via
                    // `updateUser`; `is_inline` stays `None` when
                    // unknown (the query attempt itself is then
                    // the capability check).
                    match self.users.get(&user_id.0) {
                        Some(user) if !user.is_bot => InlineBotResolve::Failed {
                            username: username.clone(),
                            reason: format!("@{username} is not a bot"),
                        },
                        user => InlineBotResolve::Resolved {
                            username: username.clone(),
                            user_id: user_id.0,
                            is_inline: user.map(|u| u.is_inline),
                        },
                    }
                }
                _ => InlineBotResolve::Failed {
                    username: username.clone(),
                    reason: format!("@{username} is not a bot"),
                },
            };
            self.bots.set_inline_bot(resolved);
        }
        // `parity:platform-deep-links`: the `searchPublicChat` /
        // `createPrivateChat` answer for a deep-link follow-up. Any chat
        // object the server returns is the link's destination (the UI
        // consumes `ChatReady` once to open it). Matched by request like
        // the bot-resolve slot above.
        if let Some(p) = pending.as_ref()
            && p.purpose == RequestPurpose::Chats(ChatsPurpose::DeepLinkResolve)
            && let Some(DeepLinkState::ResolvingChat {
                action,
                request: slot,
            }) = self.chats_state.deep_link_stage()
            && *slot == p.id
        {
            self.chats_state
                .enter_deep_link_stage(DeepLinkState::ChatReady {
                    chat_id,
                    action: action.clone(),
                    request: p.id,
                });
        }
        if let ChatKind::Supergroup { supergroup_id, .. } = kind {
            self.groups
                .supergroup_chat_ids
                .insert(supergroup_id, chat_id.0);
        }
        // A `chat` object asked before a notification save and answered after
        // it carries the old settings: while a save is out, the save's own
        // answer settles what shows.
        let saving = self.settings.chat_saves.is_saving(&chat_id);
        let keeps_draft =
            self.keeps_local_draft(chat_id, crate::composer::DraftTopic::Chat, draft.as_ref());
        let title = self.localized_chat_title(chat_id, title);
        let chat = self
            .chats
            .entry(chat_id.0)
            .or_insert_with(|| placeholder_chat(chat_id));
        chat.title = title;
        chat.kind = kind;
        chat.unread_count = unread_count;
        chat.last_read_inbox_message_id = last_read_inbox_message_id;
        chat.last_read_outbox_message_id = last_read_outbox_message_id;
        if !saving {
            chat.notification_settings = notification_settings;
        }
        let old_photo_file_id = std::mem::replace(&mut chat.photo_file_id, photo_file_id);
        // Slice G1: full default permissions block for the editor.
        chat.permissions = permissions;
        chat.can_be_deleted_for_all_users = can_be_deleted_for_all_users;
        // Slice CL1: clear-history gate + marked-as-unread flag.
        chat.can_be_deleted_only_for_self = can_be_deleted_only_for_self;
        chat.is_marked_as_unread = is_marked_as_unread;
        // Slice CL3: mention / reaction badge counts, report gate,
        // block-list state.
        chat.unread_mention_count = unread_mention_count;
        chat.unread_reaction_count = unread_reaction_count;
        chat.can_be_reported = can_be_reported;
        chat.blocked = blocked;
        // Phase B4: chat-level auto-delete / self-destruct timer
        // (`chat.message_auto_delete_time`, schema 1.8.67, lines
        // 3616 / 3627).
        chat.message_auto_delete_time = message_auto_delete_time;
        // Phase C3a: the chat's active video chat (`videoChat`,
        // schema 1.8.67, lines 3576 / 3579).
        chat.video_chat = video_chat.map(|v| VideoChatInfo {
            group_call_id: v.group_call_id,
            has_participants: v.has_participants,
            default_participant_id: v.default_participant_id,
        });
        // Slice G2: `chat.has_welcome_messages` (schema 1.8.67,
        // line 3627).
        self.groups
            .chat_has_welcome_messages
            .insert(chat_id.0, has_welcome_messages);
        // Phase B1: secret chats — `updateSecretChat` arrives before
        // `updateNewChat` (schema 1.8.67, line 10740), so a state
        // may already be recorded; otherwise the driver fetches it
        // via `getSecretChat` (an offline method).
        if let ChatKind::Secret { secret_chat_id, .. } = &chat.kind {
            let secret_chat_id = *secret_chat_id;
            match self.users_state.secret_chat_states.get(&secret_chat_id) {
                Some(secret_chat) => {
                    if secret_chat.state == SecretChatState::Closed {
                        chat.can_be_deleted_only_for_self = true;
                        chat.can_be_deleted_for_all_users = false;
                    }
                    chat.secret_state = Some(secret_chat.state.clone());
                }
                None if !self
                    .users_state
                    .secret_chat_fetch_queue
                    .contains(&secret_chat_id) =>
                {
                    self.users_state
                        .secret_chat_fetch_queue
                        .push(secret_chat_id);
                }
                None => {}
            }
        }
        if !keeps_draft {
            chat.draft = draft;
        }
        self.replace_avatar(old_photo_file_id, photo_file_id);
        // `updateSupergroup` precedes `updateNewChat`: adopt its status and
        // forum flag now.
        self.adopt_supergroup_status_for_chat(chat_id);
        self.adopt_supergroup_forum_for_chat(chat_id);
        // A story of this poster that `getStory` refused before the chat was
        // known is asked for again.
        self.stories.poster_chat_known(chat_id.0);
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_update_supergroup(
        &mut self,
        supergroup_id: i64,
        is_forum: bool,
        username: String,
        status: ChannelMemberStatus,
        can_restrict_members: Option<bool>,
        can_invite_users: Option<bool>,
        can_promote_members: Option<bool>,
        can_manage_tags: Option<bool>,
        can_manage_topics: Option<bool>,
        can_change_info: Option<bool>,
        can_send_welcome_messages: Option<bool>,
        join_by_request: bool,
        is_broadcast_group: bool,
        sign_messages: bool,
        show_message_sender: bool,
        is_hidden_from_chat_lists: bool,
        _pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        self.set_supergroup_forum(supergroup_id, is_forum);
        self.set_supergroup_username(supergroup_id, username);
        self.note_supergroup_joined(supergroup_id, status);
        // Phase A1: own member status drives the slow-mode bypass.
        self.groups
            .supergroup_member_status
            .insert(supergroup_id, status);
        self.adopt_supergroup_status(supergroup_id);
        self.groups.set_supergroup_facts(
            supergroup_id,
            SupergroupFacts::from_update(
                [
                    can_restrict_members,
                    can_invite_users,
                    can_promote_members,
                    can_manage_tags,
                    can_manage_topics,
                    can_change_info,
                    can_send_welcome_messages,
                ],
                join_by_request,
                is_broadcast_group,
                sign_messages,
                show_message_sender,
                is_hidden_from_chat_lists,
            ),
        );
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_supergroup(
        &mut self,
        supergroup_id: i64,
        is_forum: bool,
        username: String,
        status: ChannelMemberStatus,
        can_restrict_members: Option<bool>,
        can_invite_users: Option<bool>,
        can_promote_members: Option<bool>,
        can_manage_tags: Option<bool>,
        can_manage_topics: Option<bool>,
        can_change_info: Option<bool>,
        can_send_welcome_messages: Option<bool>,
        join_by_request: bool,
        is_broadcast_group: bool,
        sign_messages: bool,
        show_message_sender: bool,
        is_hidden_from_chat_lists: bool,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetSupergroup) {
            self.set_supergroup_forum(supergroup_id, is_forum);
            self.set_supergroup_username(supergroup_id, username);
            // Phase A1: own member status drives the slow-mode bypass.
            self.groups
                .supergroup_member_status
                .insert(supergroup_id, status);
            self.adopt_supergroup_status(supergroup_id);
            self.groups.set_supergroup_facts(
                supergroup_id,
                SupergroupFacts::from_update(
                    [
                        can_restrict_members,
                        can_invite_users,
                        can_promote_members,
                        can_manage_tags,
                        can_manage_topics,
                        can_change_info,
                        can_send_welcome_messages,
                    ],
                    join_by_request,
                    is_broadcast_group,
                    sign_messages,
                    show_message_sender,
                    is_hidden_from_chat_lists,
                ),
            );
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_chat_invite_link(
        &mut self,
        link: ParsedChatInviteLink,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        if matches!(
            pending.map(|p| p.purpose),
            Some(
                RequestPurpose::CreateChatInviteLink
                    | RequestPurpose::EditChatInviteLink
                    | RequestPurpose::ReplacePrimaryChatInviteLink,
            )
        ) && let Some(pending) = pending
            && let Some(chat_id) = pending.chat_id
        {
            let is_create = pending.purpose == RequestPurpose::CreateChatInviteLink;
            match self.groups.invite_links.entry(chat_id.0) {
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    match entry.get_mut() {
                        InviteLinkFetch::Loaded(list) => {
                            if pending.purpose == RequestPurpose::ReplacePrimaryChatInviteLink {
                                // Slice G1: the old primary was
                                // revoked server-side; drop it so
                                // the list shows only the new one.
                                list.links
                                    .retain(|e| !e.is_primary || e.invite_link == link.invite_link);
                            }
                            if let Some(existing) = list
                                .links
                                .iter_mut()
                                .find(|e| e.invite_link == link.invite_link)
                            {
                                *existing = link;
                            } else {
                                list.links.push(link);
                                if is_create {
                                    list.total_count = list.total_count.saturating_add(1);
                                }
                            }
                        }
                        // The list is still on its way: its answer is the
                        // whole list, this link included once the server
                        // has it. Nothing is invented from one entry.
                        InviteLinkFetch::NeedsOwnId | InviteLinkFetch::Loading(_) => {}
                        // A failed list is dropped so the next fetch asks
                        // again, instead of showing one link as the list.
                        InviteLinkFetch::Failed(_) => {
                            entry.remove();
                        }
                    }
                }
                // Never fetched: the first fetch gets the whole list.
                std::collections::hash_map::Entry::Vacant(_) => {}
            }
        }
    }
    /// B8: `revokeChatInviteLink` answers with the revoked link and, for a
    /// primary link, its replacement. Move the revoked link from the active
    /// list into the revoked list (when loaded) and upsert the rest.
    pub(crate) fn apply_revoke_answer(&mut self, chat: i64, links: Vec<ParsedChatInviteLink>) {
        for link in links {
            if link.is_revoked {
                if let Some(InviteLinkFetch::Loaded(list)) = self.groups.invite_links.get_mut(&chat)
                {
                    let before = list.links.len();
                    list.links.retain(|e| e.invite_link != link.invite_link);
                    if list.links.len() < before {
                        list.total_count = list.total_count.saturating_sub(1);
                    }
                }
                if let Some(InviteLinkFetch::Loaded(list)) =
                    self.groups.revoked_invite_links.get_mut(&chat)
                    && !list.links.iter().any(|e| e.invite_link == link.invite_link)
                {
                    list.links.insert(0, link);
                    list.total_count = list.total_count.saturating_add(1);
                }
            } else if let Some(InviteLinkFetch::Loaded(list)) =
                self.groups.invite_links.get_mut(&chat)
            {
                if link.is_primary {
                    list.links.retain(|e| !e.is_primary);
                }
                if let Some(existing) = list
                    .links
                    .iter_mut()
                    .find(|e| e.invite_link == link.invite_link)
                {
                    *existing = link;
                } else {
                    list.links.insert(0, link);
                    list.total_count = list.total_count.saturating_add(1);
                }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_supergroup_full_info(
        &mut self,
        description: String,
        member_count: i32,
        linked_chat_id: i64,
        slow_mode_delay: i32,
        slow_mode_delay_expires_in: f64,
        my_boost_count: i32,
        unrestrict_boost_count: i32,
        can_get_statistics: bool,
        has_aggressive_anti_spam_enabled: bool,
        can_toggle_aggressive_anti_spam: bool,
        can_set_sticker_set: bool,
        sticker_set_id: i64,
        custom_emoji_sticker_set_id: i64,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        // Phase 6: `getSupergroupFullInfo` answer — the response
        // carries no id, so it is correlated via the pending
        // request's `supergroup_id`.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetSupergroupFullInfo)
            && let Some(pending) = pending
            && let Some(supergroup_id) = pending.supergroup_id()
        {
            self.groups.supergroup_full_infos.insert(
                supergroup_id,
                SupergroupFullInfoData {
                    description_entities: crate::text::about::about_entities(&description),
                    description,
                    member_count,
                    linked_chat_id,
                    direct_messages_chat_id: 0,
                    slow_mode_delay,
                    slow_mode_delay_expires_in,
                    my_boost_count,
                    unrestrict_boost_count,
                    // Phase A1: timestamp the arrival — the schema
                    // (1.8.67, line 2759) warns no update fires
                    // when only the expiry changes, so the gate
                    // decays it locally against this stamp.
                    fetched_at_ms: unix_ms_now(),
                    can_get_statistics,
                    can_set_sticker_set,
                    sticker_set_id,
                    custom_emoji_sticker_set_id,
                    admin: Default::default(),
                    member_counts: Default::default(),
                    profile: Default::default(),
                },
            );
            // Slice G2: anti-spam state for the manage-dialog
            // toggle.
            self.groups.set_supergroup_anti_spam(
                supergroup_id,
                SupergroupAntiSpam {
                    enabled: has_aggressive_anti_spam_enabled,
                    can_toggle: can_toggle_aggressive_anti_spam,
                },
            );
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_update_supergroup_full_info(
        &mut self,
        supergroup_id: i64,
        description: String,
        member_count: i32,
        linked_chat_id: i64,
        slow_mode_delay: i32,
        slow_mode_delay_expires_in: f64,
        my_boost_count: i32,
        unrestrict_boost_count: i32,
        can_get_statistics: bool,
        has_aggressive_anti_spam_enabled: bool,
        can_toggle_aggressive_anti_spam: bool,
        can_set_sticker_set: bool,
        sticker_set_id: i64,
        custom_emoji_sticker_set_id: i64,
        _pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        self.groups.supergroup_full_infos.insert(
            supergroup_id,
            SupergroupFullInfoData {
                description_entities: crate::text::about::about_entities(&description),
                description,
                member_count,
                linked_chat_id,
                direct_messages_chat_id: 0,
                slow_mode_delay,
                slow_mode_delay_expires_in,
                my_boost_count,
                unrestrict_boost_count,
                fetched_at_ms: unix_ms_now(),
                can_get_statistics,
                can_set_sticker_set,
                sticker_set_id,
                custom_emoji_sticker_set_id,
                admin: Default::default(),
                member_counts: Default::default(),
                profile: Default::default(),
            },
        );
        // Slice G2: anti-spam state for the manage-dialog toggle.
        self.groups.set_supergroup_anti_spam(
            supergroup_id,
            SupergroupAntiSpam {
                enabled: has_aggressive_anti_spam_enabled,
                can_toggle: can_toggle_aggressive_anti_spam,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_story_album(
        &mut self,
        album: ParsedStoryAlbum,
        pending: Option<&PendingRequest>,
    ) {
        // Phase 9.7: `createStoryAlbum` / `setStoryAlbumName` /
        // `addStoryAlbumStories` / `removeStoryAlbumStories` /
        // `reorderStoryAlbumStories` — each returns the changed
        // album; upsert it into the chat's list and mark the op
        // succeeded. Album-story mutations also invalidate the
        // opened album's cached id list so the next open refetches.
        if let Some(purpose) = pending.map(|p| p.purpose)
            && matches!(
                purpose,
                RequestPurpose::CreateStoryAlbum
                    | RequestPurpose::SetStoryAlbumName
                    | RequestPurpose::AddStoryAlbumStories
                    | RequestPurpose::RemoveStoryAlbumStories
                    | RequestPurpose::ReorderStoryAlbumStories
            )
            && let Some(chat_id) = pending.and_then(|p| p.chat_id)
        {
            // Merge into a list that was fetched: a list started here from
            // one album would read as the chat's whole list.
            if let Some(albums) = self.stories.albums.get_mut(&chat_id.0) {
                if let Some(existing) = albums.iter_mut().find(|a| a.id == album.id) {
                    *existing = album.clone();
                } else {
                    albums.push(album.clone());
                }
            }
            if !matches!(purpose, RequestPurpose::SetStoryAlbumName) {
                self.stories.album_stories.remove(&(chat_id.0, album.id));
            }
            self.succeed_story_page_op(pending);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_chats(&mut self, chat_ids: Vec<ChatId>, pending: Option<&PendingRequest>) {
        if self.apply_business_bot_search(&chat_ids, pending) {
            return;
        }
        if self.apply_earn_recipient_chats(&chat_ids, pending) {
            return;
        }
        if self.apply_created_public_chats(&chat_ids, pending) {
            return;
        }
        // Parity slice: `getChatFolderChatsToLeave` response for the
        // delete-confirm dialog (correlated via folder_id). Runs
        // before the search branch below consumes `chat_ids`.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatFolderChatsToLeave)
            && let Some(folder_id) = pending.and_then(|p| p.folder_id())
        {
            self.chat_list
                .folder_chats_to_leave
                .entry(folder_id)
                .or_default()
                .answered(
                    pending.map(|p| p.id),
                    chat_ids.iter().map(|id| id.0).collect(),
                );
        }
        // `getChatFolderNewChats` answer: the "N new chats" bar.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatFolderNewChats)
            && let Some(folder_id) = pending.and_then(|p| p.folder_id())
        {
            // The poll that is out for this request ends: the next waits out
            // the update period.
            self.chat_list
                .new_chats_settled(folder_id, pending.map(|p| p.id));
            let ids: Vec<i64> = chat_ids.iter().map(|id| id.0).collect();
            if ids.is_empty() {
                self.chat_list.folder_new_chats.remove(&folder_id);
            } else {
                self.chat_list.folder_new_chats.insert(folder_id, ids);
            }
            return;
        }
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatsForFolderInviteLink)
            && let Some(folder_id) = pending.and_then(|p| p.folder_id())
        {
            self.chat_list
                .folder_shares
                .entry(folder_id)
                .or_default()
                .chats
                .answered(
                    pending.map(|p| p.id),
                    chat_ids.iter().map(|id| id.0).collect(),
                );
        }
        // B10: profile panel lists (groups in common, similar channels,
        // personal channel candidates).
        if let Some(pending) = pending
            && matches!(pending.purpose, RequestPurpose::GetProfileChats(_))
        {
            self.apply_profile_chats(&chat_ids, pending);
        }
        // Phase 9.5: `getChatsToPostStories` answer — the
        // composer's "post as" picker options. Runs before the
        // search branch below consumes `chat_ids`.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatsToPostStories) {
            self.stories.post_as.answered(
                pending.map(|p| p.id),
                chat_ids.iter().map(|id| id.0).collect(),
            );
        }
        // Parity slice: `getChatNotificationSettingsExceptions`
        // answer — the scope is correlated via `pending.scope`
        // (the `chats` response carries no scope field).
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetChatNotificationSettingsExceptions)
            && let Some(scope) = pending.and_then(|p| p.scope())
        {
            // Only the ask that waits for it takes the list: an answer for a
            // list dropped as stale meanwhile is not the list now wanted.
            if let Some(list) = self.settings.notification_exceptions.get_mut(&scope) {
                list.answered(
                    pending.map(|p| p.id),
                    chat_ids.iter().map(|id| id.0).collect(),
                );
            }
        }
        if let Some(pending) = pending
            && matches!(
                pending.purpose,
                RequestPurpose::SearchShareChats | RequestPurpose::SearchShareChatsOnServer
            )
        {
            self.messages.share_search.accept(pending.id, &chat_ids);
        }
        if let Some(pending) = pending
            && matches!(
                pending.purpose,
                RequestPurpose::SearchAddPeopleOnServer | RequestPurpose::SearchAddPeoplePublic
            )
        {
            self.calls.add_people_search.accept(pending.id, &chat_ids);
        }
        // `getTopChats`: tied to the strip's ask, not to a query.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetTopChats) {
            let search = &mut self.search.search;
            if search.top_chats_disabled {
                search.top_chats = Default::default();
            } else {
                search.top_chats.answered(pending.map(|p| p.id), chat_ids);
            }
            return;
        }
        // `getRecommendedChats`: the Channels tab's list, not a query answer.
        if pending.map(|p| p.purpose) == Some(RequestPurpose::GetRecommendedChats) {
            self.search
                .search
                .accept_recommended(pending.map(|p| p.id), chat_ids);
            return;
        }
        if self.search.search.awaits(pending) {
            match pending.map(|p| p.purpose) {
                Some(RequestPurpose::SearchChats) => {
                    self.accept_global_search_chats(chat_ids);
                }
                Some(RequestPurpose::SearchRecentlyFoundChats) => {
                    self.search.search.accept_chats(chat_ids, false);
                }
                Some(RequestPurpose::SearchChatsOnServer) => {
                    if let Some(pending) = pending {
                        self.search.search.accept_server_chats(pending.id, chat_ids);
                    }
                }
                Some(RequestPurpose::SearchPublicChats) => {
                    self.search.search.accept_public_chats(chat_ids, false);
                }
                _ => {}
            }
        }
    }
}
